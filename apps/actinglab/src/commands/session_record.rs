use super::device_commands::NOT_A_WHOLE_NUMBER;
use super::record_hold::{self, Ended};
use crate::flag_args::reads::{FlagReads, ReadPart};
use crate::{
    CliError, CliOutcome, FlagArgs, GlobalOptions, UserConfig, canonical_game, canonical_server,
    capture_for_command, current_unix_ms, device_config, ensure_path_within, hex_sha256,
    match_metric_name, parse_match_metric_flag, parse_optional_duration_ms,
    parse_optional_unit_f64, parse_point_pair, parse_record_duration_ms,
    parse_session_record_candidate_index, parse_session_record_region,
    parse_session_record_swipe_rects, read_json_file, read_user_config, record_amend_step_id,
    record_candidates_step_id, required_non_empty_flag, resolve_instance_id_for_flags,
    safe_file_stem, scene_from_frame, session_record_drift_diagnostics_path,
    session_state_dir_from_flags, write_json_file_atomic,
};
use actingcommand_contract::FrameId;
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab::{
    ApplicationSpec, ArchiveCopyFrames, BoxSpec, BoxUse, ClickRetry, ClickSpec, EndingSpec,
    InstalledIdentity, InstalledRow, KeyRequest, KeySpec, LAB_RECORD_MARK_SCHEMA, MarkFamily,
    MarkRequest, MarkSpec, OptionalAfterSpec, RecordArchiveOptions, RecordFramesRequest,
    RecordPoint, RecordRect, RecordReopenOptions, RecordReviewRequest, RecordStartOptions,
    RecordStopOptions, RecordingHold, RecordingLock, StepAction, StepActionKind,
    TemplateScalesSpec, TransitionSpec, parse_mark_request, record_archive, record_archive_copy,
    record_archive_warnings, record_frames, record_hold_status, record_instance_check, record_mark,
    record_ready, record_reopen, record_review, record_start, record_start_defaults, record_status,
    record_stop, record_stop_close,
};
// #506 T2: a press step inserted before a step of a stopped recording.
use actingcommand_lab::{InsertBeforeSpec, LAB_RECORDING_MAX_PRESSES, StepPresses};
// #506 T3: a loop a stopped recording declares over steps of its path.
use actingcommand_lab::RecordingLoop;
// LINEAR-AGAIN: a block a stopped recording goes through again when a round of it did not take.
use actingcommand_lab::AgainSpec;
// #463 S1-R: the ruler of `record review`'s previews.
use actingcommand_lab::PreviewRuler;
use actingcommand_lab::RecordDestination;
// #482 S1: `--name-contains` expands into the request's select's wanted names.
use actingcommand_lab::expand_name_contains;
use actingcommand_recognition::{MatchMetric, Rect as RecognitionRect};
use actingcommand_resource_tooling::canonical_locale;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SessionRecordContext {
    pub(crate) schema_version: String,
    pub(crate) record_id: String,
    pub(crate) task_id: String,
    pub(crate) instance: String,
    pub(crate) status: String,
    #[serde(default)]
    pub(crate) holder: Option<String>,
    #[serde(default)]
    pub(crate) lease_id: Option<String>,
    pub(crate) started_at_unix_ms: u64,
    pub(crate) updated_at_unix_ms: u64,
    #[serde(default)]
    pub(crate) steps: Vec<SessionRecordStep>,
    /// #463 S1-7 (`contracts/lab-recording.md`, "A recording holds its instance"): the
    /// instance's scheduling pause the recording runs under, its own or another party's; absent
    /// when it holds nothing, so that such a header is byte for byte what it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) hold: Option<RecordingHold>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SessionRecordStep {
    pub(crate) schema_version: String,
    pub(crate) step_id: String,
    pub(crate) created_at_unix_ms: u64,
    pub(crate) updated_at_unix_ms: u64,
    /// Workflow #434 LAB-2 (`contracts/lab-two-entries.md` §4.2, §4.3 "Recordings"): the initiator
    /// word of the process that recorded the step.
    pub(crate) initiator: String,
    #[serde(flatten)]
    pub(crate) data: SessionRecordStepData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SessionRecordStepData {
    Anchor {
        id: String,
        region: SessionRecordRegion,
        color_check: bool,
        #[serde(default)]
        threshold: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_provenance: Option<Box<SessionRecordFrameProvenance>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artifact: Option<Box<SessionRecordAnchorArtifact>>,
        evaluation: Box<SessionRecordStepEvaluation>,
    },
    ColorProbe {
        id: String,
        region: SessionRecordRegion,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<[u8; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_provenance: Option<Box<SessionRecordFrameProvenance>>,
        evaluation: Box<SessionRecordStepEvaluation>,
    },
    VerifyTemplate {
        id: String,
        region: SessionRecordRegion,
        #[serde(default)]
        threshold: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_provenance: Option<Box<SessionRecordFrameProvenance>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artifact: Option<Box<SessionRecordAnchorArtifact>>,
        evaluation: Box<SessionRecordStepEvaluation>,
    },
    Operation {
        from: String,
        #[serde(default)]
        to: Option<String>,
        click: SessionRecordClick,
        destructive: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub(crate) enum SessionRecordRegion {
    Auto,
    Rect { rect: SessionRecordRect },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SessionRecordRect {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum SessionRecordClick {
    Coord {
        x: i32,
        y: i32,
    },
    Target {
        target: String,
    },
    Swipe {
        from: SessionRecordRect,
        to: SessionRecordRect,
        duration_ms: u64,
    },
    LongPress {
        x: i32,
        y: i32,
        duration_ms: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SessionRecordStepEvaluation {
    pub(crate) status: String,
    pub(crate) reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) auto_region: Option<SessionRecordAutoRegionSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) backtest: Option<SessionRecordAnchorBacktest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) contrast_backtest: Option<SessionRecordAnchorContrastBacktest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SessionRecordAutoRegionSelection {
    strategy: String,
    selected_reason: String,
    selected: SessionRecordRect,
    candidates: Vec<SessionRecordAutoRegionCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SessionRecordAutoRegionCandidate {
    region: SessionRecordRect,
    luma_variance: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    contrast_score: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    contrast_passed: Option<bool>,
    selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SessionRecordAnchorBacktest {
    pub(crate) source: String,
    pub(crate) metric: String,
    pub(crate) region: SessionRecordRect,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) raw_score: f32,
    pub(crate) score: f32,
    pub(crate) threshold: f32,
    pub(crate) passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SessionRecordAnchorContrastBacktest {
    source: String,
    path: String,
    sha256: String,
    width: u32,
    height: u32,
    metric: String,
    region: SessionRecordRect,
    x: i32,
    y: i32,
    raw_score: f32,
    score: f32,
    threshold: f32,
    passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SessionRecordFrameProvenance {
    pub(crate) source: String,
    pub(crate) path: String,
    pub(crate) sha256: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) recorded_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) capture_backend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) freshness: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) capture_attempts: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SessionRecordAnchorArtifact {
    pub(crate) kind: String,
    pub(crate) path: String,
    pub(crate) sha256: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) region: SessionRecordRect,
}

pub(crate) struct MaterializedAnchorArtifact {
    region: SessionRecordRegion,
    pub(crate) frame_provenance: SessionRecordFrameProvenance,
    pub(crate) artifact: SessionRecordAnchorArtifact,
    pub(crate) evaluation: SessionRecordStepEvaluation,
}

pub(crate) struct SessionRecordAnchorRegionResolution {
    pub(crate) rect: SessionRecordRect,
    pub(crate) auto_region: Option<SessionRecordAutoRegionSelection>,
}

pub(crate) struct SessionRecordSourceFrame {
    pub(crate) frame: Frame,
    pub(crate) png: Vec<u8>,
    pub(crate) source: String,
    pub(crate) path: PathBuf,
    pub(crate) recorded_at_unix_ms: u64,
    pub(crate) capture_backend: Option<String>,
    pub(crate) freshness: Option<Value>,
    pub(crate) capture_attempts: Vec<Value>,
}

struct SessionRecordContrastFrame {
    frame: Frame,
    path: PathBuf,
    sha256: String,
}

struct SessionRecordStepContext<'a> {
    global: &'a GlobalOptions,
    config: &'a UserConfig,
    record: &'a SessionRecordContext,
    state_dir: &'a Path,
}

struct SessionRecordAmendContext {
    record_id: String,
    state_dir: PathBuf,
}

struct SessionRecordAnchorAmendTarget<'a> {
    id: &'a mut String,
    region: &'a mut SessionRecordRegion,
    color_check: &'a mut bool,
    threshold: &'a mut Option<f64>,
    frame_provenance: &'a mut Option<Box<SessionRecordFrameProvenance>>,
    artifact: &'a mut Option<Box<SessionRecordAnchorArtifact>>,
    evaluation: &'a mut SessionRecordStepEvaluation,
}

struct SessionRecordColorProbeAmendTarget<'a> {
    id: &'a mut String,
    region: &'a mut SessionRecordRegion,
    expected: &'a mut Option<[u8; 3]>,
    frame_provenance: &'a mut Option<Box<SessionRecordFrameProvenance>>,
    evaluation: &'a mut SessionRecordStepEvaluation,
}

struct SessionRecordVerifyTemplateAmendTarget<'a> {
    id: &'a mut String,
    region: &'a mut SessionRecordRegion,
    threshold: &'a mut Option<f64>,
    frame_provenance: &'a mut Option<Box<SessionRecordFrameProvenance>>,
    artifact: &'a mut Option<Box<SessionRecordAnchorArtifact>>,
    evaluation: &'a mut SessionRecordStepEvaluation,
}

#[derive(Debug)]
pub(crate) struct SessionRecordDriftDiagnostics {
    path: PathBuf,
    target_id: String,
    pub(crate) region: SessionRecordRect,
    threshold: Option<f64>,
    pub(crate) changed_fields: Vec<&'static str>,
}

/// Workflow #434 LAB-5B3: the flags every record action reads first, the session's directory
/// and the instance (`--instance` is actinglab's global option, which its parser takes before the
/// command sees its flags). Workflow #434 LAB-5B4: each read list of a record action below parses
/// its command line (`FlagArgs::parse_reading`, through [`record_flags`]), with the positionals
/// it names.
const RECORD_SESSION_READS: ReadPart = ReadPart {
    options: &["--state-dir", "--instance"],
    switches: &[],
    refused: &[],
};

/// Workflow #434 LAB-5B3: the flags `record start` reads; `--game` and `--server` are
/// actinglab's global options.
pub(crate) const RECORD_START_READS: FlagReads = FlagReads {
    row: "record start",
    parts: &[
        &RECORD_SESSION_READS,
        &ReadPart {
            options: &[
                "--task-id",
                "--game",
                "--server",
                "--locale",
                "--template-threshold",
                "--metric",
                "--holder",
                "--lease-holder",
                "--record-id",
                "--lease-id",
                "--display-frame-id",
                // #463 PRIV-3.
                "--destination",
            ],
            switches: &["--force"],
            refused: &[],
        },
    ],
    positionals: &[],
};

/// Workflow #434 LAB-5B3: the flags `record status` reads.
pub(crate) const RECORD_STATUS_READS: FlagReads = FlagReads {
    row: "record status",
    parts: &[&RECORD_SESSION_READS],
    positionals: &[],
};

/// Workflow #449 REC-ARCH: the flags `record archive` reads: the recording named by its id and the
/// directory it is copied to; #463 S1-5: and whether the copy holds every frame (`--all-frames`).
pub(crate) const RECORD_ARCHIVE_READS: FlagReads = FlagReads {
    row: "record archive",
    parts: &[
        &RECORD_SESSION_READS,
        &ReadPart {
            options: &["--record-id", "--copy-to"],
            switches: &["--all-frames"],
            refused: &[],
        },
    ],
    positionals: &[],
};

/// Workflow #449 REC-ARCH: the flags `record reopen` reads: the archived recording named by its
/// id.
pub(crate) const RECORD_REOPEN_READS: FlagReads = FlagReads {
    row: "record reopen",
    parts: &[
        &RECORD_SESSION_READS,
        &ReadPart {
            options: &["--record-id"],
            switches: &[],
            refused: &[],
        },
    ],
    positionals: &[],
};

/// #463 S2-1: the flags `record ready` reads: the recording named by its id (active, archived or
/// stopped), else the one the instance's session names. #463 S2-1b: and the package's game, server
/// and locale as `record stop` reads them (`--game` and `--server` are actinglab's global options),
/// which it checks with and writes nowhere.
pub(crate) const RECORD_READY_READS: FlagReads = FlagReads {
    row: "record ready",
    parts: &[
        &RECORD_SESSION_READS,
        &ReadPart {
            // #463 RM-1: and the bound of the warning `record_template_near_threshold`.
            options: &[
                "--record-id",
                "--game",
                "--server",
                "--locale",
                "--template-margin-bound",
            ],
            switches: &[],
            refused: &[],
        },
    ],
    positionals: &[],
};

/// #463 S2-13: the flags `record frames` reads: the step, how many frames each side lists and the
/// recording named by its id.
pub(crate) const RECORD_FRAMES_READS: FlagReads = FlagReads {
    row: "record frames",
    parts: &[
        &RECORD_SESSION_READS,
        &ReadPart {
            options: &["--step", "--before", "--after", "--record-id"],
            switches: &[],
            refused: &[],
        },
    ],
    positionals: &[],
};

/// #463 S2-2: the flags `record review` reads: the recording named by its id (active, archived or
/// stopped), the one step to answer and whether no preview is written. Fix round 1: and the
/// package's game, server and locale as `record ready` reads them (`--game` and `--server` are
/// actinglab's global options), with which `record ready`'s items of each step are checked.
pub(crate) const RECORD_REVIEW_READS: FlagReads = FlagReads {
    row: "record review",
    parts: &[
        &RECORD_SESSION_READS,
        &ReadPart {
            // #463 RM-1: and the bound of the warning `record_template_near_threshold`. #463
            // S1-R: and the ruler every preview carries.
            options: &[
                "--record-id",
                "--step",
                "--game",
                "--server",
                "--locale",
                "--template-margin-bound",
                "--ruler",
            ],
            switches: &["--no-preview"],
            refused: &[],
        },
    ],
    positionals: &[],
};

/// Workflow #434 LAB-5B3: the flags `record candidates` reads; its step id is also
/// its first positional.
pub(crate) const RECORD_CANDIDATES_READS: FlagReads = FlagReads {
    row: "record candidates",
    parts: &[
        &RECORD_SESSION_READS,
        &ReadPart {
            options: &["--step-id"],
            switches: &[],
            refused: &[],
        },
    ],
    positionals: &["<step-id>"],
};

/// Workflow #434 LAB-5B3: the flags `record amend` reads, by path: the drift
/// diagnostics or the step it names (its step id also its first positional), then by the kind of
/// the recorded step: a resource step's fields and the backtest of its frame, or an operation's.
/// The drift path reads the backtest's flags too, which its own list refuses before
/// (`reject_direct_drift_amend_flags`).
pub(crate) const RECORD_AMEND_READS: FlagReads = FlagReads {
    row: "record amend",
    parts: &[
        &RECORD_SESSION_READS,
        &RECORD_AMEND_STEP_READS,
        &RECORD_AMEND_RESOURCE_READS,
        &RECORD_BACKTEST_READS,
        &RECORD_AMEND_OPERATION_READS,
    ],
    positionals: &["<step-id>"],
};

/// `record amend`'s choice of its path and step.
const RECORD_AMEND_STEP_READS: ReadPart = ReadPart {
    options: &["--from-drift-diagnostics", "--step-id"],
    switches: &[],
    refused: &[],
};

/// `record amend` of an anchor, color-probe or verify-template step.
const RECORD_AMEND_RESOURCE_READS: ReadPart = ReadPart {
    options: &[
        "--id",
        "--candidate-index",
        "--auto-candidate",
        "--region",
        "--threshold",
    ],
    switches: &["--color-check", "--no-color-check", "--clear-threshold"],
    refused: &[],
};

/// `record amend` of an operation step.
const RECORD_AMEND_OPERATION_READS: ReadPart = ReadPart {
    options: &["--from", "--to", "--click"],
    switches: &["--destructive", "--non-destructive"],
    refused: &[],
};

/// The flags the backtest of a resource step's frame reads (`backtest_anchor_crop`, the automatic
/// region): the contrast frame and the match metric, for `record step` and `record amend`.
const RECORD_BACKTEST_READS: ReadPart = ReadPart {
    options: &["--contrast-frame", "--negative-frame", "--metric"],
    switches: &[],
    refused: &[],
};

/// Workflow #434 LAB-5B3: the flags `record step` reads, by `--kind`: every kind's,
/// then an anchor's, color probe's or verify template's (its frame and the backtest of it), or an
/// operation's.
pub(crate) const RECORD_STEP_READS: FlagReads = FlagReads {
    row: "record step",
    parts: &[
        &RECORD_SESSION_READS,
        &ReadPart {
            options: &["--kind", "--step-id"],
            switches: &[],
            refused: &[],
        },
        &RECORD_STEP_RESOURCE_READS,
        &RECORD_BACKTEST_READS,
        &RECORD_STEP_OPERATION_READS,
    ],
    positionals: &[],
};

/// `record step` of an anchor, color probe or verify template: the resource and its frame.
const RECORD_STEP_RESOURCE_READS: ReadPart = ReadPart {
    options: &[
        "--id",
        "--region",
        "--threshold",
        "--frame",
        "--source-frame",
        "--artifact-dir",
        "--fresh-delay-ms",
    ],
    switches: &[
        "--color-check",
        "--capture",
        "--current-frame",
        "--require-fresh",
    ],
    refused: &[],
};

/// `record step` of an operation: its pages, its gesture and how long a drag or press lasts.
const RECORD_STEP_OPERATION_READS: ReadPart = ReadPart {
    options: &[
        "--from",
        "--to",
        "--click",
        "--swipe",
        "--drag",
        "--long-press",
        "--long-tap",
        "--duration-ms",
    ],
    switches: &["--destructive"],
    refused: &[],
};

/// Workflow #434 LAB-5B3: the read list of the record action `action`; `None` for `mark` and
/// `stop`, which check their flags against their own lists, and for a word that is no action.
fn record_reads(action: &str) -> Option<&'static FlagReads> {
    Some(match action {
        "start" => &RECORD_START_READS,
        "status" => &RECORD_STATUS_READS,
        "candidates" | "candidate-list" => &RECORD_CANDIDATES_READS,
        "amend" => &RECORD_AMEND_READS,
        "step" => &RECORD_STEP_READS,
        // Workflow #449 REC-ARCH.
        "archive" => &RECORD_ARCHIVE_READS,
        "reopen" => &RECORD_REOPEN_READS,
        // #463 S2-1.
        "ready" => &RECORD_READY_READS,
        // #463 S2-13.
        "frames" => &RECORD_FRAMES_READS,
        // #463 S2-2.
        "review" => &RECORD_REVIEW_READS,
        _ => return None,
    })
}

/// Workflow #434 LAB-5B4: the switches of `record mark` (read with `record_flag_switch`), which
/// take no value from the next word but `true` or `false` (`FlagArgs::parse_switches`); the
/// register reads them (`cli_module::own_flags`).
pub(crate) const RECORD_MARK_SWITCHES: [&str; 12] = [
    "--dry-run",
    "--replace-click",
    "--replace-transition",
    "--close-step",
    "--optional",
    "--not-optional",
    "--no-anchor",
    // #463 R2.
    "--ending",
    // #463 KR-1.
    "--no-key",
    // #506 T2.
    "--maximum",
    // #506 T3.
    "--remove-loop",
    // LINEAR-AGAIN.
    "--remove-again",
];

/// Workflow #434 LAB-5B4: the switch of `record stop` (read with `record_flag_switch`), as
/// [`RECORD_MARK_SWITCHES`].
pub(crate) const RECORD_STOP_SWITCHES: [&str; 1] = ["--dry-run"];

/// Workflow #434 LAB-5B4: the flags of `record <action>` after the action's word: a read list's
/// action's parsed by its list, which refuses a word it does not hold; `mark`'s and `stop`'s with
/// their switches taking no value from the next word (they check their flags against their own
/// lists); a word that is no action's as before, which the action's match refuses.
fn record_flags(action: &str, args: &[String]) -> CliOutcome<FlagArgs> {
    if let Some(list) = record_reads(action) {
        return FlagArgs::parse_reading(args, list);
    }
    Ok(match action {
        "mark" => FlagArgs::parse_switches(args, &RECORD_MARK_SWITCHES),
        "stop" => FlagArgs::parse_switches(args, &RECORD_STOP_SWITCHES),
        _ => FlagArgs::parse(args)?,
    })
}

pub(crate) fn run_session_record(global: &GlobalOptions, args: &[String]) -> CliOutcome<Value> {
    if let Some(action) = args
        .first()
        .filter(|action| crate::dry_run_gate::RECORD_REFUSED_ACTIONS.contains(&action.as_str()))
    {
        // Workflow #449 REC-ARCH: `record status` shows what `archive` and `reopen` would act on.
        let alternative = if matches!(action.as_str(), "start" | "archive" | "reopen") {
            "record status"
        } else {
            "record candidates"
        };
        crate::dry_run_gate::refuse(
            global,
            &format!("record {action}"),
            Some(alternative),
            json!({"action": action}),
        )?;
    }
    run_session_record_inner(global, args, None)
}

fn run_session_record_inner(
    global: &GlobalOptions,
    args: &[String],
    forced_state_dir: Option<&Path>,
) -> CliOutcome<Value> {
    let action = args.first().map(String::as_str).ok_or_else(|| {
        CliError::usage(
            "session record requires \
             start|status|stop|mark|step|candidates|amend|archive|reopen|ready|frames|review",
        )
    })?;
    // Workflow #434 LAB-5B4: before anything is read or written.
    let flags = record_flags(action, &args[1..])?;
    let config = read_user_config()?;
    let state_dir = forced_state_dir
        .map(Path::to_path_buf)
        .map(Ok)
        .unwrap_or_else(|| session_state_dir_from_flags(&flags))?;
    // #463 S2-13: `record frames` writes nothing, not even the session directory; #463 S2-2:
    // `record review` writes its previews alone, in the recording's own directory.
    if !matches!(action, "frames" | "review") {
        fs::create_dir_all(&state_dir).map_err(|err| {
            CliError::runtime_not_running(format!(
                "failed to create session state dir {}: {err}",
                state_dir.display()
            ))
        })?;
    }
    let instance_id = resolve_instance_id_for_flags(global, &config, &flags)?;
    let record_path = session_record_path(&state_dir, &instance_id);
    let record_lock = record_action_lock(global, action, &state_dir, &instance_id)?;
    match action {
        "start" => {
            let task_id = flags.required("--task-id")?;
            if task_id.trim().is_empty() {
                return Err(CliError::usage("--task-id must not be empty"));
            }
            let lab_options = record_start_lab_options(global, &config, &flags, &instance_id)?;
            record_start_defaults(&lab_options)?;
            let force = flags.bool("--force");
            // #463 S1-7 fix round 2: the header's bytes before this start, which a pause the
            // Runtime refuses puts back (`None`: there is none, or they cannot be read).
            let before = fs::read(&record_path).ok();
            let (replaced, unread) = match (record_path.exists(), force) {
                (false, _) => (None, None),
                (true, false) => (read_json_file::<SessionRecordContext>(&record_path)?, None),
                // #463 S1-7: `--force` replaces the header whatever it holds, as before; only the
                // hold of one that reads is taken over. Fix round 2: one that cannot be read is
                // named in the answer (`replaced_header_unread`), never forgotten in silence.
                (true, true) => match read_json_file::<SessionRecordContext>(&record_path) {
                    Ok(replaced) => (replaced, None),
                    Err(error) => (None, Some(error)),
                },
            };
            if !force
                && let Some(existing) = replaced
                    .as_ref()
                    .filter(|existing| existing.status == "active")
            {
                return Err(CliError::safety_blocked(
                    "record_session_active",
                    format!(
                        "recording session already active for {} with task {}",
                        existing.instance, existing.task_id
                    ),
                    &["session_record"],
                ));
            }
            let display_frame = record_flag_value(&flags, "--display-frame-id")?
                .map(|text| {
                    FrameId::from_text(&text).ok_or_else(|| {
                        CliError::usage(
                            "--display-frame-id needs one observation's artifact.frame_id from frames",
                        )
                    })
                })
                .transpose()?;
            let mut record = new_session_record(&instance_id, &task_id, &flags);
            // #463 S1-7 (`contracts/lab-recording.md`, "A recording holds its instance"): the
            // recording holds its instance; fix round 2: `take` writes the session header naming
            // the hold before it asks the Runtime to pause, and puts it back when the Runtime
            // refuses the pause. Workflow #392 DA-5cd ("A recording's size"): before both, it
            // refuses a display the Runtime last observed at another size than the base size.
            let (mut hold_answer, display_last_observed) = record_hold::take(
                &record_path,
                &mut record,
                replaced
                    .as_ref()
                    .and_then(|replaced| replaced.hold.as_ref()),
                before.as_deref(),
                lab_options.game.as_deref(),
                display_frame,
            )?;
            if let Some(error) = &unread {
                record_hold::replaced_header_unread(&mut hold_answer, &record_path, error);
            }
            // Fix round 2: the header names the hold now; a failure after it carries the hold in
            // its details, since its end releases a pause with that reason.
            let (lab_recording, (flag_state_dir, reachable)) = held_record_lock(&record_lock)
                .and_then(|lock| record_start(lock, &lab_options))
                .and_then(|lab_recording| {
                    record_flag_reachability(&state_dir).map(|reachable| (lab_recording, reachable))
                })
                .map_err(|error| record_hold::with_hold(error, record.hold.as_ref()))?;
            Ok(json!({
                "status": "started",
                "record": record,
                "path": record_path.display().to_string(),
                "auto_recording": false,
                "lab_recording": lab_recording,
                "record_flag_state_dir": flag_state_dir,
                "record_flag_reachable": reachable,
                "hold": hold_answer,
                "display_last_observed": display_last_observed
            }))
        }
        "status" => Ok(json!({
            "status": if record_path.exists() { "available" } else { "not_started" },
            "instance": instance_id,
            "record": read_json_file::<SessionRecordContext>(&record_path)?,
            "path": record_path.display().to_string(),
            "lab": record_status_lab(&state_dir, &instance_id)?,
            // #463 S1-7: what the recording holds: own, foreign, none or kept.
            "hold": record_hold_status(&state_dir, &instance_id)?
        })),
        "stop" => {
            let options = record_stop_options(global, &config, &flags, &instance_id)?;
            let Some(mut record) = read_json_file::<SessionRecordContext>(&record_path)? else {
                return Ok(json!({
                    "status": "not_started",
                    "dry_run": options.dry_run,
                    "instance": instance_id,
                    "path": record_path.display().to_string(),
                    "lab": Value::Null
                }));
            };
            let lock = held_record_lock(&record_lock)?;
            let outcome = record_stop(lock, &options, crate::offline_ocr::lab_ocr())?;
            if options.dry_run {
                return Ok(json!({
                    "status": "validated",
                    "dry_run": true,
                    "record": record,
                    "path": record_path.display().to_string(),
                    "lab": outcome.lab
                }));
            }
            // #463 S1-7: the stop ends the recording, which then releases its own hold; a refused
            // stop returned above and keeps it.
            let held = record.hold.take();
            record.hold = held.as_ref().and_then(RecordingHold::ended);
            record.status = "stopped".to_string();
            record.updated_at_unix_ms = current_unix_ms();
            write_json_file_atomic(&record_path, &record)?;
            record_stop_close(lock)?;
            let ended = record_hold::end(&record_path, &mut record, held)?;
            let mut answer = json!({
                "status": "stopped",
                "dry_run": false,
                "record": record,
                "path": record_path.display().to_string(),
                "lab": outcome.lab
            });
            match ended {
                Ended::Nothing => {}
                Ended::Hold(hold) => answer["hold"] = hold,
                Ended::Kept(kept) => {
                    // Fix round 2: `record stop` of the stopped recording tries the release again.
                    let release = record_hold::release_again(&instance_id, &state_dir, &["stop"]);
                    return Err(kept.answer(
                        &instance_id,
                        "record stop ended the recording (its package, if it has one, is written)",
                        answer,
                        &release,
                    ));
                }
            }
            Ok(answer)
        }
        "mark" => run_record_mark(global, &flags, held_record_lock(&record_lock)?),
        // Workflow #449 REC-ARCH: a recording ended as material only, and reopened later.
        "archive" => run_record_archive(&flags, &record_path, held_record_lock(&record_lock)?),
        "reopen" => run_record_reopen(&flags, &record_path, held_record_lock(&record_lock)?),
        // #463 S2-1: what the recording still lacks before `record stop` can make its package;
        // offline, under no lock (`record_action_lock` takes none for it), writing nothing.
        // #463 S2-1b: with the game, server and locale `record stop` would take.
        "ready" => {
            // #463 RM-1: with the bound of `record_template_near_threshold`, as `record stop`.
            let options = RecordStopOptions {
                template_margin_bound: template_margin_bound(&flags)?,
                ..identity_options(global, &config, &flags, &instance_id)?
            };
            let ready = record_ready(
                &state_dir,
                &instance_id,
                record_flag_value(&flags, "--record-id")?.as_deref(),
                &options,
                crate::offline_ocr::lab_ocr(),
            )?;
            serde_json::to_value(ready).map_err(|error| {
                CliError::usage(format!("failed to encode record ready output: {error}"))
            })
        }
        // #463 S2-13: offline, without the recording lock.
        "frames" => run_record_frames(&flags, &state_dir, &instance_id),
        // #463 S2-2: offline, without the recording lock; it writes its previews alone.
        "review" => run_record_review(global, &config, &flags, &state_dir, &instance_id),
        "step" => {
            let Some(mut record) = read_json_file::<SessionRecordContext>(&record_path)? else {
                return Err(CliError::safety_blocked(
                    "record_session_not_active",
                    format!(
                        "no recording session exists for {}; run session record start first",
                        instance_id
                    ),
                    &["session_record"],
                ));
            };
            if record.status != "active" {
                return Err(CliError::safety_blocked(
                    "record_session_not_active",
                    format!(
                        "recording session for {} is {}, not active",
                        instance_id, record.status
                    ),
                    &["session_record"],
                ));
            }
            let step_context = SessionRecordStepContext {
                global,
                config: &config,
                record: &record,
                state_dir: &state_dir,
            };
            let step = new_session_record_step(&step_context, &flags)?;
            record.steps.push(step.clone());
            record.updated_at_unix_ms = current_unix_ms();
            write_json_file_atomic(&record_path, &record)?;
            Ok(json!({
                "status": "step_recorded",
                "step": step,
                "record": record,
                "path": record_path.display().to_string(),
                "step_count": record.steps.len()
            }))
        }
        "amend" => {
            let Some(mut record) = read_json_file::<SessionRecordContext>(&record_path)? else {
                return Err(CliError::safety_blocked(
                    "record_session_not_active",
                    format!(
                        "no recording session exists for {}; run session record start first",
                        instance_id
                    ),
                    &["session_record"],
                ));
            };
            if record.status != "active" {
                return Err(CliError::safety_blocked(
                    "record_session_not_active",
                    format!(
                        "recording session for {} is {}, not active",
                        instance_id, record.status
                    ),
                    &["session_record"],
                ));
            }
            let amend_context = SessionRecordAmendContext {
                record_id: record.record_id.clone(),
                state_dir: state_dir.clone(),
            };
            if let Some(diagnostics_path) = session_record_drift_diagnostics_path(&flags)? {
                let amend = amend_session_record_from_drift_diagnostics(
                    &amend_context,
                    &mut record,
                    &flags,
                    diagnostics_path,
                )?;
                record.updated_at_unix_ms = current_unix_ms();
                write_json_file_atomic(&record_path, &record)?;
                return Ok(json!({
                    "status": "drift_diagnostics_amended",
                    "amend": amend,
                    "record": record,
                    "path": record_path.display().to_string(),
                    "step_count": record.steps.len()
                }));
            }
            let step_id = record_amend_step_id(&flags)?;
            let Some(step) = record.steps.iter_mut().find(|step| step.step_id == step_id) else {
                return Err(CliError::safety_blocked(
                    "record_step_not_found",
                    format!("recording step does not exist: {step_id}"),
                    &["session_record"],
                ));
            };
            amend_session_record_step(&amend_context, step, &flags)?;
            record.updated_at_unix_ms = current_unix_ms();
            let amended_step = step.clone();
            write_json_file_atomic(&record_path, &record)?;
            Ok(json!({
                "status": "step_amended",
                "step": amended_step,
                "record": record,
                "path": record_path.display().to_string(),
                "step_count": record.steps.len()
            }))
        }
        "candidates" | "candidate-list" => {
            let Some(record) = read_json_file::<SessionRecordContext>(&record_path)? else {
                return Err(CliError::safety_blocked(
                    "record_session_not_active",
                    format!(
                        "no recording session exists for {}; run session record start first",
                        instance_id
                    ),
                    &["session_record"],
                ));
            };
            let step_id = record_candidates_step_id(&flags)?;
            let Some(step) = record.steps.iter().find(|step| step.step_id == step_id) else {
                return Err(CliError::safety_blocked(
                    "record_step_not_found",
                    format!("recording step does not exist: {step_id}"),
                    &["session_record"],
                ));
            };
            session_record_candidate_report(&record, step, &record_path)
        }
        other => Err(CliError::usage(format!(
            "unknown session record action: {other}"
        ))),
    }
}

fn mean_session_record_rect_rgb(frame: &Frame, rect: &SessionRecordRect) -> CliOutcome<[u8; 3]> {
    let crop = crop_frame_rect(frame, rect)?;
    let stride = match crop.pixel_format {
        PixelFormat::Rgb8 => 3usize,
        PixelFormat::Rgba8 => 4usize,
    };
    let mut sum = [0_u64; 3];
    for pixel in crop.pixels.chunks_exact(stride) {
        sum[0] += u64::from(pixel[0]);
        sum[1] += u64::from(pixel[1]);
        sum[2] += u64::from(pixel[2]);
    }
    let count = u64::from(crop.width)
        .checked_mul(u64::from(crop.height))
        .ok_or_else(|| CliError::usage("record color_check pixel count overflow"))?;
    if count == 0 {
        return Err(CliError::usage("record color_check region has no pixels"));
    }
    Ok([
        (sum[0] / count) as u8,
        (sum[1] / count) as u8,
        (sum[2] / count) as u8,
    ])
}

fn session_record_anchor_target_id(anchor_id: &str) -> String {
    format!("page/{anchor_id}")
}

fn new_session_record_step(
    context: &SessionRecordStepContext<'_>,
    flags: &FlagArgs,
) -> CliOutcome<SessionRecordStep> {
    let kind = flags.required("--kind")?;
    let step_id = flags
        .optional("--step-id")
        .filter(|value| value != "true")
        .unwrap_or_else(|| format!("step-{:04}", context.record.steps.len() + 1));
    if step_id.trim().is_empty() {
        return Err(CliError::usage("--step-id must not be empty"));
    }
    if context
        .record
        .steps
        .iter()
        .any(|step| step.step_id == step_id)
    {
        return Err(CliError::safety_blocked(
            "record_step_id_conflict",
            format!("recording step id already exists: {step_id}"),
            &["session_record"],
        ));
    }
    let data = match kind.as_str() {
        "anchor" => new_session_record_anchor_step(context, &step_id, flags)?,
        "color-probe" | "color_probe" => {
            new_session_record_color_probe_step(context, &step_id, flags)?
        }
        "verify-template" | "verify_template" => {
            new_session_record_verify_template_step(context, &step_id, flags)?
        }
        "operation" => new_session_record_operation_step(flags)?,
        other => {
            return Err(CliError::usage(format!(
                "unsupported record step kind: {other}"
            )));
        }
    };
    Ok(SessionRecordStep {
        schema_version: "session-record-step-v0".to_string(),
        step_id,
        created_at_unix_ms: current_unix_ms(),
        updated_at_unix_ms: current_unix_ms(),
        initiator: crate::cli_module::recording_initiator(context.global.via)?.to_owned(),
        data,
    })
}

fn new_session_record_anchor_step(
    context: &SessionRecordStepContext<'_>,
    step_id: &str,
    flags: &FlagArgs,
) -> CliOutcome<SessionRecordStepData> {
    let id = required_non_empty_flag(flags, "--id")?;
    let region = parse_session_record_region(&flags.required("--region")?)?;
    let threshold = parse_optional_unit_f64(flags, "--threshold")?;
    let materialized =
        materialize_anchor_artifact(context, step_id, &id, &region, threshold, flags)?;
    let evaluation = materialized
        .as_ref()
        .map(|materialized| materialized.evaluation.clone())
        .unwrap_or_else(|| SessionRecordStepEvaluation {
            status: "deferred".to_string(),
            reason: "frame_not_provided".to_string(),
            auto_region: None,
            backtest: None,
            contrast_backtest: None,
        });
    let stored_region = materialized
        .as_ref()
        .map(|materialized| materialized.region.clone())
        .unwrap_or(region);
    Ok(SessionRecordStepData::Anchor {
        id,
        region: stored_region,
        color_check: flags.bool("--color-check"),
        threshold,
        frame_provenance: materialized
            .as_ref()
            .map(|materialized| Box::new(materialized.frame_provenance.clone())),
        artifact: materialized.map(|materialized| Box::new(materialized.artifact)),
        evaluation: Box::new(evaluation),
    })
}

fn new_session_record_verify_template_step(
    context: &SessionRecordStepContext<'_>,
    step_id: &str,
    flags: &FlagArgs,
) -> CliOutcome<SessionRecordStepData> {
    let id = required_non_empty_flag(flags, "--id")?;
    let region = parse_session_record_region(&flags.required("--region")?)?;
    let threshold = parse_optional_unit_f64(flags, "--threshold")?;
    let materialized =
        materialize_anchor_artifact(context, step_id, &id, &region, threshold, flags)?;
    let evaluation = materialized
        .as_ref()
        .map(|materialized| materialized.evaluation.clone())
        .unwrap_or_else(|| SessionRecordStepEvaluation {
            status: "deferred".to_string(),
            reason: "frame_not_provided".to_string(),
            auto_region: None,
            backtest: None,
            contrast_backtest: None,
        });
    let stored_region = materialized
        .as_ref()
        .map(|materialized| materialized.region.clone())
        .unwrap_or(region);
    Ok(SessionRecordStepData::VerifyTemplate {
        id,
        region: stored_region,
        threshold,
        frame_provenance: materialized
            .as_ref()
            .map(|materialized| Box::new(materialized.frame_provenance.clone())),
        artifact: materialized.map(|materialized| Box::new(materialized.artifact)),
        evaluation: Box::new(evaluation),
    })
}

fn new_session_record_color_probe_step(
    context: &SessionRecordStepContext<'_>,
    step_id: &str,
    flags: &FlagArgs,
) -> CliOutcome<SessionRecordStepData> {
    let id = required_non_empty_flag(flags, "--id")?;
    let region = parse_session_record_region(&flags.required("--region")?)?;
    let materialized = materialize_color_probe(context, step_id, &id, &region, flags)?;
    let evaluation = materialized
        .as_ref()
        .map(|materialized| materialized.evaluation.clone())
        .unwrap_or_else(|| SessionRecordStepEvaluation {
            status: "deferred".to_string(),
            reason: "frame_not_provided".to_string(),
            auto_region: None,
            backtest: None,
            contrast_backtest: None,
        });
    let stored_region = materialized
        .as_ref()
        .map(|materialized| materialized.region.clone())
        .unwrap_or(region);
    Ok(SessionRecordStepData::ColorProbe {
        id,
        region: stored_region,
        expected: materialized
            .as_ref()
            .map(|materialized| materialized.expected),
        frame_provenance: materialized
            .as_ref()
            .map(|materialized| Box::new(materialized.frame_provenance.clone())),
        evaluation: Box::new(evaluation),
    })
}

fn new_session_record_operation_step(flags: &FlagArgs) -> CliOutcome<SessionRecordStepData> {
    let from = required_non_empty_flag(flags, "--from")?;
    let to = flags
        .optional("--to")
        .filter(|value| value != "true")
        .unwrap_or_else(|| "null".to_string());
    Ok(SessionRecordStepData::Operation {
        from,
        to: if to == "null" { None } else { Some(to) },
        click: parse_session_record_operation_click(flags)?,
        destructive: flags.bool("--destructive"),
    })
}

fn materialize_anchor_artifact(
    context: &SessionRecordStepContext<'_>,
    step_id: &str,
    anchor_id: &str,
    region: &SessionRecordRegion,
    threshold: Option<f64>,
    flags: &FlagArgs,
) -> CliOutcome<Option<MaterializedAnchorArtifact>> {
    let local_frame_path = flags
        .optional_path("--frame")
        .or_else(|| flags.optional_path("--source-frame"));
    let capture_current_frame = flags.bool("--capture") || flags.bool("--current-frame");
    if local_frame_path.is_some() && capture_current_frame {
        return Err(CliError::usage(
            "record anchor requires either --frame/--source-frame or --capture, not both",
        ));
    }
    if local_frame_path.is_none() && !capture_current_frame {
        return Ok(None);
    }
    let artifact_dir = session_record_artifact_dir(
        context.state_dir,
        &context.record.record_id,
        flags.optional_path("--artifact-dir").as_deref(),
    )?;
    let source_frame = if capture_current_frame {
        capture_session_record_source_frame(
            context.global,
            context.config,
            flags,
            &artifact_dir,
            step_id,
            anchor_id,
        )?
    } else {
        let frame_path = local_frame_path.expect("checked local frame path");
        read_session_record_source_frame(&frame_path)?
    };
    let resolution =
        resolve_session_record_anchor_rect(&source_frame.frame, region, threshold, flags)?;
    materialize_anchor_artifact_from_source(
        source_frame,
        resolution,
        &artifact_dir,
        step_id,
        anchor_id,
        threshold,
        flags,
    )
    .map(Some)
}

struct MaterializedColorProbe {
    region: SessionRecordRegion,
    expected: [u8; 3],
    frame_provenance: SessionRecordFrameProvenance,
    evaluation: SessionRecordStepEvaluation,
}

fn materialize_color_probe(
    context: &SessionRecordStepContext<'_>,
    step_id: &str,
    probe_id: &str,
    region: &SessionRecordRegion,
    flags: &FlagArgs,
) -> CliOutcome<Option<MaterializedColorProbe>> {
    let local_frame_path = flags
        .optional_path("--frame")
        .or_else(|| flags.optional_path("--source-frame"));
    let capture_current_frame = flags.bool("--capture") || flags.bool("--current-frame");
    if local_frame_path.is_some() && capture_current_frame {
        return Err(CliError::usage(
            "record color-probe requires either --frame/--source-frame or --capture, not both",
        ));
    }
    if local_frame_path.is_none() && !capture_current_frame {
        return Ok(None);
    }
    let artifact_dir = session_record_artifact_dir(
        context.state_dir,
        &context.record.record_id,
        flags.optional_path("--artifact-dir").as_deref(),
    )?;
    let source_frame = if capture_current_frame {
        capture_session_record_source_frame(
            context.global,
            context.config,
            flags,
            &artifact_dir,
            step_id,
            probe_id,
        )?
    } else {
        let frame_path = local_frame_path.expect("checked local frame path");
        read_session_record_source_frame(&frame_path)?
    };
    let resolution = resolve_session_record_anchor_rect(&source_frame.frame, region, None, flags)?;
    let expected = mean_session_record_rect_rgb(&source_frame.frame, &resolution.rect)?;
    Ok(Some(MaterializedColorProbe {
        region: SessionRecordRegion::Rect {
            rect: resolution.rect.clone(),
        },
        expected,
        frame_provenance: session_record_frame_provenance(source_frame),
        evaluation: SessionRecordStepEvaluation {
            status: "passed".to_string(),
            reason: "color_probe_sampled".to_string(),
            auto_region: resolution.auto_region,
            backtest: None,
            contrast_backtest: None,
        },
    }))
}

fn read_session_record_source_frame(frame_path: &Path) -> CliOutcome<SessionRecordSourceFrame> {
    let frame_png = fs::read(frame_path).map_err(|err| {
        CliError::usage(format!(
            "failed to read record source frame {}: {err}",
            frame_path.display()
        ))
    })?;
    let frame = Frame::from_png(frame_png.clone(), CaptureBackendName::AdbScreencap)
        .map_err(|err| CliError::usage(format!("failed to decode record source frame: {err}")))?;
    Ok(SessionRecordSourceFrame {
        frame,
        png: frame_png,
        source: "local_png".to_string(),
        path: frame_path.to_path_buf(),
        recorded_at_unix_ms: current_unix_ms(),
        capture_backend: None,
        freshness: None,
        capture_attempts: Vec::new(),
    })
}

fn session_record_artifact_root(state_dir: &Path, record_id: &str) -> PathBuf {
    state_dir
        .join("record-artifacts")
        .join(safe_file_stem(record_id))
}

fn session_record_artifact_dir(
    state_dir: &Path,
    record_id: &str,
    requested: Option<&Path>,
) -> CliOutcome<PathBuf> {
    let default_dir = session_record_artifact_root(state_dir, record_id);
    let candidate = requested.unwrap_or(default_dir.as_path());
    let resolved = ensure_path_within(
        state_dir,
        candidate,
        "record artifact directory",
        &["record", "artifact_dir"],
    )?;
    fs::create_dir_all(&resolved).map_err(|err| {
        CliError::usage(format!(
            "failed to create record artifact dir {}: {err}",
            resolved.display()
        ))
    })?;
    ensure_path_within(
        state_dir,
        &resolved,
        "record artifact directory",
        &["record", "artifact_dir"],
    )
}

fn capture_session_record_source_frame(
    global: &GlobalOptions,
    config: &UserConfig,
    flags: &FlagArgs,
    artifact_dir: &Path,
    step_id: &str,
    anchor_id: &str,
) -> CliOutcome<SessionRecordSourceFrame> {
    let device_config = device_config(global, config)?;
    let requested = device_config.capture_backend;
    let fresh_delay = parse_optional_duration_ms(flags, "--fresh-delay-ms", 160)?;
    let captured = capture_for_command(
        &device_config,
        requested,
        flags.bool("--require-fresh"),
        fresh_delay,
    )?;
    let png = captured.frame.png_for_artifact().map_err(|err| {
        CliError::device(format!("failed to encode record source capture: {err}"))
    })?;
    fs::create_dir_all(artifact_dir).map_err(|err| {
        CliError::usage(format!(
            "failed to create record artifact dir {}: {err}",
            artifact_dir.display()
        ))
    })?;
    let source_path = artifact_dir.join(format!(
        "source-frame-{}-{}.png",
        safe_file_stem(step_id),
        safe_file_stem(anchor_id)
    ));
    fs::write(&source_path, &png).map_err(|err| {
        CliError::usage(format!(
            "failed to write record source frame {}: {err}",
            source_path.display()
        ))
    })?;
    Ok(SessionRecordSourceFrame {
        capture_backend: Some(captured.frame.backend_name.as_str().to_string()),
        freshness: Some(captured.freshness),
        capture_attempts: captured.attempts,
        frame: captured.frame,
        png,
        source: "current_capture".to_string(),
        path: source_path,
        recorded_at_unix_ms: current_unix_ms(),
    })
}

fn session_record_frame_provenance(
    source_frame: SessionRecordSourceFrame,
) -> SessionRecordFrameProvenance {
    SessionRecordFrameProvenance {
        source: source_frame.source,
        path: source_frame.path.display().to_string(),
        sha256: hex_sha256(&source_frame.png),
        width: source_frame.frame.width,
        height: source_frame.frame.height,
        recorded_at_unix_ms: source_frame.recorded_at_unix_ms,
        capture_backend: source_frame.capture_backend,
        freshness: source_frame.freshness,
        capture_attempts: source_frame.capture_attempts,
    }
}

pub(crate) fn materialize_anchor_artifact_from_source(
    source_frame: SessionRecordSourceFrame,
    resolution: SessionRecordAnchorRegionResolution,
    artifact_dir: &Path,
    step_id: &str,
    anchor_id: &str,
    threshold: Option<f64>,
    flags: &FlagArgs,
) -> CliOutcome<MaterializedAnchorArtifact> {
    let rect = &resolution.rect;
    let crop = crop_frame_rect(&source_frame.frame, rect)?;
    let crop_png = crop
        .png_for_artifact()
        .map_err(|err| CliError::usage(format!("failed to encode record anchor crop: {err}")))?;
    let mut evaluation =
        backtest_anchor_crop(&source_frame.frame, rect, &crop_png, threshold, flags)?;
    evaluation.auto_region = resolution.auto_region;
    fs::create_dir_all(artifact_dir).map_err(|err| {
        CliError::usage(format!(
            "failed to create record artifact dir {}: {err}",
            artifact_dir.display()
        ))
    })?;
    let artifact_path = artifact_dir.join(format!(
        "anchor-{}-{}.png",
        safe_file_stem(step_id),
        safe_file_stem(anchor_id)
    ));
    fs::write(&artifact_path, &crop_png).map_err(|err| {
        CliError::usage(format!(
            "failed to write record anchor artifact {}: {err}",
            artifact_path.display()
        ))
    })?;
    Ok(MaterializedAnchorArtifact {
        region: SessionRecordRegion::Rect {
            rect: resolution.rect.clone(),
        },
        frame_provenance: session_record_frame_provenance(source_frame),
        artifact: SessionRecordAnchorArtifact {
            kind: "template_crop".to_string(),
            path: artifact_path.display().to_string(),
            sha256: hex_sha256(&crop_png),
            width: crop.width,
            height: crop.height,
            region: resolution.rect,
        },
        evaluation,
    })
}

fn backtest_anchor_crop(
    frame: &Frame,
    rect: &SessionRecordRect,
    crop_png: &[u8],
    threshold: Option<f64>,
    flags: &FlagArgs,
) -> CliOutcome<SessionRecordStepEvaluation> {
    let metric = parse_match_metric_flag(flags)?;
    let threshold = threshold.unwrap_or(0.95) as f32;
    let backtest = match_anchor_crop_in_frame(
        frame,
        rect,
        crop_png,
        metric,
        threshold,
        "local_png_self_test",
    )?;
    let contrast_backtest =
        backtest_contrast_anchor_crop(rect, crop_png, metric, threshold, flags)?;
    let positive_passed = backtest.passed;
    let contrast_passed = contrast_backtest
        .as_ref()
        .map(|backtest| backtest.passed)
        .unwrap_or(true);
    let passed = positive_passed && contrast_passed;
    let reason = if !positive_passed {
        "self_backtest_below_threshold"
    } else if !contrast_passed {
        "contrast_backtest_matched"
    } else if contrast_backtest.is_some() {
        "self_and_contrast_backtest_passed"
    } else {
        "self_backtest_passed"
    };
    Ok(SessionRecordStepEvaluation {
        status: if passed { "passed" } else { "failed" }.to_string(),
        reason: reason.to_string(),
        auto_region: None,
        backtest: Some(backtest),
        contrast_backtest,
    })
}

fn resolve_session_record_anchor_rect(
    frame: &Frame,
    region: &SessionRecordRegion,
    threshold: Option<f64>,
    flags: &FlagArgs,
) -> CliOutcome<SessionRecordAnchorRegionResolution> {
    match region {
        SessionRecordRegion::Auto => auto_session_record_anchor_rect(frame, threshold, flags),
        SessionRecordRegion::Rect { rect } => Ok(SessionRecordAnchorRegionResolution {
            rect: rect.clone(),
            auto_region: None,
        }),
    }
}

fn auto_session_record_anchor_rect(
    frame: &Frame,
    threshold: Option<f64>,
    flags: &FlagArgs,
) -> CliOutcome<SessionRecordAnchorRegionResolution> {
    if frame.width == 0 || frame.height == 0 {
        return Err(CliError::usage(
            "record anchor auto region requires a non-empty source frame",
        ));
    }
    let width = auto_session_record_axis_len(frame.width);
    let height = auto_session_record_axis_len(frame.height);
    let contrast_frame = read_session_record_contrast_frame(flags)?;
    let metric = if contrast_frame.is_some() {
        Some(parse_match_metric_flag(flags)?)
    } else {
        None
    };
    let match_threshold = threshold.unwrap_or(0.95) as f32;
    let mut candidates = Vec::new();
    for y in auto_session_record_axis_positions(frame.height, height) {
        for x in auto_session_record_axis_positions(frame.width, width) {
            let rect = SessionRecordRect {
                x: i32::try_from(x)
                    .map_err(|_| CliError::usage("record anchor auto x exceeds i32"))?,
                y: i32::try_from(y)
                    .map_err(|_| CliError::usage("record anchor auto y exceeds i32"))?,
                width: i32::try_from(width)
                    .map_err(|_| CliError::usage("record anchor auto width exceeds i32"))?,
                height: i32::try_from(height)
                    .map_err(|_| CliError::usage("record anchor auto height exceeds i32"))?,
            };
            let score = score_session_record_region_luma_variance(frame, &rect)?;
            let (contrast_score, contrast_passed) = if let Some(contrast_frame) = &contrast_frame {
                let crop = crop_frame_rect(frame, &rect)?;
                let crop_png = crop.png_for_artifact().map_err(|err| {
                    CliError::usage(format!("failed to encode record auto-region crop: {err}"))
                })?;
                let backtest = match_anchor_crop_in_frame(
                    &contrast_frame.frame,
                    &rect,
                    &crop_png,
                    metric.ok_or_else(|| {
                        CliError::usage("record auto-region contrast scoring requires match metric")
                    })?,
                    match_threshold,
                    "auto_region_contrast",
                )?;
                (Some(backtest.score), Some(backtest.score < match_threshold))
            } else {
                (None, None)
            };
            candidates.push(SessionRecordAutoRegionCandidate {
                region: rect,
                luma_variance: score,
                contrast_score,
                contrast_passed,
                selected: false,
            });
        }
    }
    let Some((selected_index, selected_reason)) =
        select_session_record_auto_region_candidate(&candidates, contrast_frame.is_some())
    else {
        return Err(CliError::usage(
            "record anchor auto region produced no candidates",
        ));
    };
    let selected = candidates[selected_index].region.clone();
    for (index, candidate) in candidates.iter_mut().enumerate() {
        candidate.selected = index == selected_index;
    }
    Ok(SessionRecordAnchorRegionResolution {
        rect: selected.clone(),
        auto_region: Some(SessionRecordAutoRegionSelection {
            strategy: "bounded_luma_variance_grid_v1".to_string(),
            selected_reason,
            selected,
            candidates,
        }),
    })
}

fn select_session_record_auto_region_candidate(
    candidates: &[SessionRecordAutoRegionCandidate],
    has_contrast: bool,
) -> Option<(usize, String)> {
    let has_discriminating_candidate = candidates
        .iter()
        .any(|candidate| candidate.contrast_passed == Some(true));
    let selected_reason = if has_discriminating_candidate {
        "contrast_rejected_highest_variance"
    } else if has_contrast {
        "lowest_contrast_score"
    } else {
        "highest_luma_variance"
    };
    let mut selected = None;
    for (index, candidate) in candidates.iter().enumerate() {
        let Some(best_index) = selected else {
            selected = Some(index);
            continue;
        };
        if session_record_auto_region_candidate_is_better(
            candidate,
            &candidates[best_index],
            has_discriminating_candidate,
            has_contrast,
        ) {
            selected = Some(index);
        }
    }
    selected.map(|index| (index, selected_reason.to_string()))
}

fn session_record_auto_region_candidate_is_better(
    candidate: &SessionRecordAutoRegionCandidate,
    best: &SessionRecordAutoRegionCandidate,
    prefer_discriminating: bool,
    prefer_lowest_contrast: bool,
) -> bool {
    if prefer_discriminating {
        let candidate_passed = candidate.contrast_passed == Some(true);
        let best_passed = best.contrast_passed == Some(true);
        if candidate_passed != best_passed {
            return candidate_passed;
        }
    }
    if prefer_lowest_contrast {
        match (candidate.contrast_score, best.contrast_score) {
            (Some(candidate_score), Some(best_score))
                if (candidate_score - best_score).abs() > f32::EPSILON =>
            {
                return candidate_score < best_score;
            }
            (Some(_), None) => return true,
            (None, Some(_)) => return false,
            _ => {}
        }
    }
    if (candidate.luma_variance - best.luma_variance).abs() > f64::EPSILON {
        return candidate.luma_variance > best.luma_variance;
    }
    (candidate.region.y, candidate.region.x) < (best.region.y, best.region.x)
}

fn auto_session_record_axis_len(total: u32) -> u32 {
    (total / 3).max(1).min(total)
}

fn auto_session_record_axis_positions(total: u32, len: u32) -> Vec<u32> {
    if total <= len {
        return vec![0];
    }
    let end = total - len;
    let mut positions = vec![0, end / 2, end];
    positions.sort_unstable();
    positions.dedup();
    positions
}

fn score_session_record_region_luma_variance(
    frame: &Frame,
    rect: &SessionRecordRect,
) -> CliOutcome<f64> {
    let stride = match frame.pixel_format {
        PixelFormat::Rgb8 => 3usize,
        PixelFormat::Rgba8 => 4usize,
    };
    let x = usize::try_from(rect.x)
        .map_err(|_| CliError::usage("record anchor auto rect x exceeds usize"))?;
    let y = usize::try_from(rect.y)
        .map_err(|_| CliError::usage("record anchor auto rect y exceeds usize"))?;
    let width = usize::try_from(rect.width)
        .map_err(|_| CliError::usage("record anchor auto rect width exceeds usize"))?;
    let height = usize::try_from(rect.height)
        .map_err(|_| CliError::usage("record anchor auto rect height exceeds usize"))?;
    let frame_width = usize::try_from(frame.width)
        .map_err(|_| CliError::usage("record source frame width exceeds usize"))?;
    let mut count = 0f64;
    let mut sum = 0f64;
    let mut sum_sq = 0f64;
    for row in 0..height {
        for col in 0..width {
            let column = x
                .checked_add(col)
                .ok_or_else(|| CliError::usage("record anchor auto score column overflow"))?;
            let offset = ((y + row)
                .checked_mul(frame_width)
                .and_then(|value| value.checked_add(column))
                .and_then(|value| value.checked_mul(stride)))
            .ok_or_else(|| CliError::usage("record anchor auto score offset overflow"))?;
            let r = f64::from(frame.pixels[offset]);
            let g = f64::from(frame.pixels[offset + 1]);
            let b = f64::from(frame.pixels[offset + 2]);
            let luma = (r + g + b) / 3.0;
            count += 1.0;
            sum += luma;
            sum_sq += luma * luma;
        }
    }
    if count == 0.0 {
        return Err(CliError::usage(
            "record anchor auto region cannot score an empty candidate",
        ));
    }
    let mean = sum / count;
    Ok((sum_sq / count) - (mean * mean))
}

fn match_anchor_crop_in_frame(
    frame: &Frame,
    rect: &SessionRecordRect,
    crop_png: &[u8],
    metric: MatchMetric,
    threshold: f32,
    source: &str,
) -> CliOutcome<SessionRecordAnchorBacktest> {
    let scene = scene_from_frame(frame)?;
    let matched = scene
        .match_template_with_metric(
            crop_png,
            Some(RecognitionRect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            }),
            metric,
        )
        .map_err(|err| CliError::usage(format!("failed to backtest record anchor crop: {err}")))?;
    Ok(SessionRecordAnchorBacktest {
        source: source.to_string(),
        metric: match_metric_name(metric).to_string(),
        region: rect.clone(),
        x: matched.x,
        y: matched.y,
        raw_score: matched.raw_score,
        score: matched.score,
        threshold,
        passed: matched.score >= threshold,
    })
}

fn backtest_contrast_anchor_crop(
    rect: &SessionRecordRect,
    crop_png: &[u8],
    metric: MatchMetric,
    threshold: f32,
    flags: &FlagArgs,
) -> CliOutcome<Option<SessionRecordAnchorContrastBacktest>> {
    let Some(contrast_frame) = read_session_record_contrast_frame(flags)? else {
        return Ok(None);
    };
    let backtest = match_anchor_crop_in_frame(
        &contrast_frame.frame,
        rect,
        crop_png,
        metric,
        threshold,
        "local_png_contrast",
    )?;
    Ok(Some(SessionRecordAnchorContrastBacktest {
        source: "local_png_contrast".to_string(),
        path: contrast_frame.path.display().to_string(),
        sha256: contrast_frame.sha256,
        width: contrast_frame.frame.width,
        height: contrast_frame.frame.height,
        metric: backtest.metric,
        region: backtest.region,
        x: backtest.x,
        y: backtest.y,
        raw_score: backtest.raw_score,
        score: backtest.score,
        threshold: backtest.threshold,
        passed: backtest.score < threshold,
    }))
}

fn read_session_record_contrast_frame(
    flags: &FlagArgs,
) -> CliOutcome<Option<SessionRecordContrastFrame>> {
    let Some(frame_path) = flags
        .optional_path("--contrast-frame")
        .or_else(|| flags.optional_path("--negative-frame"))
    else {
        return Ok(None);
    };
    let frame_png = fs::read(&frame_path).map_err(|err| {
        CliError::usage(format!(
            "failed to read record contrast frame {}: {err}",
            frame_path.display()
        ))
    })?;
    let frame_hash = hex_sha256(&frame_png);
    let frame = Frame::from_png(frame_png, CaptureBackendName::AdbScreencap)
        .map_err(|err| CliError::usage(format!("failed to decode record contrast frame: {err}")))?;
    Ok(Some(SessionRecordContrastFrame {
        frame,
        path: frame_path,
        sha256: frame_hash,
    }))
}

fn crop_frame_rect(frame: &Frame, rect: &SessionRecordRect) -> CliOutcome<Frame> {
    if rect.x < 0 || rect.y < 0 || rect.width <= 0 || rect.height <= 0 {
        return Err(CliError::usage(
            "record anchor crop rect must have non-negative origin and positive size",
        ));
    }
    let x = u32::try_from(rect.x).map_err(|_| CliError::usage("record anchor rect x overflow"))?;
    let y = u32::try_from(rect.y).map_err(|_| CliError::usage("record anchor rect y overflow"))?;
    let width = u32::try_from(rect.width)
        .map_err(|_| CliError::usage("record anchor rect width overflow"))?;
    let height = u32::try_from(rect.height)
        .map_err(|_| CliError::usage("record anchor rect height overflow"))?;
    let right = x
        .checked_add(width)
        .ok_or_else(|| CliError::usage("record anchor crop rect x+width overflow"))?;
    let bottom = y
        .checked_add(height)
        .ok_or_else(|| CliError::usage("record anchor crop rect y+height overflow"))?;
    if right > frame.width || bottom > frame.height {
        return Err(CliError::usage(format!(
            "record anchor crop rect {}x{} at {},{} exceeds frame {}x{}",
            width, height, x, y, frame.width, frame.height
        )));
    }
    let stride = match frame.pixel_format {
        PixelFormat::Rgb8 => 3usize,
        PixelFormat::Rgba8 => 4usize,
    };
    let frame_width = usize::try_from(frame.width)
        .map_err(|_| CliError::usage("record source frame width exceeds usize"))?;
    let x = usize::try_from(x).map_err(|_| CliError::usage("record anchor x exceeds usize"))?;
    let y = usize::try_from(y).map_err(|_| CliError::usage("record anchor y exceeds usize"))?;
    let width =
        usize::try_from(width).map_err(|_| CliError::usage("record anchor width exceeds usize"))?;
    let height = usize::try_from(height)
        .map_err(|_| CliError::usage("record anchor height exceeds usize"))?;
    let row_bytes = width
        .checked_mul(stride)
        .ok_or_else(|| CliError::usage("record anchor row byte length overflow"))?;
    let mut pixels = Vec::with_capacity(
        row_bytes
            .checked_mul(height)
            .ok_or_else(|| CliError::usage("record anchor crop byte length overflow"))?,
    );
    for row in 0..height {
        let offset = ((y + row)
            .checked_mul(frame_width)
            .and_then(|value| value.checked_add(x))
            .and_then(|value| value.checked_mul(stride)))
        .ok_or_else(|| CliError::usage("record anchor crop offset overflow"))?;
        let end = offset
            .checked_add(row_bytes)
            .ok_or_else(|| CliError::usage("record anchor crop row end overflow"))?;
        pixels.extend_from_slice(&frame.pixels[offset..end]);
    }
    Frame::from_pixels(
        u32::try_from(width).map_err(|_| CliError::usage("record anchor width exceeds u32"))?,
        u32::try_from(height).map_err(|_| CliError::usage("record anchor height exceeds u32"))?,
        pixels,
        frame.pixel_format,
        frame.backend_name,
    )
    .map_err(|err| CliError::usage(format!("failed to build record anchor crop frame: {err}")))
}

fn parse_session_record_operation_click(flags: &FlagArgs) -> CliOutcome<SessionRecordClick> {
    let gesture_flags = [
        flags.optional("--click").is_some(),
        flags
            .optional("--swipe")
            .or_else(|| flags.optional("--drag"))
            .is_some(),
        flags
            .optional("--long-press")
            .or_else(|| flags.optional("--long-tap"))
            .is_some(),
    ]
    .into_iter()
    .filter(|present| *present)
    .count();
    if gesture_flags != 1 {
        return Err(CliError::usage(
            "record operation requires exactly one of --click, --swipe/--drag, or --long-press/--long-tap",
        ));
    }
    if let Some(click) = flags.optional("--click").filter(|value| value != "true") {
        return parse_session_record_click(&click);
    }
    if let Some(swipe) = flags
        .optional("--swipe")
        .or_else(|| flags.optional("--drag"))
        .filter(|value| value != "true")
    {
        let (from, to) = parse_session_record_swipe_rects(&swipe)?;
        return Ok(SessionRecordClick::Swipe {
            from,
            to,
            duration_ms: parse_record_duration_ms(flags, 500)?,
        });
    }
    if let Some(long_press) = flags
        .optional("--long-press")
        .or_else(|| flags.optional("--long-tap"))
        .filter(|value| value != "true")
    {
        let (x, y) = parse_point_pair(&long_press)?;
        return Ok(SessionRecordClick::LongPress {
            x,
            y,
            duration_ms: parse_record_duration_ms(flags, 700)?,
        });
    }
    Err(CliError::usage(
        "record operation action parser reached an impossible state",
    ))
}

fn parse_session_record_click(value: &str) -> CliOutcome<SessionRecordClick> {
    if value.trim().is_empty() {
        return Err(CliError::usage("--click must not be empty"));
    }
    if value.contains(',') {
        let (x, y) = parse_point_pair(value)?;
        return Ok(SessionRecordClick::Coord { x, y });
    }
    Ok(SessionRecordClick::Target {
        target: value.to_string(),
    })
}

fn amend_session_record_from_drift_diagnostics(
    context: &SessionRecordAmendContext,
    record: &mut SessionRecordContext,
    flags: &FlagArgs,
    diagnostics_path: PathBuf,
) -> CliOutcome<Value> {
    reject_direct_drift_amend_flags(flags)?;
    let diagnostics = read_session_record_drift_diagnostics(&diagnostics_path)?;
    let selector = flags
        .optional("--step-id")
        .filter(|value| value != "true")
        .or_else(|| flags.positionals.first().cloned());
    if flags.positionals.len() > 1 {
        return Err(CliError::usage(
            "session record amend --from-drift-diagnostics accepts at most one positional selector",
        ));
    }
    let step_index = find_drift_amend_step(record, &diagnostics, selector.as_deref())?;
    let mut amended_step = record.steps[step_index].clone();
    let resource_kind = amend_drift_record_step(context, &mut amended_step, flags, &diagnostics)?;
    let step_id = amended_step.step_id.clone();
    record.steps[step_index] = amended_step;
    Ok(json!({
        "schema_version": "session.record_drift_amend.v0.1",
        "diagnostics_path": diagnostics.path.display().to_string(),
        "target_id": diagnostics.target_id,
        "step_id": step_id,
        "resource_kind": resource_kind,
        "changed_fields": diagnostics.changed_fields,
        "region": diagnostics.region,
        "threshold": diagnostics.threshold,
        "authoring_next": "Review the amended step file and transfer its declarations into packs/<package_id>/; then use package bundle"
    }))
}

/// Workflow #434 LAB-5B4 (the coordinator's ruling): `--holder`, `--lease-holder` and `--lease-id`,
/// which amend never reads, are no longer let through; `record amend`'s read list refuses them,
/// as every flag it does not read, before this list is checked.
fn reject_direct_drift_amend_flags(flags: &FlagArgs) -> CliOutcome<()> {
    const ALLOWED: &[&str] = &[
        "--from-drift-diagnostics",
        "--state-dir",
        "--step-id",
        "--contrast-frame",
    ];
    let unsupported = flags
        .flags
        .keys()
        .filter(|name| !ALLOWED.contains(&name.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if !unsupported.is_empty() {
        return Err(CliError::usage(format!(
            "session record amend --from-drift-diagnostics only accepts drift diagnostics changes; unsupported direct flags: {}",
            unsupported.join(", ")
        )));
    }
    Ok(())
}

fn read_session_record_drift_diagnostics(path: &Path) -> CliOutcome<SessionRecordDriftDiagnostics> {
    let Some(value) = read_json_file::<Value>(path)? else {
        return Err(CliError::usage(format!(
            "session record amend drift diagnostics file is missing: {}",
            path.display()
        )));
    };
    parse_session_record_drift_diagnostics(path.to_path_buf(), &value)
}

pub(crate) fn parse_session_record_drift_diagnostics(
    path: PathBuf,
    value: &Value,
) -> CliOutcome<SessionRecordDriftDiagnostics> {
    let trigger = value
        .get("trigger")
        .and_then(Value::as_str)
        .ok_or_else(|| CliError::usage("drift diagnostics must include trigger: resource_drift"))?;
    if trigger != "resource_drift" {
        return Err(CliError::usage(format!(
            "drift diagnostics trigger must be resource_drift, got {trigger}"
        )));
    }
    let target_id = value
        .get("target_id")
        .or_else(|| value.pointer("/guard/target_id"))
        .and_then(Value::as_str)
        .filter(|target_id| !target_id.trim().is_empty())
        .ok_or_else(|| CliError::usage("drift diagnostics must include target_id"))?
        .to_string();
    let proposed = value.get("proposed_changes");
    let (threshold, proposed_region) = parse_drift_proposed_changes(proposed)?;
    let region = proposed_region
        .or_else(|| {
            value
                .pointer("/measured/matched_rect")
                .map(|rect| parse_session_record_rect_value(rect, "measured.matched_rect"))
        })
        .transpose()?
        .ok_or_else(|| {
            CliError::usage(
                "drift diagnostics must include proposed_changes.region or measured.matched_rect",
            )
        })?;
    let mut changed_fields = vec!["region"];
    if threshold.is_some() {
        changed_fields.push("threshold");
    }
    Ok(SessionRecordDriftDiagnostics {
        path,
        target_id,
        region,
        threshold,
        changed_fields,
    })
}

fn parse_drift_proposed_changes(
    proposed: Option<&Value>,
) -> CliOutcome<(Option<f64>, Option<CliOutcome<SessionRecordRect>>)> {
    let Some(proposed) = proposed else {
        return Ok((None, None));
    };
    let object = proposed.as_object().ok_or_else(|| {
        CliError::usage("drift diagnostics proposed_changes must be an object when provided")
    })?;
    let mut unsupported = object
        .keys()
        .filter(|key| !matches!(key.as_str(), "region" | "threshold"))
        .cloned()
        .collect::<Vec<_>>();
    unsupported.sort();
    if !unsupported.is_empty() {
        return Err(CliError::usage(format!(
            "drift diagnostics proposed_changes contains fields outside the amend whitelist: {}",
            unsupported.join(", ")
        )));
    }
    let threshold = object
        .get("threshold")
        .map(|value| parse_unit_f64_value(value, "proposed_changes.threshold"))
        .transpose()?;
    let region = object
        .get("region")
        .map(|value| parse_session_record_region_value(value, "proposed_changes.region"));
    Ok((threshold, region))
}

fn parse_session_record_region_value(value: &Value, label: &str) -> CliOutcome<SessionRecordRect> {
    if value.get("mode").and_then(Value::as_str) == Some("rect") {
        let rect = value
            .get("rect")
            .ok_or_else(|| CliError::usage(format!("{label}.rect is missing")))?;
        return parse_session_record_rect_value(rect, label);
    }
    parse_session_record_rect_value(value, label)
}

fn parse_session_record_rect_value(value: &Value, label: &str) -> CliOutcome<SessionRecordRect> {
    let field = |name: &str| {
        value
            .get(name)
            .and_then(Value::as_i64)
            .ok_or_else(|| CliError::usage(format!("{label}.{name} must be an integer")))
    };
    let to_i32 = |name: &str, raw: i64| {
        i32::try_from(raw).map_err(|_| {
            CliError::usage(format!("{label}.{name} is outside the supported i32 range"))
        })
    };
    let rect = SessionRecordRect {
        x: to_i32("x", field("x")?)?,
        y: to_i32("y", field("y")?)?,
        width: to_i32("width", field("width")?)?,
        height: to_i32("height", field("height")?)?,
    };
    if rect.width <= 0 || rect.height <= 0 {
        return Err(CliError::usage(format!(
            "{label} dimensions must be positive: {}x{}",
            rect.width, rect.height
        )));
    }
    Ok(rect)
}

fn parse_unit_f64_value(value: &Value, label: &str) -> CliOutcome<f64> {
    let parsed = value
        .as_f64()
        .ok_or_else(|| CliError::usage(format!("{label} must be a number")))?;
    if !parsed.is_finite() || !(0.0..=1.0).contains(&parsed) {
        return Err(CliError::usage(format!(
            "{label} must be a finite number between 0 and 1"
        )));
    }
    Ok(parsed)
}

pub(crate) fn find_drift_amend_step(
    record: &SessionRecordContext,
    diagnostics: &SessionRecordDriftDiagnostics,
    selector: Option<&str>,
) -> CliOutcome<usize> {
    let mut matches = record
        .steps
        .iter()
        .enumerate()
        .filter(|(_, step)| drift_step_matches_target(step, &diagnostics.target_id))
        .filter(|(_, step)| {
            selector.is_none_or(|selector| {
                step.step_id == selector || drift_step_matches_target(step, selector)
            })
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if matches.is_empty() {
        return Err(CliError::safety_blocked(
            "record_drift_target_not_found",
            format!(
                "no anchor or verify-template record step matches drift target '{}'",
                diagnostics.target_id
            ),
            &["session_record", "resource_drift"],
        ));
    }
    if matches.len() > 1 {
        let step_ids = matches
            .iter()
            .map(|index| record.steps[*index].step_id.as_str())
            .collect::<Vec<_>>();
        return Err(CliError::safety_blocked(
            "record_drift_target_ambiguous",
            format!(
                "drift target '{}' matches multiple record steps: {}",
                diagnostics.target_id,
                step_ids.join(", ")
            ),
            &["session_record", "resource_drift"],
        ));
    }
    Ok(matches.remove(0))
}

fn drift_step_matches_target(step: &SessionRecordStep, target: &str) -> bool {
    match &step.data {
        SessionRecordStepData::Anchor { id, .. }
        | SessionRecordStepData::VerifyTemplate { id, .. } => {
            session_record_resource_id_matches_target(id, target)
        }
        SessionRecordStepData::ColorProbe { .. } | SessionRecordStepData::Operation { .. } => false,
    }
}

fn session_record_resource_id_matches_target(id: &str, target: &str) -> bool {
    id == target
        || session_record_anchor_target_id(id) == target
        || target
            .strip_prefix("page/")
            .is_some_and(|stripped| stripped == id)
}

fn amend_drift_record_step(
    context: &SessionRecordAmendContext,
    step: &mut SessionRecordStep,
    flags: &FlagArgs,
    diagnostics: &SessionRecordDriftDiagnostics,
) -> CliOutcome<&'static str> {
    match &mut step.data {
        SessionRecordStepData::Anchor {
            id,
            region,
            color_check,
            threshold,
            frame_provenance,
            artifact,
            evaluation,
        } => {
            *region = SessionRecordRegion::Rect {
                rect: diagnostics.region.clone(),
            };
            if let Some(next_threshold) = diagnostics.threshold {
                *threshold = Some(next_threshold);
            }
            let mut target = SessionRecordAnchorAmendTarget {
                id,
                region,
                color_check,
                threshold,
                frame_provenance,
                artifact,
                evaluation,
            };
            refresh_amended_anchor_artifact(context, &step.step_id, &mut target, flags, None)?;
            step.updated_at_unix_ms = current_unix_ms();
            Ok("anchor")
        }
        SessionRecordStepData::VerifyTemplate {
            id,
            region,
            threshold,
            frame_provenance,
            artifact,
            evaluation,
        } => {
            *region = SessionRecordRegion::Rect {
                rect: diagnostics.region.clone(),
            };
            if let Some(next_threshold) = diagnostics.threshold {
                *threshold = Some(next_threshold);
            }
            let mut target = SessionRecordVerifyTemplateAmendTarget {
                id,
                region,
                threshold,
                frame_provenance,
                artifact,
                evaluation,
            };
            refresh_amended_verify_template(context, &step.step_id, &mut target, flags, None)?;
            step.updated_at_unix_ms = current_unix_ms();
            Ok("verify_template")
        }
        SessionRecordStepData::ColorProbe { .. } | SessionRecordStepData::Operation { .. } => {
            Err(CliError::usage(
                "drift diagnostics amend supports only anchor and verify-template record steps",
            ))
        }
    }
}

fn session_record_candidate_report(
    record: &SessionRecordContext,
    step: &SessionRecordStep,
    record_path: &Path,
) -> CliOutcome<Value> {
    let (resource_kind, resource_id, region, evaluation) = match &step.data {
        SessionRecordStepData::Anchor {
            id,
            region,
            evaluation,
            ..
        } => ("anchor", id, region, evaluation),
        SessionRecordStepData::ColorProbe {
            id,
            region,
            evaluation,
            ..
        } => ("color_probe", id, region, evaluation),
        SessionRecordStepData::VerifyTemplate {
            id,
            region,
            evaluation,
            ..
        } => ("verify_template", id, region, evaluation),
        SessionRecordStepData::Operation { .. } => {
            return Err(CliError::usage(
                "session record candidates requires a resource step with an auto-region candidate report",
            ));
        }
    };
    let Some(auto_region) = &evaluation.auto_region else {
        return Err(CliError::usage(
            "session record candidates requires an existing auto-region candidate report",
        ));
    };
    let selected_index = auto_region
        .candidates
        .iter()
        .position(|candidate| candidate.selected);
    Ok(json!({
        "status": "candidates_listed",
        "record_id": record.record_id.as_str(),
        "task_id": record.task_id.as_str(),
        "instance": record.instance.as_str(),
        "record_status": record.status.as_str(),
        "step_id": step.step_id.as_str(),
        "resource_kind": resource_kind,
        "resource_id": resource_id,
        "anchor_id": resource_id,
        "region": region,
        "evaluation_status": evaluation.status.as_str(),
        "auto_region": auto_region,
        "candidate_count": auto_region.candidates.len(),
        "selected_index": selected_index,
        "path": record_path.display().to_string()
    }))
}

fn amend_session_record_step(
    context: &SessionRecordAmendContext,
    step: &mut SessionRecordStep,
    flags: &FlagArgs,
) -> CliOutcome<()> {
    let step_id = step.step_id.clone();
    let changed = match &mut step.data {
        SessionRecordStepData::Anchor {
            id,
            region,
            color_check,
            threshold,
            frame_provenance,
            artifact,
            evaluation,
        } => {
            let mut target = SessionRecordAnchorAmendTarget {
                id,
                region,
                color_check,
                threshold,
                frame_provenance,
                artifact,
                evaluation,
            };
            amend_anchor_record_step(context, &step_id, &mut target, flags)?
        }
        SessionRecordStepData::ColorProbe {
            id,
            region,
            expected,
            frame_provenance,
            evaluation,
        } => {
            let mut target = SessionRecordColorProbeAmendTarget {
                id,
                region,
                expected,
                frame_provenance,
                evaluation,
            };
            amend_color_probe_record_step(&step_id, &mut target, flags)?
        }
        SessionRecordStepData::VerifyTemplate {
            id,
            region,
            threshold,
            frame_provenance,
            artifact,
            evaluation,
        } => {
            let mut target = SessionRecordVerifyTemplateAmendTarget {
                id,
                region,
                threshold,
                frame_provenance,
                artifact,
                evaluation,
            };
            amend_verify_template_record_step(context, &step_id, &mut target, flags)?
        }
        SessionRecordStepData::Operation {
            from,
            to,
            click,
            destructive,
        } => amend_operation_record_step(from, to, click, destructive, flags)?,
    };
    if !changed {
        return Err(CliError::usage(
            "session record amend did not include any supported fields for this step kind",
        ));
    }
    step.updated_at_unix_ms = current_unix_ms();
    Ok(())
}

fn amend_anchor_record_step(
    context: &SessionRecordAmendContext,
    step_id: &str,
    target: &mut SessionRecordAnchorAmendTarget<'_>,
    flags: &FlagArgs,
) -> CliOutcome<bool> {
    let mut changed = false;
    let mut auto_region_override = None;
    if let Some(value) = flags.optional("--id").filter(|value| value != "true") {
        if value.trim().is_empty() {
            return Err(CliError::usage("--id must not be empty"));
        }
        *target.id = value;
        changed = true;
    }
    if let Some(candidate_index) = parse_session_record_candidate_index(flags)? {
        let selection = select_recorded_auto_region_candidate(target.evaluation, candidate_index)?;
        *target.region = SessionRecordRegion::Rect {
            rect: selection.selected.clone(),
        };
        auto_region_override = Some(selection);
        changed = true;
    }
    if let Some(value) = flags.optional("--region").filter(|value| value != "true") {
        *target.region = parse_session_record_region(&value)?;
        auto_region_override = None;
        changed = true;
    }
    if flags.bool("--color-check") {
        *target.color_check = true;
        changed = true;
    }
    if flags.bool("--no-color-check") {
        *target.color_check = false;
        changed = true;
    }
    if flags.given("--threshold") {
        *target.threshold = parse_optional_unit_f64(flags, "--threshold")?;
        changed = true;
    }
    if flags.bool("--clear-threshold") {
        *target.threshold = None;
        changed = true;
    }
    if changed {
        refresh_amended_anchor_artifact(context, step_id, target, flags, auto_region_override)?;
    }
    Ok(changed)
}

fn amend_color_probe_record_step(
    step_id: &str,
    target: &mut SessionRecordColorProbeAmendTarget<'_>,
    flags: &FlagArgs,
) -> CliOutcome<bool> {
    let mut changed = false;
    let mut auto_region_override = None;
    if let Some(value) = flags.optional("--id").filter(|value| value != "true") {
        if value.trim().is_empty() {
            return Err(CliError::usage("--id must not be empty"));
        }
        *target.id = value;
        changed = true;
    }
    if let Some(candidate_index) = parse_session_record_candidate_index(flags)? {
        let selection = select_recorded_auto_region_candidate(target.evaluation, candidate_index)?;
        *target.region = SessionRecordRegion::Rect {
            rect: selection.selected.clone(),
        };
        auto_region_override = Some(selection);
        changed = true;
    }
    if let Some(value) = flags.optional("--region").filter(|value| value != "true") {
        *target.region = parse_session_record_region(&value)?;
        auto_region_override = None;
        changed = true;
    }
    if changed {
        refresh_amended_color_probe(step_id, target, flags, auto_region_override)?;
    }
    Ok(changed)
}

fn amend_verify_template_record_step(
    context: &SessionRecordAmendContext,
    step_id: &str,
    target: &mut SessionRecordVerifyTemplateAmendTarget<'_>,
    flags: &FlagArgs,
) -> CliOutcome<bool> {
    let mut changed = false;
    let mut auto_region_override = None;
    if let Some(value) = flags.optional("--id").filter(|value| value != "true") {
        if value.trim().is_empty() {
            return Err(CliError::usage("--id must not be empty"));
        }
        *target.id = value;
        changed = true;
    }
    if let Some(candidate_index) = parse_session_record_candidate_index(flags)? {
        let selection = select_recorded_auto_region_candidate(target.evaluation, candidate_index)?;
        *target.region = SessionRecordRegion::Rect {
            rect: selection.selected.clone(),
        };
        auto_region_override = Some(selection);
        changed = true;
    }
    if let Some(value) = flags.optional("--region").filter(|value| value != "true") {
        *target.region = parse_session_record_region(&value)?;
        auto_region_override = None;
        changed = true;
    }
    if flags.given("--threshold") {
        *target.threshold = parse_optional_unit_f64(flags, "--threshold")?;
        changed = true;
    }
    if flags.bool("--clear-threshold") {
        *target.threshold = None;
        changed = true;
    }
    if changed {
        refresh_amended_verify_template(context, step_id, target, flags, auto_region_override)?;
    }
    Ok(changed)
}

fn select_recorded_auto_region_candidate(
    evaluation: &SessionRecordStepEvaluation,
    candidate_index: usize,
) -> CliOutcome<SessionRecordAutoRegionSelection> {
    let Some(auto_region) = &evaluation.auto_region else {
        return Err(CliError::usage(
            "record amend --candidate-index requires an existing auto-region candidate report",
        ));
    };
    let Some(candidate) = auto_region.candidates.get(candidate_index) else {
        return Err(CliError::usage(format!(
            "record amend candidate index {candidate_index} is out of range for {} candidates",
            auto_region.candidates.len()
        )));
    };
    let mut selection = auto_region.clone();
    selection.selected = candidate.region.clone();
    selection.selected_reason = "operator_selected_candidate".to_string();
    for (index, candidate) in selection.candidates.iter_mut().enumerate() {
        candidate.selected = index == candidate_index;
    }
    Ok(selection)
}

fn refresh_amended_anchor_artifact(
    context: &SessionRecordAmendContext,
    step_id: &str,
    target: &mut SessionRecordAnchorAmendTarget<'_>,
    flags: &FlagArgs,
    auto_region_override: Option<SessionRecordAutoRegionSelection>,
) -> CliOutcome<()> {
    let Some(provenance) = target.frame_provenance.as_deref() else {
        *target.evaluation = SessionRecordStepEvaluation {
            status: "deferred".to_string(),
            reason: "amended_without_frame_provenance".to_string(),
            auto_region: None,
            backtest: None,
            contrast_backtest: None,
        };
        return Ok(());
    };
    let source_frame = read_session_record_source_frame_from_provenance(provenance)?;
    let resolution = if let Some(auto_region) = auto_region_override {
        SessionRecordAnchorRegionResolution {
            rect: auto_region.selected.clone(),
            auto_region: Some(auto_region),
        }
    } else {
        resolve_session_record_anchor_rect(
            &source_frame.frame,
            target.region,
            *target.threshold,
            flags,
        )?
    };
    let artifact_dir = amended_anchor_artifact_dir(context, target.artifact.as_deref())?;
    let materialized = materialize_anchor_artifact_from_source(
        source_frame,
        resolution,
        &artifact_dir,
        step_id,
        target.id,
        *target.threshold,
        flags,
    )?;
    *target.region = materialized.region.clone();
    *target.frame_provenance = Some(Box::new(materialized.frame_provenance));
    *target.artifact = Some(Box::new(materialized.artifact));
    *target.evaluation = materialized.evaluation;
    Ok(())
}

fn refresh_amended_color_probe(
    step_id: &str,
    target: &mut SessionRecordColorProbeAmendTarget<'_>,
    flags: &FlagArgs,
    auto_region_override: Option<SessionRecordAutoRegionSelection>,
) -> CliOutcome<()> {
    let Some(provenance) = target.frame_provenance.as_deref() else {
        *target.expected = None;
        *target.evaluation = SessionRecordStepEvaluation {
            status: "deferred".to_string(),
            reason: "amended_without_frame_provenance".to_string(),
            auto_region: None,
            backtest: None,
            contrast_backtest: None,
        };
        return Ok(());
    };
    let source_frame = read_session_record_source_frame_from_provenance(provenance)?;
    let resolution = if let Some(auto_region) = auto_region_override {
        SessionRecordAnchorRegionResolution {
            rect: auto_region.selected.clone(),
            auto_region: Some(auto_region),
        }
    } else {
        resolve_session_record_anchor_rect(&source_frame.frame, target.region, None, flags)?
    };
    let expected = mean_session_record_rect_rgb(&source_frame.frame, &resolution.rect)?;
    *target.region = SessionRecordRegion::Rect {
        rect: resolution.rect.clone(),
    };
    *target.expected = Some(expected);
    *target.frame_provenance = Some(Box::new(session_record_frame_provenance(source_frame)));
    *target.evaluation = SessionRecordStepEvaluation {
        status: "passed".to_string(),
        reason: "color_probe_sampled".to_string(),
        auto_region: resolution.auto_region,
        backtest: None,
        contrast_backtest: None,
    };
    if target.id.trim().is_empty() {
        return Err(CliError::usage(format!(
            "record amend color-probe '{step_id}' id must not be empty"
        )));
    }
    Ok(())
}

fn refresh_amended_verify_template(
    context: &SessionRecordAmendContext,
    step_id: &str,
    target: &mut SessionRecordVerifyTemplateAmendTarget<'_>,
    flags: &FlagArgs,
    auto_region_override: Option<SessionRecordAutoRegionSelection>,
) -> CliOutcome<()> {
    let Some(provenance) = target.frame_provenance.as_deref() else {
        *target.artifact = None;
        *target.evaluation = SessionRecordStepEvaluation {
            status: "deferred".to_string(),
            reason: "amended_without_frame_provenance".to_string(),
            auto_region: None,
            backtest: None,
            contrast_backtest: None,
        };
        return Ok(());
    };
    let source_frame = read_session_record_source_frame_from_provenance(provenance)?;
    let resolution = if let Some(auto_region) = auto_region_override {
        SessionRecordAnchorRegionResolution {
            rect: auto_region.selected.clone(),
            auto_region: Some(auto_region),
        }
    } else {
        resolve_session_record_anchor_rect(
            &source_frame.frame,
            target.region,
            *target.threshold,
            flags,
        )?
    };
    let artifact_dir = amended_anchor_artifact_dir(context, target.artifact.as_deref())?;
    let materialized = materialize_anchor_artifact_from_source(
        source_frame,
        resolution,
        &artifact_dir,
        step_id,
        target.id,
        *target.threshold,
        flags,
    )?;
    *target.region = materialized.region.clone();
    *target.frame_provenance = Some(Box::new(materialized.frame_provenance));
    *target.artifact = Some(Box::new(materialized.artifact));
    *target.evaluation = materialized.evaluation;
    Ok(())
}

fn read_session_record_source_frame_from_provenance(
    provenance: &SessionRecordFrameProvenance,
) -> CliOutcome<SessionRecordSourceFrame> {
    let frame_path = PathBuf::from(&provenance.path);
    let frame_png = fs::read(&frame_path).map_err(|err| {
        CliError::usage(format!(
            "failed to read record source frame {} for amend: {err}",
            frame_path.display()
        ))
    })?;
    let backend_name = match provenance.capture_backend.as_deref() {
        Some("nemu_ipc") => CaptureBackendName::NemuIpc,
        Some("droidcast_raw") => CaptureBackendName::DroidcastRaw,
        _ => CaptureBackendName::AdbScreencap,
    };
    let frame = Frame::from_png(frame_png.clone(), backend_name).map_err(|err| {
        CliError::usage(format!(
            "failed to decode record source frame {} for amend: {err}",
            frame_path.display()
        ))
    })?;
    Ok(SessionRecordSourceFrame {
        frame,
        png: frame_png,
        source: provenance.source.clone(),
        path: frame_path,
        recorded_at_unix_ms: provenance.recorded_at_unix_ms,
        capture_backend: provenance.capture_backend.clone(),
        freshness: provenance.freshness.clone(),
        capture_attempts: provenance.capture_attempts.clone(),
    })
}

fn amended_anchor_artifact_dir(
    context: &SessionRecordAmendContext,
    artifact: Option<&SessionRecordAnchorArtifact>,
) -> CliOutcome<PathBuf> {
    let default_dir = session_record_artifact_root(&context.state_dir, &context.record_id);
    let candidate = artifact
        .and_then(|artifact| Path::new(&artifact.path).parent().map(Path::to_path_buf))
        .unwrap_or(default_dir);
    ensure_path_within(
        &context.state_dir,
        &candidate,
        "record amend artifact directory",
        &["record", "artifact_dir"],
    )
}

fn amend_operation_record_step(
    from: &mut String,
    to: &mut Option<String>,
    click: &mut SessionRecordClick,
    destructive: &mut bool,
    flags: &FlagArgs,
) -> CliOutcome<bool> {
    let mut changed = false;
    if let Some(value) = flags.optional("--from").filter(|value| value != "true") {
        if value.trim().is_empty() {
            return Err(CliError::usage("--from must not be empty"));
        }
        *from = value;
        changed = true;
    }
    if let Some(value) = flags.optional("--to").filter(|value| value != "true") {
        if value.trim().is_empty() {
            return Err(CliError::usage("--to must not be empty"));
        }
        *to = if value == "null" { None } else { Some(value) };
        changed = true;
    }
    if let Some(value) = flags.optional("--click").filter(|value| value != "true") {
        *click = parse_session_record_click(&value)?;
        changed = true;
    }
    if flags.bool("--destructive") {
        *destructive = true;
        changed = true;
    }
    if flags.bool("--non-destructive") {
        *destructive = false;
        changed = true;
    }
    Ok(changed)
}

fn session_record_path(state_dir: &Path, instance_id: &str) -> PathBuf {
    state_dir.join(format!("record-{}.json", safe_file_stem(instance_id)))
}

fn new_session_record(instance: &str, task_id: &str, flags: &FlagArgs) -> SessionRecordContext {
    let now = current_unix_ms();
    let holder = flags
        .optional("--holder")
        .or_else(|| flags.optional("--lease-holder"))
        .filter(|value| value != "true");
    let record_id = flags
        .optional("--record-id")
        .filter(|value| value != "true")
        .unwrap_or_else(|| {
            format!(
                "{now}-{}-{}",
                std::process::id(),
                safe_file_stem(task_id.trim())
            )
        });
    SessionRecordContext {
        schema_version: "session-record-v0".to_string(),
        record_id,
        task_id: task_id.trim().to_string(),
        instance: instance.to_string(),
        status: "active".to_string(),
        holder,
        lease_id: flags.optional("--lease-id").filter(|value| value != "true"),
        started_at_unix_ms: now,
        updated_at_unix_ms: now,
        steps: Vec::new(),
        // #463 S1-7: `record start` sets it once the hold is taken.
        hold: None,
    }
}

/// R20: every state-writing record action holds the per-instance recording lock for the
/// whole command; `status` and `candidates` only read.
fn record_action_lock(
    global: &GlobalOptions,
    action: &str,
    state_dir: &Path,
    instance_id: &str,
) -> CliOutcome<Option<RecordingLock>> {
    if !matches!(
        action,
        "start" | "stop" | "mark" | "step" | "amend" | "archive" | "reopen"
    ) {
        return Ok(None);
    }
    // Workflow #434 LAB-2: every step and mark the command adds carries the process's initiator
    // (fix 1: `Lab-MCP` through MCP's actinglab child, `--via mcp`).
    let initiator = crate::cli_module::recording_initiator(global.via)?;
    RecordingLock::acquire(
        state_dir,
        instance_id,
        &format!("record {action}"),
        initiator,
    )
    .map(Some)
}

fn held_record_lock(lock: &Option<RecordingLock>) -> CliOutcome<&RecordingLock> {
    lock.as_ref()
        .ok_or_else(|| CliError::usage("this record action runs without the recording lock"))
}

/// Lab recording options of `record start`, validated before the session file is written.
fn record_start_lab_options(
    global: &GlobalOptions,
    config: &UserConfig,
    flags: &FlagArgs,
    instance_id: &str,
) -> CliOutcome<RecordStartOptions> {
    let instance = config.instances.get(instance_id);
    let game = flags
        .optional("--game")
        .filter(|value| value != "true")
        .or_else(|| global.game.clone())
        .or_else(|| instance.and_then(|instance| instance.game.clone()))
        .map(|game| canonical_game(&game))
        .transpose()?;
    let server = flags
        .optional("--server")
        .filter(|value| value != "true")
        .or_else(|| global.server.clone())
        .or_else(|| instance.and_then(|instance| instance.server.clone()))
        .map(|server| canonical_server(&server))
        .transpose()?;
    let locale = record_flag_value(flags, "--locale")?
        .map(|locale| canonical_locale(&locale))
        .transpose()?;
    let template_threshold = record_flag_value(flags, "--template-threshold")?
        .map(|value| {
            value.parse::<f64>().map_err(|error| {
                CliError::usage(format!("--template-threshold '{value}': {error}"))
            })
        })
        .transpose()?;
    Ok(RecordStartOptions {
        game,
        server,
        locale,
        match_metric: record_flag_value(flags, "--metric")?,
        template_threshold,
        base_size: recording_base(),
        // #463 PRIV-3: absent, public.
        destination: destination_flag(flags)?.unwrap_or_default(),
    })
}

/// #463 PRIV-3 (`contracts/lab-recording.md`, "A recording's destination"): the destination
/// `--destination` (MCP `destination`) gives `record start` and `record stop`, `None` without the
/// flag. The command line hands the flag on as written, so its word is checked here against the
/// closed list the operation table gives it (`RecordDestination::WORDS`), and another word is
/// answered as `--ruler` answers one: `validation_failed`, its text naming the words and the word
/// given.
fn destination_flag(flags: &FlagArgs) -> CliOutcome<Option<RecordDestination>> {
    record_flag_value(flags, "--destination")?
        .map(|word| {
            RecordDestination::from_word(&word).ok_or_else(|| {
                CliError::usage(format!(
                    "--destination must be {}, got {word}",
                    RecordDestination::WORDS.join(" or ")
                ))
            })
        })
        .transpose()
}

/// Workflow #392 DA-5cd fix round 1 (`contracts/lab-recording.md`, "A recording's size"): the base
/// size `record start` writes in the recording's header, `STANDARD_PACK_BASE_SIZE`; the first frame
/// that enters the recording is checked against it.
#[cfg(not(test))]
fn recording_base() -> Option<actingcommand_lab::RecordSize> {
    Some(actingcommand_lab::RECORDING_BASE_SIZE)
}

/// Test-only: the base size the unit tests' `record start` writes, the one this thread set
/// ([`recording_base_for_tests`]), none by default: a recording of the unit tests' small frames
/// keeps the judgement of a recording whose header names no base size, and a test of the installed
/// value sets `RECORDING_BASE_SIZE`. The program the integration tests run writes the installed
/// value.
#[cfg(test)]
fn recording_base() -> Option<actingcommand_lab::RecordSize> {
    recording_base_for_tests::get()
}

/// Test-only (Workflow #392 DA-5cd fix round 1): the base size this thread's `record start` writes
/// in a recording's header, none until a test sets one.
#[cfg(test)]
pub(crate) mod recording_base_for_tests {
    use actingcommand_lab::RecordSize;
    use std::cell::Cell;

    thread_local! {
        static BASE: Cell<Option<RecordSize>> = const { Cell::new(None) };
    }

    /// This thread's `record start` writes `base` until the answer drops.
    pub(crate) fn set(base: RecordSize) -> Reset {
        BASE.with(|cell| cell.set(Some(base)));
        Reset
    }

    /// What this thread's `record start` writes.
    pub(super) fn get() -> Option<RecordSize> {
        BASE.with(Cell::get)
    }

    /// Writes none again when it drops.
    pub(crate) struct Reset;

    impl Drop for Reset {
        fn drop(&mut self) {
            BASE.with(|cell| cell.set(None));
        }
    }
}

pub(crate) const RECORD_STOP_FLAGS: &[&str] = &[
    "--lab-dir",
    "--package-id",
    "--requires",
    "--game",
    "--server",
    "--locale",
    "--timeout-ms",
    "--arrival-timeout-ms",
    "--application-arrival-timeout-ms",
    "--dry-run",
    "--state-dir",
    "--instance",
    // #463 RM-1.
    "--template-margin-bound",
    // #463 PRIV-3.
    "--destination",
];

/// `record stop` options (Workflow #336 L4). Unknown flags and positional arguments are
/// refused, so a mistyped `--lab-dir` cannot silently skip the package directory.
fn record_stop_options(
    global: &GlobalOptions,
    config: &UserConfig,
    flags: &FlagArgs,
    instance_id: &str,
) -> CliOutcome<RecordStopOptions> {
    if !flags.positionals.is_empty() {
        return Err(CliError::usage(format!(
            "record stop takes flags only; unexpected arguments: {}",
            flags.positionals.join(" ")
        )));
    }
    let unknown = flags
        .flags
        .keys()
        .filter(|name| !RECORD_STOP_FLAGS.contains(&name.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if !unknown.is_empty() {
        return Err(CliError::usage(format!(
            "record stop does not accept: {}",
            unknown.join(", ")
        )));
    }
    let millis = |name: &str| -> CliOutcome<Option<u64>> {
        record_flag_value(flags, name)?
            .map(|value| {
                value.parse::<u64>().map_err(|error| {
                    CliError::usage(format!("{name} '{value}' is not milliseconds: {error}"))
                })
            })
            .transpose()
    };
    let identity = identity_options(global, config, flags, instance_id)?;
    Ok(RecordStopOptions {
        lab_dir: record_flag_value(flags, "--lab-dir")?,
        package_id: record_flag_value(flags, "--package-id")?,
        requires: record_flag_value(flags, "--requires")?,
        timeout_ms: millis("--timeout-ms")?,
        arrival_timeout_ms: millis("--arrival-timeout-ms")?,
        application_arrival_timeout_ms: millis("--application-arrival-timeout-ms")?,
        dry_run: global.dry_run || record_flag_switch(flags, "--dry-run")?,
        template_margin_bound: template_margin_bound(flags)?,
        // #463 PRIV-3: another word than the recording's changes it and generates again.
        destination: destination_flag(flags)?,
        ..identity
    })
}

/// #463 RM-1: `--template-margin-bound <d>` of `record stop`, `record ready` and `record review`, the
/// bound of the warning `record_template_near_threshold`, as its text gives it; a text that is no
/// decimal number is refused here (`validation_failed`, exit 1 on actinglab's own line), one outside
/// 0..=1 by the Lab, before anything is read; absent: the Lab's default.
fn template_margin_bound(flags: &FlagArgs) -> CliOutcome<Option<f64>> {
    record_flag_value(flags, "--template-margin-bound")?
        .map(|value| {
            value.parse::<f64>().map_err(|error| {
                CliError::usage(format!(
                    "--template-margin-bound '{value}' is not a decimal number: {error}"
                ))
            })
        })
        .transpose()
}

/// #463 S2-1b: the options that name the package's game, server and locale, read alike by `record
/// stop` and by `record ready` (which checks with them and writes none of them): `--game` and
/// `--server` (actinglab's global options) and `--locale` as given, each canonical, one out of its
/// form refused `validation_failed` on both commands (exit 1 on actinglab's own line, as every
/// refusal: `cli_module::own_line`); the Lab's instance configuration's game and server
/// (`default_*`); and the reader of the game and server the installation the program runs from
/// binds the instance to (`installed`, [`installed_identity`]), which fix round 1 calls only when
/// the others do not give both (`recording_api::package_identity`). The recording's own come
/// between the given ones and the Lab's (`record stop`'s settings). #463 S2-2 fix round 1: `record
/// review` reads them by it too, as `record ready` does.
fn identity_options(
    global: &GlobalOptions,
    config: &UserConfig,
    flags: &FlagArgs,
    instance_id: &str,
) -> CliOutcome<RecordStopOptions> {
    let game = record_flag_value(flags, "--game")?
        .or_else(|| global.game.clone())
        .map(|game| canonical_game(&game))
        .transpose()?;
    let server = record_flag_value(flags, "--server")?
        .or_else(|| global.server.clone())
        .map(|server| canonical_server(&server))
        .transpose()?;
    let locale = record_flag_value(flags, "--locale")?
        .map(|locale| canonical_locale(&locale))
        .transpose()?;
    let instance = config.instances.get(instance_id);
    let default_game = instance
        .and_then(|instance| instance.game.clone())
        .map(|game| canonical_game(&game))
        .transpose()?;
    let default_server = instance
        .and_then(|instance| instance.server.clone())
        .map(|server| canonical_server(&server))
        .transpose()?;
    let instance = instance_id.to_owned();
    Ok(RecordStopOptions {
        game,
        server,
        locale,
        default_game,
        default_server,
        installed: InstalledRow::new(move || installed_identity(&instance)),
        ..RecordStopOptions::default()
    })
}

/// #463 S2-1b: the game and server the configuration of the installation this program runs from
/// binds the instance `instance_id` to: located as the CLI module's rows locate the installation
/// (`cli_module::place::installation_location`), its selected configuration read by the reader of
/// `actinglab`'s and MCP's `packs` (`lab_ops::packs::instance_binding`, the instance's row of
/// `policy.facts.instances`), each value canonical. Outside an installation, or where the
/// installation cannot be located, its configuration cannot be read, names no such instance or
/// row, or names a value out of its form, there is no row (fix round 1: the row gives both parts
/// or neither): nothing is refused, and nothing of the configuration is kept, printed or logged.
/// Called only when it is needed (`recording_api::package_identity`).
fn installed_identity(instance_id: &str) -> Option<InstalledIdentity> {
    #[cfg(test)]
    installed_reads::add();
    let Some(Ok(location)) = crate::cli_module::place::installation_location() else {
        return None;
    };
    let Ok(Some(binding)) =
        actingcommand_lab_ops::packs::instance_binding(&location.config, instance_id)
    else {
        return None;
    };
    Some(InstalledIdentity {
        game: canonical_game(&binding.game_id).ok()?,
        server: canonical_server(&binding.server_id).ok()?,
    })
}

/// Test-only (#463 S2-1b fix round 1): how many times this thread called [`installed_identity`],
/// the one place `record ready` and `record stop` locate the installation and open its
/// configuration, so that a test tells whether a command opened it.
#[cfg(test)]
pub(crate) mod installed_reads {
    use std::cell::Cell;

    thread_local! {
        static READS: Cell<usize> = const { Cell::new(0) };
    }

    /// The calls so far on this thread.
    pub(crate) fn count() -> usize {
        READS.with(Cell::get)
    }

    /// One more call.
    pub(super) fn add() {
        READS.with(|reads| reads.set(reads.get() + 1));
    }
}

/// A single-valued flag with a value: given twice or without a value is a usage error.
fn record_flag_value(flags: &FlagArgs, name: &str) -> CliOutcome<Option<String>> {
    let values = flags.values(name);
    match values.as_slice() {
        [] => Ok(None),
        [value] if value != "true" => Ok(Some(value.clone())),
        [_] => Err(CliError::usage(format!("{name} needs a value"))),
        _ => Err(CliError::usage(format!("{name} may be given once"))),
    }
}

/// A switch flag: present without a value.
fn record_flag_switch(flags: &FlagArgs, name: &str) -> CliOutcome<bool> {
    let values = flags.values(name);
    match values.as_slice() {
        [] => Ok(false),
        [value] if value == "true" => Ok(true),
        [_] => Err(CliError::usage(format!("{name} takes no value"))),
        _ => Err(CliError::usage(format!("{name} may be given once"))),
    }
}

/// The state root `--record` commands use (environment or default, never `--state-dir`), and
/// whether this command's state root is the same.
fn record_flag_reachability(state_dir: &Path) -> CliOutcome<(String, bool)> {
    let flag_root = session_state_dir_from_flags(&FlagArgs::default())?;
    let reachable = match (fs::canonicalize(&flag_root), fs::canonicalize(state_dir)) {
        (Ok(flag_root), Ok(state_dir)) => flag_root == state_dir,
        _ => flag_root == state_dir,
    };
    Ok((flag_root.display().to_string(), reachable))
}

fn record_status_lab(state_dir: &Path, instance_id: &str) -> CliOutcome<Value> {
    let mut lab = serde_json::to_value(record_status(state_dir, instance_id)?)
        .map_err(|error| CliError::usage(format!("failed to encode the Lab status: {error}")))?;
    if let Some(object) = lab.as_object_mut()
        && object.contains_key("steps")
    {
        let (flag_state_dir, reachable) = record_flag_reachability(state_dir)?;
        object.insert("record_flag_state_dir".to_string(), json!(flag_state_dir));
        object.insert("record_flag_reachable".to_string(), json!(reachable));
    }
    Ok(lab)
}

pub(crate) const RECORD_MARK_SHORTCUT_FLAGS: &[&str] = &[
    "--step",
    "--frame",
    "--sample",
    "--page",
    "--template",
    "--scales",
    "--color",
    "--reuse",
    "--remove",
    "--click",
    "--click-from",
    "--click-follow",
    "--click-guard",
    "--click-retry",
    "--replace-click",
    "--transition",
    "--transition-timeout-ms",
    "--min-ms",
    "--max-ms",
    "--replace-transition",
    "--drop-step",
    "--reopen-step",
    "--close-step",
    "--to-transition",
    "--application",
    "--optional",
    "--not-optional",
    "--settle-ms",
    // Workflow #390 LAB-2.
    "--forbid",
    "--anchor",
    "--no-anchor",
    "--drag-to",
    "--long-press",
    "--duration-ms",
    // #411 Lab BD.
    "--brake-corner",
    // #463 R2: an ending of a stopped recording, and the key of one to give up.
    "--ending",
    "--outcome-key",
    "--remove-ending",
    // #463 R4: an optional step a stopped recording inserts after a step, and one to give up.
    "--optional-after",
    "--remove-inserted",
    // #506 T2: a press step a stopped recording inserts before a step, and how often it presses.
    "--insert-before",
    "--maximum",
    "--presses",
    // #506 T3: a loop a stopped recording declares over steps of its path, and giving it up.
    "--loop-first",
    "--loop-last",
    "--rounds-at-most",
    "--round-ms",
    "--continue",
    "--remove-loop",
    // #482 R2: the readings a round of the loop reads for itself.
    "--loop-reads",
    // LINEAR-AGAIN: a block a stopped recording goes through again when a round of it did not
    // take, the frames of the screen such a round comes back to, and giving it up.
    "--again-first",
    "--again-last",
    "--again-at-most",
    "--again-settle-ms",
    "--again-frame",
    "--remove-again",
    // #463 S2-5: a box drawn on the step's primary frame by two opposite corners.
    "--box",
    // #463 S2-8': the swipes before a press folded into its scrolling search, and unfolded.
    "--fold-scan",
    "--fold-first",
    "--unfold-scan",
    // #463 KR-1: the back key a step presses in place of a click, and taking it back.
    "--key",
    "--no-key",
];

/// Workflow #434 LAB-5B2: the other flags `record mark` takes besides its shortcut flags: the
/// request as a file or as text, the state directory and the dry run; #482 S1: and
/// `--name-contains`, which only expands the request's select.
pub(crate) const RECORD_MARK_REQUEST_FLAGS: [&str; 5] = [
    "--request",
    "--request-json",
    "--state-dir",
    "--dry-run",
    "--name-contains",
];

/// `record mark`: flags or a `actingcommand.lab-record-mark.v1` request, applied by the Lab
/// recording core under the recording lock.
fn run_record_mark(
    global: &GlobalOptions,
    flags: &FlagArgs,
    lock: &RecordingLock,
) -> CliOutcome<Value> {
    if !flags.positionals.is_empty() {
        return Err(CliError::usage(format!(
            "record mark takes flags only; unexpected arguments: {}",
            flags.positionals.join(" ")
        )));
    }
    let unknown = flags
        .flags
        .keys()
        .filter(|name| {
            !RECORD_MARK_SHORTCUT_FLAGS.contains(&name.as_str())
                && !RECORD_MARK_REQUEST_FLAGS.contains(&name.as_str())
        })
        .cloned()
        .collect::<Vec<_>>();
    if !unknown.is_empty() {
        return Err(CliError::usage(format!(
            "record mark does not accept: {}",
            unknown.join(", ")
        )));
    }
    let request = record_mark_request(flags)?;
    let dry_run = global.dry_run || record_flag_switch(flags, "--dry-run")?;
    let outcome = record_mark(lock, &request, dry_run, crate::offline_ocr::lab_ocr())?;
    serde_json::to_value(outcome)
        .map_err(|error| CliError::usage(format!("failed to encode record mark output: {error}")))
}

/// The request of `record mark`: `--request <file>` or `--request-json <json>`, which no shortcut
/// flag joins, else the shortcut flags' (`record_mark_request_from_flags`). #482 S1
/// (`contracts/lab-recording.md`, "Checks on a card"): `--name-contains <text>` (MCP
/// `name_contains`) beside a request whose select gives `wanted.name` alone makes every name one
/// of whose aliases contains the text the select's `wanted.fixed` (`expand_name_contains`), and
/// is refused without a request.
fn record_mark_request(flags: &FlagArgs) -> CliOutcome<MarkRequest> {
    let request_file = record_flag_value(flags, "--request")?;
    let request_json = record_flag_value(flags, "--request-json")?;
    let given = request_file.is_some() || request_json.is_some();
    let mut request = match (request_file, request_json) {
        (Some(_), Some(_)) => {
            return Err(CliError::usage(
                "record mark takes --request <file> or --request-json <json>, not both",
            ));
        }
        (None, None) => record_mark_request_from_flags(flags)?,
        (file, text) => {
            if let Some(shortcut) = RECORD_MARK_SHORTCUT_FLAGS
                .iter()
                .find(|name| flags.flags.contains_key(**name))
            {
                return Err(CliError::usage(format!(
                    "record mark --request cannot be combined with {shortcut}"
                )));
            }
            match (file, text) {
                (Some(path), _) => read_mark_request_file(&path)?,
                (None, Some(text)) => parse_mark_request(&text)?,
                (None, None) => parse_mark_request("")?,
            }
        }
    };
    if let Some(text) = record_flag_value(flags, "--name-contains")? {
        if !given {
            return Err(CliError::usage(
                "--name-contains needs --request <file> or --request-json <json> whose select \
                 gives wanted.name alone",
            )
            .with_details(json!({"argument": "name_contains", "reason": "request_only"})));
        }
        expand_name_contains(&mut request, &text)?;
    }
    Ok(request)
}

/// The request of `record mark --request <file>`: the file's text, decoded as `--request-json`'s
/// (`parse_mark_request`). #463 L1: `do --capture --record --mark-request <file>` reads its request
/// with it too.
pub(crate) fn read_mark_request_file(path: &str) -> CliOutcome<MarkRequest> {
    let text = fs::read_to_string(path).map_err(|error| {
        CliError::usage(format!(
            "failed to read record mark request {path}: {error}"
        ))
    })?;
    parse_mark_request(&text)
}

/// Workflow #449 REC-ARCH: `record archive [--record-id <id>] [--copy-to <dir> [--all-frames]]`
/// (`contracts/lab-recording.md`, "Archiving"). The Lab writes the recording's manifest, or reads
/// the one an archived recording named again has; the session header of the instance's active
/// recording becomes `archived` before any copy; then the copy, checked against the manifest. A
/// failed copy answers its failure with `archived: true`, the recording and its manifest in its
/// details: the recording stays archived and nothing is deleted. Fix 1: a session header that
/// cannot be read or written once the manifest is there answers its failure with the recording and
/// its manifest in its details too; a recording the header does not name (one `record start
/// --force` left behind) leaves the header as it is (`ends_session` false). The copy target must be
/// an absolute path: the Lab refuses another (`validation_failed`) before anything is written.
/// #463 S1-5: the copy holds the manifest's material, or every frame with `--all-frames`, which
/// without `--copy-to` is `validation_failed` (`details{argument: "all_frames", reason:
/// "copy_to_only"}`) before the session is read; the answer's `lab.warnings` holds
/// `final_frame_missing` when the manifest names no final screen.
fn run_record_archive(
    flags: &FlagArgs,
    record_path: &Path,
    lock: &RecordingLock,
) -> CliOutcome<Value> {
    let options = RecordArchiveOptions {
        record_id: record_flag_value(flags, "--record-id")?,
        copy_to: record_flag_value(flags, "--copy-to")?,
        written_by: env!("ACTINGCOMMAND_RUNTIME_HEAD").to_owned(),
    };
    let frames = if flags.bool("--all-frames") {
        ArchiveCopyFrames::All
    } else {
        ArchiveCopyFrames::Material
    };
    if frames == ArchiveCopyFrames::All && options.copy_to.is_none() {
        return Err(CliError::usage(
            "--all-frames is accepted only with --copy-to: it names what the copy holds; nothing \
             was written",
        )
        .with_details(json!({"argument": "all_frames", "reason": "copy_to_only"})));
    }
    let mut archived = record_archive(lock, &options)?;
    // Fix 1: the manifest is there, written now or before; a person must learn that from a failure
    // of the session header as well.
    let with_manifest = |error: CliError| {
        with_archive_context(
            error,
            &[
                ("record_id", json!(&archived.record_id)),
                ("manifest", json!(&archived.manifest)),
            ],
        )
    };
    let warnings = record_archive_warnings(&archived).map_err(with_manifest)?;
    let mut record = read_json_file::<SessionRecordContext>(record_path).map_err(with_manifest)?;
    // #463 S1-7: what the recording's session header holds, when the header names it: before
    // this archive for an active recording, the hold an earlier end kept for an archived one.
    let held = record
        .as_ref()
        .filter(|record| record.record_id == archived.record_id)
        .and_then(|record| record.hold.clone());
    if archived.ends_session
        && let Some(record) = record.as_mut()
    {
        record.status = "archived".to_string();
        record.updated_at_unix_ms = current_unix_ms();
        record.hold = held.as_ref().and_then(RecordingHold::ended);
        write_json_file_atomic(record_path, &*record).map_err(with_manifest)?;
    }
    if let Some(target) = &options.copy_to {
        let copy = record_archive_copy(lock, &archived, target, frames).map_err(|error| {
            let mut context = vec![
                ("record_id", json!(&archived.record_id)),
                ("archived", json!(true)),
                ("manifest", json!(&archived.manifest)),
            ];
            // #463 S1-7: the copy failed before the release was tried: an own hold stays.
            if let Some(held) = held.as_ref().filter(|held| held.own) {
                context.push((
                    "hold",
                    json!({"reason": held.reason, "own": true, "kept": true}),
                ));
            }
            with_archive_context(error, &context)
        })?;
        archived.copy = Some(copy);
    }
    let status = archived.status.clone();
    // #463 S1-7: the archive's own work is done; the recording then releases its own hold.
    let ended = match record
        .as_mut()
        .filter(|record| record.record_id == archived.record_id)
    {
        Some(header) => record_hold::end(record_path, header, held)?,
        None => Ended::Nothing,
    };
    let record = record.filter(|record| record.record_id == archived.record_id);
    // Fix round 2: `record archive --record-id <id>` of the archived recording tries a release
    // that failed again (without `--record-id` an archive finds no active recording and is
    // refused, `record_session_not_active`).
    let release = record_hold::release_again(
        lock.instance(),
        lock.state_dir(),
        &["archive", "--record-id", archived.record_id.as_str()],
    );
    let mut answer = json!({
        "status": status,
        "record": record,
        "path": record_path.display().to_string(),
        "lab": archived
    });
    answer["lab"]["warnings"] = json!(warnings);
    match ended {
        Ended::Nothing => {}
        Ended::Hold(hold) => answer["hold"] = hold,
        Ended::Kept(kept) => {
            return Err(kept.answer(
                lock.instance(),
                "record archive archived the recording (its manifest is written, and copied when \
                 asked)",
                answer,
                &release,
            ));
        }
    }
    Ok(answer)
}

/// Workflow #449 REC-ARCH: `error` with `context` added to its details, an object (details of
/// another form are kept under `cause`). #463 S1-7: the recording's hold is added so too
/// (`record_hold::with_hold`).
pub(super) fn with_archive_context(mut error: CliError, context: &[(&str, Value)]) -> CliError {
    let mut details = match error.details.take() {
        Some(Value::Object(details)) => details,
        given => {
            let mut details = Map::new();
            if let Some(cause) = given {
                details.insert("cause".to_owned(), cause);
            }
            details
        }
    };
    for (name, value) in context {
        details.insert((*name).to_owned(), value.clone());
    }
    error.with_details(Value::Object(details))
}

/// Workflow #449 REC-ARCH: `record reopen [--record-id <id>]`. The Lab finds the archived
/// recording of the instance; its session header becomes `active` again: the header's status when
/// it names that recording, otherwise a header of that recording in place of the one there (as
/// `record start` replaces one, the holder and lease left unset). The step table and every
/// manifest stay as they are. #506 T1 (`contracts/lab-recording.md`, "record reopen"): of a
/// stopped recording the header is written so too, with the status `stopped`
/// (`RecordReopenOutcome::header_status`), never `active`.
fn run_record_reopen(
    flags: &FlagArgs,
    record_path: &Path,
    lock: &RecordingLock,
) -> CliOutcome<Value> {
    let options = RecordReopenOptions {
        record_id: record_flag_value(flags, "--record-id")?,
    };
    let reopened = record_reopen(lock, &options)?;
    let now = current_unix_ms();
    let record = match read_json_file::<SessionRecordContext>(record_path)? {
        Some(mut record) if reopened.names_it => {
            record.status = reopened.header_status().to_owned();
            record.updated_at_unix_ms = now;
            record
        }
        replaced => SessionRecordContext {
            schema_version: "session-record-v0".to_string(),
            record_id: reopened.record_id.clone(),
            task_id: reopened.task_id.clone(),
            instance: reopened.instance.clone(),
            status: reopened.header_status().to_owned(),
            holder: None,
            lease_id: None,
            started_at_unix_ms: reopened.record_started_at_unix_ms,
            updated_at_unix_ms: now,
            steps: Vec::new(),
            // #463 S1-7: a reopen takes no hold; an own pause the replaced header kept stays
            // named, so that the end of this recording releases it.
            hold: replaced
                .and_then(|replaced| replaced.hold)
                .filter(|hold| hold.own),
        },
    };
    write_json_file_atomic(record_path, &record)?;
    let status = reopened.status.clone();
    Ok(json!({
        "status": status,
        "record": record,
        "path": record_path.display().to_string(),
        "lab": reopened
    }))
}

/// #463 S2-13 (`contracts/lab-recording.md`, "The frames around a press: `record frames`"): `record
/// frames --step <k> [--before <n>] [--after <n>] [--record-id <id>]`, offline and without the
/// recording lock: the stored frames just before and just after the press of step `k` of the
/// recording `record status` reads, or of the one `--record-id` names (`record_frames`). `--step`
/// is required; it and `--before` and `--after` are whole numbers (the Lab checks the two sides'
/// range, 0 to 100, `range`). #463 stage two, train 1, fix round: read as the waits of a recorded
/// press are read (`after_capture_ms`): a flag given more than once is its last value, and a value
/// that is no whole number is `validation_failed` with `details{argument, reason: "wrong_type",
/// value}`. The answer is the Lab's.
fn run_record_frames(flags: &FlagArgs, state_dir: &Path, instance_id: &str) -> CliOutcome<Value> {
    let step = frames_number::<u32>(flags, "--step", "step")?.ok_or_else(|| {
        CliError::usage("record frames needs --step <k>, the step's serial number")
    })?;
    let request = RecordFramesRequest {
        record_id: record_flag_value(flags, "--record-id")?,
        step,
        before: frames_number(flags, "--before", "before")?,
        after: frames_number(flags, "--after", "after")?,
    };
    let outcome = record_frames(state_dir, instance_id, &request)?;
    serde_json::to_value(outcome)
        .map_err(|error| CliError::usage(format!("failed to encode record frames output: {error}")))
}

/// #463 S2-13: the whole number `flag` gives (`argument` its MCP name), `None` when it is not
/// given. #463 stage two, train 1, fix round: as the parent's flags (`after_capture_ms`), the last
/// value when the flag is given more than once, and a value that is no such number
/// `validation_failed` with `details{argument, reason: "wrong_type", value}`.
fn frames_number<T: std::str::FromStr>(
    flags: &FlagArgs,
    flag: &str,
    argument: &str,
) -> CliOutcome<Option<T>> {
    flags
        .optional(flag)
        .map(|value| {
            value.parse::<T>().map_err(|_| {
                CliError::usage(format!(
                    "{flag} (MCP {argument}) takes a whole number, got {value}"
                ))
                .with_details(json!({
                    "argument": argument,
                    "reason": NOT_A_WHOLE_NUMBER,
                    "value": value
                }))
            })
        })
        .transpose()
}

/// #463 S2-2 (`contracts/lab-recording.md`, "Reviewing a recording step by step: `record
/// review`"): `record review [--record-id <id>] [--step <k>] [--no-preview] [--game <g>] [--server
/// <s>] [--locale <l>]`, offline and without the recording lock: each effective step of the
/// recording `record ready` reads, or the one `--step` names, as the screen before, the press and
/// the screen after, with its items of `record ready` and, without `--no-preview`, a preview of each
/// screen written under the recording's `lab/preview/` (`record_review`). `--step` is read as
/// `record frames` reads it (`frames_number`). Fix round 1: the items are those `record ready`
/// answers given the same flags: `--game`, `--server` and `--locale`, read and refused by the
/// function `record ready` reads them with (`identity_options`), else the recording's, the Lab's
/// and the installation's. Under `--dry-run` the previews are files written, so the form without
/// `--no-preview` is refused `dry_run_unsupported` before anything of the recording is read; with
/// it nothing is written (`no_effect`). The answer is the Lab's. #463 S1-R: `--ruler <edges|grid>`
/// draws that ruler on every preview (`ruler_flag`); beside `--no-preview` the Lab refuses it.
fn run_record_review(
    global: &GlobalOptions,
    config: &UserConfig,
    flags: &FlagArgs,
    state_dir: &Path,
    instance_id: &str,
) -> CliOutcome<Value> {
    let no_preview = flags.bool("--no-preview");
    if !no_preview {
        crate::dry_run_gate::refuse(
            global,
            "record review",
            Some("record review --no-preview"),
            json!({"action": "review"}),
        )?;
    }
    let request = RecordReviewRequest {
        record_id: record_flag_value(flags, "--record-id")?,
        step: frames_number(flags, "--step", "step")?,
        no_preview,
        ruler: ruler_flag(flags)?,
    };
    // #463 RM-1: with the bound of `record_template_near_threshold`, as `record ready`.
    let options = RecordStopOptions {
        template_margin_bound: template_margin_bound(flags)?,
        ..identity_options(global, config, flags, instance_id)?
    };
    let outcome = record_review(
        state_dir,
        instance_id,
        &request,
        &options,
        crate::offline_ocr::lab_ocr(),
    )?;
    serde_json::to_value(outcome)
        .map_err(|error| CliError::usage(format!("failed to encode record review output: {error}")))
}

/// #463 S1-R (`contracts/lab-recording.md`, "A ruler on the pictures a recording hands back"): the
/// ruler `--ruler` (MCP `ruler`) asks for on `record review`'s previews, `None` without the flag.
/// The command line hands the flag on as written, so its word is checked here against the closed
/// list the operation table gives it (`PreviewRuler::WORDS`), and another word is answered as
/// `record mark` answers another word of its closed list `--transition` on this line:
/// `validation_failed`, its text naming the words and the word given; a flag given twice or without
/// a value is refused as every value of these commands is.
fn ruler_flag(flags: &FlagArgs) -> CliOutcome<Option<PreviewRuler>> {
    record_flag_value(flags, "--ruler")?
        .map(|word| {
            PreviewRuler::from_word(&word).ok_or_else(|| {
                CliError::usage(format!(
                    "--ruler must be {}, got {word}",
                    PreviewRuler::WORDS.join(" or ")
                ))
            })
        })
        .transpose()
}

fn record_mark_request_from_flags(flags: &FlagArgs) -> CliOutcome<MarkRequest> {
    let number = |name: &str| -> CliOutcome<Option<u32>> {
        record_flag_value(flags, name)?
            .map(|value| {
                value.parse::<u32>().map_err(|error| {
                    CliError::usage(format!("{name} '{value}' is not a step number: {error}"))
                })
            })
            .transpose()
    };
    let millis = |name: &str| -> CliOutcome<Option<u64>> {
        record_flag_value(flags, name)?
            .map(|value| {
                value.parse::<u64>().map_err(|error| {
                    CliError::usage(format!("{name} '{value}' is not milliseconds: {error}"))
                })
            })
            .transpose()
    };
    // Workflow #396 REC-4 (REC-5): `--scales f,...` declares the factors of every `--template` of
    // the command.
    let scales = record_flag_value(flags, "--scales")?
        .map(|value| parse_record_mark_scales(&value))
        .transpose()?;
    if scales.is_some() && flags.values("--template").is_empty() {
        return Err(CliError::usage("--scales needs --template"));
    }
    let mut add = Vec::new();
    for (name, family) in [
        ("--template", MarkFamily::Template),
        ("--color", MarkFamily::Color),
    ] {
        for value in flags.values(name) {
            let (id, rect) = value.rsplit_once('=').ok_or_else(|| {
                CliError::usage(format!("{name} must be <id>=x,y,w,h, got {value}"))
            })?;
            // Workflow #390 LAB-2: `--template <id>=x,y,w,h@x,y,w,h` gives the template its
            // search area after the crop, as the request form's `search` does.
            let (rect, search) = match rect.split_once('@') {
                Some((crop, search)) if family == MarkFamily::Template => (
                    crop,
                    Some(parse_record_mark_rect(search, "--template search")?),
                ),
                Some(_) => {
                    return Err(CliError::usage(format!(
                        "{name} must be <id>=x,y,w,h; only --template takes @x,y,w,h, got {value}"
                    )));
                }
                None => (rect, None),
            };
            let mut spec =
                MarkSpec::region_only(id.to_string(), family, parse_record_mark_rect(rect, name)?);
            if family == MarkFamily::Template {
                spec.scales = scales.clone();
                spec.search = search;
            }
            add.push(spec);
        }
    }
    let click_rect = record_flag_value(flags, "--click")?
        .map(|value| parse_record_mark_rect(&value, "--click"))
        .transpose()?;
    let click_from = record_flag_value(flags, "--click-from")?;
    // Workflow #396 REC-4: the package's click follows a template mark, alone (`target`) or
    // with `--click` (`offset`).
    let click_follow = record_flag_value(flags, "--click-follow")?;
    // Workflow #390 LAB-2: a drag from `--click` to `--drag-to`, or a long press in the click box
    // `--long-press x,y,w,h` (Workflow #390 lpbox), over `--duration-ms`.
    let drag_to = record_flag_value(flags, "--drag-to")?
        .map(|value| parse_record_mark_rect(&value, "--drag-to"))
        .transpose()?;
    let long_press = record_flag_value(flags, "--long-press")?
        .map(|value| parse_record_mark_rect(&value, "--long-press"))
        .transpose()?;
    let duration_ms = record_flag_value(flags, "--duration-ms")?
        .map(|value| {
            value.parse::<u64>().map_err(|error| {
                CliError::usage(format!(
                    "--duration-ms '{value}' is not milliseconds: {error}"
                ))
            })
        })
        .transpose()?;
    // #411 Lab BD: a brake drag from `--click` to the corner box `--brake-corner x,y,w,h`.
    let brake_corner = record_flag_value(flags, "--brake-corner")?
        .map(|value| parse_record_mark_rect(&value, "--brake-corner"))
        .transpose()?;
    let click = (click_rect.is_some()
        || click_from.is_some()
        || click_follow.is_some()
        || drag_to.is_some()
        || long_press.is_some()
        || duration_ms.is_some()
        || brake_corner.is_some())
    .then_some(ClickSpec {
        region: click_rect,
        from: click_from,
        follow: click_follow,
        drag_to,
        long_press,
        duration_ms,
        brake_corner,
        // Workflow #406 T4: a path drag is declared in the request form (`"click": {"region",
        // "path_drag"}`), which `--request-json` takes.
        path_drag: None,
    });
    let retry = number("--click-retry")?.map(|max_attempts| ClickRetry {
        max_attempts,
        interval_ms: 1000,
    });
    let optional = match (
        record_flag_switch(flags, "--optional")?,
        record_flag_switch(flags, "--not-optional")?,
    ) {
        (true, true) => {
            return Err(CliError::usage("give one of --optional and --not-optional"));
        }
        (true, false) => Some(true),
        (false, true) => Some(false),
        (false, false) => None,
    };
    // #463 KR-1: `--key <word>` declares the step's key (the Lab refuses a word that is no key of
    // its vocabulary, before anything is written), `--no-key` takes it back.
    let key = match (
        record_flag_value(flags, "--key")?,
        record_flag_switch(flags, "--no-key")?,
    ) {
        (Some(_), true) => return Err(CliError::usage("give one of --key and --no-key")),
        (Some(key), false) => Some(KeyRequest::Declare(KeySpec { key })),
        (None, true) => Some(KeyRequest::TakeBack(false)),
        (None, false) => None,
    };
    let mut request = MarkRequest {
        schema_version: LAB_RECORD_MARK_SCHEMA.to_string(),
        step: number("--step")?,
        frame: record_flag_value(flags, "--frame")?,
        samples: flags.values("--sample"),
        page: record_flag_value(flags, "--page")?,
        add,
        reuse: flags.values("--reuse"),
        remove: flags.values("--remove"),
        click,
        click_guard: record_flag_value(flags, "--click-guard")?,
        retry,
        replace_click: record_flag_switch(flags, "--replace-click")?,
        transition: None,
        replace_transition: record_flag_switch(flags, "--replace-transition")?,
        step_action: None,
        application: record_flag_value(flags, "--application")?
            .map(|action| ApplicationSpec { action }),
        optional,
        optional_settle_ms: millis("--settle-ms")?,
        // Workflow #390 LAB-2: the page's forbidden marks and its anchor.
        forbid: flags.values("--forbid"),
        anchor: record_flag_value(flags, "--anchor")?,
        clear_anchor: record_flag_switch(flags, "--no-anchor")?,
        // #463 R1: a select is declared, and (fix 1) taken off, by the request form only.
        select: None,
        clear_select: false,
        ending: None,
        remove_ending: record_flag_value(flags, "--remove-ending")?,
        optional_after: None,
        remove_inserted: number("--remove-inserted")?,
        insert_before: None,
        // #506 T3: a loop is declared below from its four flags; `--remove-loop` gives it up.
        step_loop: None,
        remove_loop: record_flag_switch(flags, "--remove-loop")?,
        // LINEAR-AGAIN: an again is declared below from its four flags; `--remove-again` gives it
        // up.
        again: None,
        remove_again: record_flag_switch(flags, "--remove-again")?,
        // #463 S2-5: `--box <use>=x1,y1:x2,y2`, the request form's `boxes`; beside `--ending`,
        // `--optional-after` or `--transition` they stay in the request, which the Lab refuses:
        // nothing is dropped.
        boxes: flags
            .values("--box")
            .iter()
            .map(|value| parse_record_mark_box(value.as_str()))
            .collect::<CliOutcome<Vec<_>>>()?,
        // #463 S2-6: a choice is marked, and its mark taken off, by the request form only, as a
        // select is declared.
        choice: None,
        key,
    };
    // #463 R2: `--ending` makes `--frame`, `--sample`, `--page`, the marks (`--template`,
    // `--color`) and `--reuse` the ending's, with `--outcome-key`, as the request form's `ending`
    // holds them. Every other flag stays the request's own, which the Lab refuses beside an ending
    // (`record_ending_invalid`, `with_other_change`): nothing is dropped.
    let outcome_key = record_flag_value(flags, "--outcome-key")?;
    if record_flag_switch(flags, "--ending")? {
        let (Some(frame), Some(outcome_key)) = (request.frame.take(), outcome_key) else {
            return Err(CliError::usage(
                "--ending needs --frame <png> and --outcome-key <key>",
            ));
        };
        request.ending = Some(EndingSpec {
            frame,
            samples: std::mem::take(&mut request.samples),
            page: request.page.take(),
            outcome_key,
            add: std::mem::take(&mut request.add),
            reuse: std::mem::take(&mut request.reuse),
        });
    } else if outcome_key.is_some() {
        return Err(CliError::usage("--outcome-key needs --ending"));
    }
    // #463 R4: `--optional-after <k>` makes `--frame`, `--sample`, `--page`, the marks, `--reuse`,
    // the click (`--click`, `--click-from`, `--click-follow` and the gestures) and `--settle-ms`
    // the inserted step's, as the request form's `optional_after` holds them. Every other flag
    // stays the request's own, which the Lab refuses beside it (`record_optional_after_invalid`,
    // `with_other_change`): nothing is dropped.
    if let Some(step) = number("--optional-after")? {
        if request.ending.is_some() {
            return Err(CliError::usage("give one of --ending and --optional-after"));
        }
        let Some(frame) = request.frame.take() else {
            return Err(CliError::usage("--optional-after needs --frame <png>"));
        };
        // #463 KR-1: `--key` is the inserted step's, in place of its click; `--no-key` stays the
        // request's own, which the Lab refuses beside it.
        let key = match request.key.take() {
            Some(KeyRequest::Declare(spec)) => Some(spec),
            other => {
                request.key = other;
                None
            }
        };
        request.optional_after = Some(OptionalAfterSpec {
            step,
            frame,
            samples: std::mem::take(&mut request.samples),
            page: request.page.take(),
            add: std::mem::take(&mut request.add),
            reuse: std::mem::take(&mut request.reuse),
            click: request.click.take(),
            settle_ms: request.optional_settle_ms.take(),
            key,
        });
    }
    // #506 T2: `--insert-before <k>` makes `--frame`, the marks, `--reuse` and the click (`--click`,
    // `--click-from`, `--click-follow`) the press step's, as the request form's `insert_before`
    // holds them, with `--maximum` or `--presses <n>`, how often it presses. Every other flag stays
    // the request's own, which the Lab refuses beside it (`record_insert_before_invalid`,
    // `with_other_change`): nothing is dropped.
    let presses = match (
        record_flag_switch(flags, "--maximum")?,
        record_flag_value(flags, "--presses")?,
    ) {
        (true, Some(_)) => {
            return Err(CliError::usage("give one of --maximum and --presses"));
        }
        (true, None) => Some(StepPresses::Maximum),
        (false, Some(value)) => {
            let count = value
                .parse::<u32>()
                .ok()
                .filter(|count| (1..=LAB_RECORDING_MAX_PRESSES).contains(count))
                .ok_or_else(|| {
                    CliError::usage(format!(
                        "--presses '{value}' is not a whole number from 1 to \
                         {LAB_RECORDING_MAX_PRESSES}"
                    ))
                })?;
            Some(StepPresses::Count(count))
        }
        (false, None) => None,
    };
    if let Some(step) = number("--insert-before")? {
        if request.ending.is_some() || request.optional_after.is_some() {
            return Err(CliError::usage(
                "give one of --ending, --optional-after and --insert-before",
            ));
        }
        let Some(frame) = request.frame.take() else {
            return Err(CliError::usage("--insert-before needs --frame <png>"));
        };
        if presses.is_none() {
            return Err(CliError::usage(
                "--insert-before needs --maximum or --presses <n>",
            ));
        }
        request.insert_before = Some(InsertBeforeSpec {
            step,
            frame: Some(frame),
            frame_id: None,
            add: std::mem::take(&mut request.add),
            reuse: std::mem::take(&mut request.reuse),
            click: request.click.take(),
            presses,
        });
    } else if presses.is_some() {
        return Err(CliError::usage(
            "--maximum and --presses need --insert-before",
        ));
    }
    // #506 T3: `--loop-first <a> --loop-last <b> --rounds-at-most <n> --round-ms <ms>`, with
    // `--continue <mark>` (#482 R2: and `--loop-reads <id,…>`), is the request form's `loop`: the
    // four go together, and `--continue` (`--loop-reads`) only with them. Every other flag stays the request's own, which the Lab refuses beside it
    // (`record_loop_invalid`, `with_other_change`): nothing is dropped. The Lab checks the ranges.
    let whole = |name: &str| -> CliOutcome<Option<u32>> {
        record_flag_value(flags, name)?
            .map(|value| {
                value.parse::<u32>().map_err(|error| {
                    CliError::usage(format!("{name} '{value}' is not a whole number: {error}"))
                })
            })
            .transpose()
    };
    let continue_mark = record_flag_value(flags, "--continue")?;
    // #482 R2: `--loop-reads <id,…>`, the loop's `reads`: the ids of readings in their order, none
    // empty; the Lab judges them.
    let reads = record_flag_value(flags, "--loop-reads")?
        .map(|value| {
            value
                .split(',')
                .map(|id| {
                    if id.is_empty() {
                        Err(CliError::usage(format!(
                            "--loop-reads '{value}' holds an empty reading id"
                        )))
                    } else {
                        Ok(id.to_string())
                    }
                })
                .collect::<CliOutcome<Vec<_>>>()
        })
        .transpose()?;
    match (
        number("--loop-first")?,
        number("--loop-last")?,
        whole("--rounds-at-most")?,
        millis("--round-ms")?,
    ) {
        (Some(first), Some(last), Some(rounds_at_most), Some(round_ms)) => {
            request.step_loop = Some(RecordingLoop {
                first,
                last,
                rounds_at_most,
                round_ms,
                continue_mark,
                reads,
                // LAB-SELECT-B: the request form's alone; no flag gives it.
                empty_ends_run: None,
            });
        }
        (None, None, None, None) => {
            if continue_mark.is_some() {
                return Err(CliError::usage(
                    "--continue needs --loop-first, --loop-last, --rounds-at-most and --round-ms",
                ));
            }
            if reads.is_some() {
                return Err(CliError::usage(
                    "--loop-reads needs --loop-first, --loop-last, --rounds-at-most and \
                     --round-ms",
                ));
            }
        }
        _ => {
            return Err(CliError::usage(
                "--loop-first, --loop-last, --rounds-at-most and --round-ms go together",
            ));
        }
    }
    // LINEAR-AGAIN: `--again-first <a> --again-last <b> --again-at-most <n> --again-settle-ms <ms>`,
    // with `--again-frame <png>`…, is the request form's `again`: the four go together, and
    // `--again-frame` only with them. Every other flag stays the request's own, which the Lab
    // refuses beside it (`validation_failed`, `again_problem` `with_other_change`): nothing is
    // dropped. The Lab checks the ranges.
    let again_frames = flags.values("--again-frame");
    match (
        number("--again-first")?,
        number("--again-last")?,
        whole("--again-at-most")?,
        millis("--again-settle-ms")?,
    ) {
        (Some(first), Some(last), Some(at_most), Some(settle_ms)) => {
            request.again = Some(AgainSpec {
                first,
                last,
                at_most,
                settle_ms,
                frames: again_frames,
            });
        }
        (None, None, None, None) => {
            if !again_frames.is_empty() {
                return Err(CliError::usage(
                    "--again-frame needs --again-first, --again-last, --again-at-most and \
                     --again-settle-ms",
                ));
            }
        }
        _ => {
            return Err(CliError::usage(
                "--again-first, --again-last, --again-at-most and --again-settle-ms go together",
            ));
        }
    }
    let timeout_ms = millis("--transition-timeout-ms")?;
    let min_ms = millis("--min-ms")?;
    let max_ms = millis("--max-ms")?;
    match record_flag_value(flags, "--transition")?.as_deref() {
        None => {
            if timeout_ms.is_some() || min_ms.is_some() || max_ms.is_some() {
                return Err(CliError::usage(
                    "--transition-timeout-ms, --min-ms and --max-ms need --transition",
                ));
            }
        }
        Some("none") => {
            if timeout_ms.is_some() || min_ms.is_some() || max_ms.is_some() {
                return Err(CliError::usage(
                    "--transition none takes no timeout or window",
                ));
            }
            request.transition = Some(TransitionSpec::Clear);
        }
        Some("page") => {
            if min_ms.is_some() || max_ms.is_some() {
                return Err(CliError::usage(
                    "--min-ms and --max-ms need --transition window",
                ));
            }
            request.transition = Some(TransitionSpec::Page {
                frame: request.frame.take(),
                samples: std::mem::take(&mut request.samples),
                add: std::mem::take(&mut request.add),
                reuse: std::mem::take(&mut request.reuse),
                timeout_ms,
                // #463 S2-7: frames this recording stored are named in the request form only.
                frame_id: None,
                sample_frame_ids: Vec::new(),
            });
        }
        Some("window") => {
            if timeout_ms.is_some() {
                return Err(CliError::usage(
                    "--transition-timeout-ms needs --transition page",
                ));
            }
            let (Some(min_ms), Some(max_ms)) = (min_ms, max_ms) else {
                return Err(CliError::usage(
                    "--transition window needs --min-ms <a> and --max-ms <b>",
                ));
            };
            request.transition = Some(TransitionSpec::Window { min_ms, max_ms });
        }
        Some(other) => {
            return Err(CliError::usage(format!(
                "--transition must be none, page or window, got {other}"
            )));
        }
    }
    let mut actions = Vec::new();
    for (name, kind) in [
        ("--drop-step", StepActionKind::DropStep),
        ("--reopen-step", StepActionKind::ReopenStep),
        ("--to-transition", StepActionKind::ToTransition),
    ] {
        if let Some(step) = number(name)? {
            actions.push(StepAction {
                kind,
                step: Some(step),
                first: None,
                pages: None,
            });
        }
    }
    if record_flag_switch(flags, "--close-step")? {
        actions.push(StepAction {
            kind: StepActionKind::CloseStep,
            step: None,
            first: None,
            pages: None,
        });
    }
    actions.extend(fold_actions(&number)?);
    if actions.len() > 1 {
        return Err(CliError::usage(
            "give one of --drop-step, --reopen-step, --close-step, --to-transition, --fold-scan \
             and --unfold-scan",
        ));
    }
    request.step_action = actions.pop();
    Ok(request)
}

/// #463 S2-8' (`contracts/lab-recording.md`, "Folding swipes into a scrolling search"): `--fold-scan
/// <b> --fold-first <a>`, the request form's step action `{"kind": "fold_scan", "step": b,
/// "first": a}`, and `--unfold-scan <b>`, `{"kind": "unfold_scan", "step": b}`, read by `number`;
/// `--fold-first` needs `--fold-scan` and the other way round (`validation_failed`).
fn fold_actions(number: &dyn Fn(&str) -> CliOutcome<Option<u32>>) -> CliOutcome<Vec<StepAction>> {
    let mut actions = Vec::new();
    match (number("--fold-scan")?, number("--fold-first")?) {
        (Some(step), Some(first)) => actions.push(StepAction {
            kind: StepActionKind::FoldScan,
            step: Some(step),
            first: Some(first),
            pages: None,
        }),
        (Some(_), None) => {
            return Err(CliError::usage(
                "--fold-scan <b> needs --fold-first <a>, the first swipe it folds",
            ));
        }
        (None, Some(_)) => return Err(CliError::usage("--fold-first needs --fold-scan <b>")),
        (None, None) => {}
    }
    if let Some(step) = number("--unfold-scan")? {
        actions.push(StepAction {
            kind: StepActionKind::UnfoldScan,
            step: Some(step),
            first: None,
            pages: None,
        });
    }
    Ok(actions)
}

/// Workflow #396 REC-4: `--scales f,...`, the factors in milli of a template mark (REC-5); the
/// Lab's self-test applies the Runtime's rules for them.
fn parse_record_mark_scales(value: &str) -> CliOutcome<TemplateScalesSpec> {
    let factors_milli = value
        .split(',')
        .map(str::trim)
        .map(|text| {
            text.parse::<u32>().map_err(|error| {
                CliError::usage(format!("--scales factor '{text}' is not milli: {error}"))
            })
        })
        .collect::<CliOutcome<Vec<_>>>()?;
    Ok(TemplateScalesSpec { factors_milli })
}

/// #463 S2-5: `--box <use>=x1,y1:x2,y2`: what the box is for (`recognize` or `press`) and two
/// opposite corners with the colon between them, as the request form's `boxes` holds them. The
/// four numbers `x,y,w,h` of every other rectangle flag are refused, so that a rectangle is never
/// read as two corners.
fn parse_record_mark_box(value: &str) -> CliOutcome<BoxSpec> {
    let (word, corners) = value.split_once('=').ok_or_else(|| {
        CliError::usage(format!(
            "--box must be <recognize|press>=x1,y1:x2,y2, got {value}"
        ))
    })?;
    let usage = match word.trim() {
        "recognize" => BoxUse::Recognize,
        "press" => BoxUse::Press,
        other => {
            return Err(CliError::usage(format!(
                "--box is recognize=x1,y1:x2,y2 or press=x1,y1:x2,y2, got {other}"
            )));
        }
    };
    let Some((first, second)) = corners.split_once(':') else {
        return Err(CliError::usage(format!(
            "--box takes two opposite corners x1,y1:x2,y2 with a colon between them, not a \
             rectangle x,y,w,h; got {corners}"
        )));
    };
    Ok(BoxSpec {
        usage,
        corners: [
            parse_record_mark_corner(first, value)?,
            parse_record_mark_corner(second, value)?,
        ],
    })
}

/// #463 S2-5: one corner `x,y` of `--box`'s `value`, with integer fields.
fn parse_record_mark_corner(text: &str, value: &str) -> CliOutcome<RecordPoint> {
    let parts = text.split(',').map(str::trim).collect::<Vec<_>>();
    let [x, y] = parts.as_slice() else {
        return Err(CliError::usage(format!(
            "--box corner must be x,y, got {text} in {value}"
        )));
    };
    let field = |number: &str, name: &str| {
        number.parse::<i32>().map_err(|error| {
            CliError::usage(format!(
                "--box corner {name} '{number}' in {value}: {error}"
            ))
        })
    };
    Ok(RecordPoint {
        x: field(x, "x")?,
        y: field(y, "y")?,
    })
}

/// `x,y,w,h` with integer fields.
pub(crate) fn parse_record_mark_rect(value: &str, label: &str) -> CliOutcome<RecordRect> {
    let parts = value.split(',').map(str::trim).collect::<Vec<_>>();
    let [x, y, width, height] = parts.as_slice() else {
        return Err(CliError::usage(format!(
            "{label} must be x,y,w,h, got {value}"
        )));
    };
    let field = |text: &str, name: &str| {
        text.parse::<i32>()
            .map_err(|error| CliError::usage(format!("{label} {name} '{text}': {error}")))
    };
    Ok(RecordRect {
        x: field(x, "x")?,
        y: field(y, "y")?,
        width: field(width, "width")?,
        height: field(height, "height")?,
    })
}

/// `--record` on `capture`, `observe --capture` and `do --capture`: the recording of the
/// record instance in the `--record` state root, under its lock. The record instance and the
/// command instance must agree before anything is captured or pressed.
pub(crate) fn record_flag_begin(
    global: &GlobalOptions,
    flags: &FlagArgs,
    command_instance: &str,
    command: &str,
) -> CliOutcome<RecordingLock> {
    let config = read_user_config()?;
    let record_instance = resolve_instance_id_for_flags(global, &config, flags)?;
    record_instance_check(&record_instance, command_instance)?;
    let state_dir = session_state_dir_from_flags(flags)?;
    if !state_dir.is_dir() {
        return Err(CliError::safety_blocked(
            "record_session_not_active",
            format!(
                "no recording session exists under {}; run record start first",
                state_dir.display()
            ),
            &["session_record"],
        )
        .with_details(json!({"state_root": state_dir.display().to_string()})));
    }
    // Workflow #434 LAB-2: every step and mark the command adds carries the process's initiator
    // (fix 1: `Lab-MCP` through MCP's actinglab child, `--via mcp`).
    let initiator = crate::cli_module::recording_initiator(global.via)?;
    RecordingLock::acquire(&state_dir, &record_instance, command, initiator)
}

#[cfg(test)]
mod lab2_tests {
    use super::*;

    fn flags(args: &[&str]) -> FlagArgs {
        FlagArgs::parse(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>()).expect("flags")
    }

    // Workflow #390 LAB-2 (compromise L-02 "--template declares search"): `--template
    // <id>=x,y,w,h@x,y,w,h` gives the template its search area after the crop, and only a
    // template takes one; `--forbid`, `--anchor`, `--no-anchor`, `--click` with `--drag-to` and
    // `--duration-ms`, and `--long-press` reach the request.
    #[test]
    fn lab2_record_mark_flags_carry_the_search_area_the_page_rule_and_the_gesture() {
        let request = record_mark_request_from_flags(&flags(&[
            "--template",
            "ui/a=20,20,12,12@0,10,96,30",
            "--color",
            "state/b=1,1,2,2",
            "--forbid",
            "ui/c",
            "--forbid",
            "ui/d",
            "--anchor",
            "ui/a",
            "--click",
            "60,10,8,8",
            "--drag-to",
            "60,40,8,8",
            "--duration-ms",
            "300",
        ]))
        .expect("request");
        let rect = |x, y, width, height| RecordRect {
            x,
            y,
            width,
            height,
        };
        assert_eq!(request.add[0].region, Some(rect(20, 20, 12, 12)));
        assert_eq!(request.add[0].search, Some(rect(0, 10, 96, 30)));
        assert_eq!(request.add[1].search, None);
        assert_eq!(request.forbid, ["ui/c", "ui/d"]);
        assert_eq!(request.anchor.as_deref(), Some("ui/a"));
        assert!(!request.clear_anchor);
        assert_eq!(
            request.click,
            Some(ClickSpec {
                region: Some(rect(60, 10, 8, 8)),
                drag_to: Some(rect(60, 40, 8, 8)),
                duration_ms: Some(300),
                ..ClickSpec::default()
            })
        );

        let pressed = record_mark_request_from_flags(&flags(&[
            "--long-press",
            "64,14,1,1",
            "--duration-ms",
            "800",
            "--no-anchor",
        ]))
        .expect("request");
        assert_eq!(
            pressed.click,
            Some(ClickSpec {
                long_press: Some(rect(64, 14, 1, 1)),
                duration_ms: Some(800),
                ..ClickSpec::default()
            })
        );
        assert!(pressed.clear_anchor);

        let error = record_mark_request_from_flags(&flags(&["--color", "state/b=1,1,2,2@0,0,4,4"]))
            .expect_err("only a template takes a search area");
        assert_eq!(error.code, "validation_failed", "{}", error.message);
    }

    // Workflow #390 lpbox (exec key 76; Alice 10-09: pack taps use click boxes): `--long-press`
    // takes the click box `x,y,w,h` the long press is recorded with; a bare point is refused.
    #[test]
    fn lpbox_record_mark_long_press_flag_takes_a_click_box() {
        let pressed = record_mark_request_from_flags(&flags(&[
            "--long-press",
            "60,10,8,8",
            "--duration-ms",
            "800",
        ]))
        .expect("request");
        assert_eq!(
            pressed.click,
            Some(ClickSpec {
                long_press: Some(RecordRect {
                    x: 60,
                    y: 10,
                    width: 8,
                    height: 8,
                }),
                duration_ms: Some(800),
                ..ClickSpec::default()
            })
        );

        let error = record_mark_request_from_flags(&flags(&[
            "--long-press",
            "64,14",
            "--duration-ms",
            "800",
        ]))
        .expect_err("a long press takes a box");
        assert_eq!(error.code, "validation_failed", "{}", error.message);
    }

    // #411 Lab BD (exec key 109; plan-lab-l5 §2 BD R1): `record mark --click x,y,w,h
    // --brake-corner x,y,w,h` declares the same click as the request form `"click": {"region",
    // "brake_corner"}`, so both record the same brake drag (the Lab crate's
    // `bd_a_brake_drag_is_declared_recorded_and_shown` records and shows the request form).
    #[test]
    fn bd_the_brake_corner_shortcut_declares_the_request_forms_click() {
        let shortcut = record_mark_request_from_flags(&flags(&[
            "--click",
            "140,130,16,16",
            "--brake-corner",
            "40,120,16,16",
        ]))
        .expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "click": {
                "region": {"x": 140, "y": 130, "width": 16, "height": 16},
                "brake_corner": {"x": 40, "y": 120, "width": 16, "height": 16}
            }
        }))
        .expect("the request form");
        assert_eq!(shortcut.click, request.click);
        assert!(
            request
                .click
                .is_some_and(|click| click.brake_corner.is_some())
        );
    }

    // #463 R2 (contracts/lab-recording.md, "Endings"): `record mark --ending` makes the frame, the
    // samples, the page, the marks and the reused marks the ending's, with `--outcome-key`, as the
    // request form's `ending` holds them, and `--remove-ending <k>` is the request form's
    // `remove_ending`, so the command line and the MCP tool (which hands the request form to this
    // command unchanged) give the Lab the same request. `--outcome-key` without `--ending` is
    // refused, and a step's flag beside `--ending` stays in the request, which the Lab refuses
    // (`with_other_change`): nothing is dropped.
    #[test]
    fn r2_the_ending_flags_declare_the_request_forms_ending() {
        let shortcut = record_mark_request_from_flags(&flags(&[
            "--ending",
            "--frame",
            "short.png",
            "--sample",
            "short_2.png",
            "--page",
            "short",
            "--outcome-key",
            "neutral_task_short",
            "--color",
            "ending/short=60,50,4,4",
            "--reuse",
            "state/list",
        ]))
        .expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "ending": {
                "frame": "short.png",
                "samples": ["short_2.png"],
                "page": "short",
                "outcome_key": "neutral_task_short",
                "add": [{"id": "ending/short", "family": "color",
                         "region": {"x": 60, "y": 50, "width": 4, "height": 4}}],
                "reuse": ["state/list"]
            }
        }))
        .expect("the request form");
        assert_eq!(shortcut, request);

        let removing =
            record_mark_request_from_flags(&flags(&["--remove-ending", "neutral_task_short"]))
                .expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "remove_ending": "neutral_task_short"
        }))
        .expect("the request form");
        assert_eq!(removing, request);

        let error =
            record_mark_request_from_flags(&flags(&["--outcome-key", "neutral_task_short"]))
                .expect_err("--outcome-key needs --ending");
        assert_eq!(error.code, "validation_failed", "{}", error.message);
        let beside = record_mark_request_from_flags(&flags(&[
            "--ending",
            "--frame",
            "short.png",
            "--outcome-key",
            "neutral_task_short",
            "--click",
            "8,8,32,32",
        ]))
        .expect("request");
        assert!(beside.ending.is_some());
        assert!(beside.click.is_some(), "the click stays in the request");
    }

    // #463 R4 fix round 2 (contracts/lab-recording.md, "Inserting an optional step after stop"):
    // `record mark --optional-after <k>` makes the frame, the samples, the page, the marks, the
    // reused marks, the click and the settle the inserted step's, as the request form's
    // `optional_after` holds them, and `--remove-inserted <n>` is the request form's
    // `remove_inserted`, so the command line and the MCP tool (which hands the request form to this
    // command unchanged) give the Lab the same request. `--optional-after` without `--frame` is
    // refused, and a step's flag beside it stays in the request, which the Lab refuses
    // (`with_other_change`): nothing is dropped.
    #[test]
    fn r4_the_optional_after_flags_declare_the_request_forms_optional_after() {
        let shortcut = record_mark_request_from_flags(&flags(&[
            "--optional-after",
            "3",
            "--frame",
            "notice.png",
            "--sample",
            "notice_2.png",
            "--page",
            "notice",
            "--color",
            "popup/notice=20,50,4,4",
            "--reuse",
            "state/list",
            "--click",
            "16,20,24,16",
            "--settle-ms",
            "1000",
        ]))
        .expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "optional_after": {
                "step": 3,
                "frame": "notice.png",
                "samples": ["notice_2.png"],
                "page": "notice",
                "add": [{"id": "popup/notice", "family": "color",
                         "region": {"x": 20, "y": 50, "width": 4, "height": 4}}],
                "reuse": ["state/list"],
                "click": {"region": {"x": 16, "y": 20, "width": 24, "height": 16}},
                "settle_ms": 1000
            }
        }))
        .expect("the request form");
        assert_eq!(shortcut, request);

        let removing =
            record_mark_request_from_flags(&flags(&["--remove-inserted", "3"])).expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "remove_inserted": 3
        }))
        .expect("the request form");
        assert_eq!(removing, request);

        let error = record_mark_request_from_flags(&flags(&["--optional-after", "3"]))
            .expect_err("--optional-after needs --frame");
        assert_eq!(error.code, "validation_failed", "{}", error.message);
        let beside = record_mark_request_from_flags(&flags(&[
            "--optional-after",
            "3",
            "--frame",
            "notice.png",
            "--step",
            "2",
        ]))
        .expect("request");
        assert!(beside.optional_after.is_some());
        assert_eq!(beside.step, Some(2), "the step stays in the request");
    }

    // #506 T2 (contracts/lab-recording.md, "Inserting a press before a step after stop"): `record
    // mark --insert-before <k>` makes the frame, the marks, the reused marks and the click the press
    // step's, with `--maximum` the request form's `"presses": {"maximum": true}` and `--presses 3`
    // its `"presses": 3`, so the command line and the MCP tool give the Lab the same request; both
    // at once, either without `--insert-before`, `--insert-before` without one of them and a count
    // off 1..1000 are refused.
    #[test]
    fn t2_the_insert_before_flags_declare_the_request_forms_insert_before() {
        for (flag, presses) in [
            (&["--maximum"][..], json!({"maximum": true})),
            (&["--presses", "3"][..], json!(3)),
        ] {
            let mut line = vec![
                "--insert-before",
                "2",
                "--frame",
                "dialog.png",
                "--color",
                "dialog/max=70,10,4,4",
                "--reuse",
                "dialog/title",
                "--click",
                "66,6,12,12",
            ];
            line.extend_from_slice(flag);
            let shortcut = record_mark_request_from_flags(&flags(&line)).expect("request");
            let request: MarkRequest = serde_json::from_value(json!({
                "schema_version": LAB_RECORD_MARK_SCHEMA,
                "insert_before": {
                    "step": 2,
                    "frame": "dialog.png",
                    "add": [{"id": "dialog/max", "family": "color",
                             "region": {"x": 70, "y": 10, "width": 4, "height": 4}}],
                    "reuse": ["dialog/title"],
                    "click": {"region": {"x": 66, "y": 6, "width": 12, "height": 12}},
                    "presses": presses
                }
            }))
            .expect("the request form");
            assert_eq!(shortcut, request);
        }

        for line in [
            &[
                "--insert-before",
                "2",
                "--frame",
                "d.png",
                "--maximum",
                "--presses",
                "3",
            ][..],
            &["--maximum"][..],
            &["--presses", "3"][..],
            &["--insert-before", "2", "--frame", "d.png"][..],
            &["--insert-before", "2", "--frame", "d.png", "--presses", "0"][..],
            &[
                "--insert-before",
                "2",
                "--frame",
                "d.png",
                "--presses",
                "1001",
            ][..],
        ] {
            let error = record_mark_request_from_flags(&flags(line)).expect_err("refused");
            assert_eq!(
                error.code, "validation_failed",
                "{line:?}: {}",
                error.message
            );
        }
    }

    // #506 T3 (contracts/lab-recording.md, "Declaring a loop after stop"): `record mark --loop-first
    // 1 --loop-last 2 --rounds-at-most 5 --round-ms 20000 --continue state/list` is the request
    // form's `loop`, without `--continue` the same loop without the member, and `--remove-loop` its
    // `remove_loop`, so the command line and the MCP tool give the Lab the same request; one of the
    // four without the others, `--continue` without them and a count that is no number are refused.
    #[test]
    fn t3_the_loop_flags_declare_the_request_forms_loop() {
        let line = [
            "--loop-first",
            "1",
            "--loop-last",
            "2",
            "--rounds-at-most",
            "5",
            "--round-ms",
            "20000",
        ];
        let mut with_continue = line.to_vec();
        with_continue.extend_from_slice(&["--continue", "state/list"]);
        for (given, declared) in [
            (
                with_continue,
                json!({"first": 1, "last": 2, "rounds_at_most": 5, "round_ms": 20000,
                       "continue": "state/list"}),
            ),
            (
                line.to_vec(),
                json!({"first": 1, "last": 2, "rounds_at_most": 5, "round_ms": 20000}),
            ),
        ] {
            let shortcut = record_mark_request_from_flags(&flags(&given)).expect("request");
            let request: MarkRequest = serde_json::from_value(json!({
                "schema_version": LAB_RECORD_MARK_SCHEMA,
                "loop": declared
            }))
            .expect("the request form");
            assert_eq!(shortcut, request);
        }
        let removed = record_mark_request_from_flags(&flags(&["--remove-loop"])).expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "remove_loop": true
        }))
        .expect("the request form");
        assert_eq!(removed, request);

        for given in [
            &[
                "--loop-first",
                "1",
                "--loop-last",
                "2",
                "--round-ms",
                "20000",
            ][..],
            &["--loop-first", "1"][..],
            &["--continue", "state/list"][..],
            &[
                "--loop-first",
                "1",
                "--loop-last",
                "2",
                "--rounds-at-most",
                "many",
                "--round-ms",
                "20000",
            ][..],
        ] {
            let error = record_mark_request_from_flags(&flags(given)).expect_err("refused");
            assert_eq!(
                error.code, "validation_failed",
                "{given:?}: {}",
                error.message
            );
        }
    }

    // #482 R2 (contracts/lab-recording.md, "Declaring a loop after stop"): `--loop-reads
    // balance,level` beside the four loop flags is the request form's loop with `reads` ["balance",
    // "level"] in that order, so the command line and the MCP tool give the Lab the same request;
    // `--loop-reads` without the loop flags and a list with an empty id are refused.
    #[test]
    fn r2_the_loop_reads_flag_declares_the_loops_reads() {
        let mut line = vec![
            "--loop-first",
            "2",
            "--loop-last",
            "3",
            "--rounds-at-most",
            "5",
            "--round-ms",
            "20000",
        ];
        line.extend_from_slice(&["--loop-reads", "balance,level"]);
        let shortcut = record_mark_request_from_flags(&flags(&line)).expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "loop": {"first": 2, "last": 3, "rounds_at_most": 5, "round_ms": 20000,
                     "reads": ["balance", "level"]}
        }))
        .expect("the request form");
        assert_eq!(shortcut, request);

        let mut empty_id = line[..8].to_vec();
        empty_id.extend_from_slice(&["--loop-reads", "balance,"]);
        for given in [&["--loop-reads", "balance"][..], &empty_id[..]] {
            let error = record_mark_request_from_flags(&flags(given)).expect_err("refused");
            assert_eq!(
                error.code, "validation_failed",
                "{given:?}: {}",
                error.message
            );
        }
    }

    // LINEAR-AGAIN (contracts/lab-recording.md, "Going again after stop"): `record mark
    // --again-first 1 --again-last 2 --again-at-most 3 --again-settle-ms 2000 --again-frame a.png
    // --again-frame b.png` is the request form's `again` with its frames in the order given,
    // without `--again-frame` the same again without them, and `--remove-again` its
    // `remove_again`, so the command line and the MCP tool give the Lab the same request; one of
    // the four without the others, `--again-frame` without them and a count that is no number are
    // refused.
    #[test]
    fn again_the_flags_declare_the_request_forms_again() {
        let line = [
            "--again-first",
            "1",
            "--again-last",
            "2",
            "--again-at-most",
            "3",
            "--again-settle-ms",
            "2000",
        ];
        let mut with_frames = line.to_vec();
        with_frames.extend_from_slice(&["--again-frame", "a.png", "--again-frame", "b.png"]);
        for (given, declared) in [
            (
                with_frames,
                json!({"first": 1, "last": 2, "at_most": 3, "settle_ms": 2000,
                       "frames": ["a.png", "b.png"]}),
            ),
            (
                line.to_vec(),
                json!({"first": 1, "last": 2, "at_most": 3, "settle_ms": 2000}),
            ),
        ] {
            let shortcut = record_mark_request_from_flags(&flags(&given)).expect("request");
            let request: MarkRequest = serde_json::from_value(json!({
                "schema_version": LAB_RECORD_MARK_SCHEMA,
                "again": declared
            }))
            .expect("the request form");
            assert_eq!(shortcut, request);
        }
        let removed = record_mark_request_from_flags(&flags(&["--remove-again"])).expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "remove_again": true
        }))
        .expect("the request form");
        assert_eq!(removed, request);

        for given in [
            &line[..6],
            &["--again-first", "1"][..],
            &["--again-frame", "a.png"][..],
            &[
                "--again-first",
                "1",
                "--again-last",
                "2",
                "--again-at-most",
                "many",
                "--again-settle-ms",
                "2000",
            ][..],
        ] {
            let error = record_mark_request_from_flags(&flags(given)).expect_err("refused");
            assert_eq!(
                error.code, "validation_failed",
                "{given:?}: {}",
                error.message
            );
        }
    }

    // #482 S1 (contracts/lab-recording.md, "Checks on a card"): `record mark --request-json <json>
    // --name-contains alpha` is the request whose select's wanted.fixed holds every name one of
    // whose aliases contains the text, in declaration order, so the command line and the MCP tool
    // (name_contains) give the Lab the same request; the flag without a request is refused.
    #[test]
    fn s1_name_contains_expands_the_requests_wanted_names() {
        let select = json!({
            "slots": [{"rect": {"x": 8, "y": 8, "width": 32, "height": 32},
                       "name": {"x": 10, "y": 28, "width": 28, "height": 8}}],
            "read": {"languages": ["en"], "timeout_ms": 1000, "minimum_confidence_milli": 800,
                     "model_ref": "neutral-ocr",
                     "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            "names": [{"id": "item_a", "aliases": ["ALPHA"]},
                      {"id": "item_b", "aliases": ["BRAVO"]},
                      {"id": "item_c", "aliases": ["Alpha Plus"]}],
            "match": {"max_distance": 1, "minimum_margin": 1},
            "wanted": {"name": "list_item"}
        });
        let text = json!({"schema_version": LAB_RECORD_MARK_SCHEMA, "step": 1, "select": select})
            .to_string();

        let request = record_mark_request(&flags(&[
            "--request-json",
            text.as_str(),
            "--name-contains",
            "alpha",
        ]))
        .expect("request");

        let mut expanded = select.clone();
        expanded["wanted"]["fixed"] = json!(["item_a", "item_c"]);
        let expected: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "step": 1,
            "select": expanded
        }))
        .expect("the request form");
        assert_eq!(request, expected);
        let error =
            record_mark_request(&flags(&["--name-contains", "alpha"])).expect_err("refused");
        assert_eq!(error.code, "validation_failed", "{}", error.message);
        assert_eq!(
            error.details,
            Some(json!({"argument": "name_contains", "reason": "request_only"}))
        );
    }

    // #463 S2-5 (contracts/lab-recording.md, "Drawing a box"): `record mark --box
    // <use>=x1,y1:x2,y2`, repeated, gives the request form's `boxes` in the order given, so the
    // command line and the MCP tools (which hand the request form on unchanged) give the Lab the
    // same request. The four numbers `x,y,w,h` of every other rectangle flag, a use that is neither
    // `recognize` nor `press`, a value without `=` and a corner that is not `x,y` are refused, and
    // `--box` beside `--request-json` is refused as every shortcut flag is.
    #[test]
    fn s25_the_box_flag_declares_the_request_forms_boxes() {
        let shortcut = record_mark_request_from_flags(&flags(&[
            "--page",
            "title",
            "--box",
            "recognize=1180,664:1252,688",
            "--box",
            "press=1252,688:1180,664",
        ]))
        .expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "page": "title",
            "boxes": [
                {"use": "recognize", "corners": [{"x": 1180, "y": 664}, {"x": 1252, "y": 688}]},
                {"use": "press", "corners": [{"x": 1252, "y": 688}, {"x": 1180, "y": 664}]}
            ]
        }))
        .expect("the request form");
        assert_eq!(shortcut, request);

        for value in [
            "recognize=1180,664,73,25",
            "hover=1180,664:1252,688",
            "recognize1180,664:1252,688",
            "press=1180,664:1252",
            "press=1180,top:1252,688",
        ] {
            let error = record_mark_request_from_flags(&flags(&["--box", value])).expect_err(value);
            assert_eq!(
                error.code, "validation_failed",
                "{value}: {}",
                error.message
            );
        }

        let temp = tempfile::TempDir::new().expect("temporary directory");
        let lock =
            RecordingLock::acquire(temp.path(), "neutral.instance", "record mark", "Lab-CLI")
                .expect("recording lock");
        let error = run_record_mark(
            &GlobalOptions::default(),
            &flags(&["--request-json", "{}", "--box", "press=1,1:2,2"]),
            &lock,
        )
        .expect_err("--box beside --request-json");
        assert_eq!(error.code, "validation_failed", "{}", error.message);
        assert!(error.message.contains("--box"), "{}", error.message);
    }

    // #463 S2-8' fix round 1 (contracts/lab-recording.md, "Folding swipes into a scrolling
    // search"; the review's (h)): `record mark --fold-scan <b> --fold-first <a>` is the request
    // form's step action `{"kind": "fold_scan", "step": b, "first": a}` and `--unfold-scan <b>` its
    // `{"kind": "unfold_scan", "step": b}`, so the command line and the MCP tools (which hand the
    // request form on unchanged) give the Lab the same request. `--fold-scan` without
    // `--fold-first`, `--fold-first` without `--fold-scan`, and a fold beside another step action
    // are refused.
    #[test]
    fn s28_fix1_the_fold_flags_declare_the_request_forms_step_actions() {
        let folding =
            record_mark_request_from_flags(&flags(&["--fold-scan", "5", "--fold-first", "2"]))
                .expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "step_action": {"kind": "fold_scan", "step": 5, "first": 2}
        }))
        .expect("the request form");
        assert_eq!(folding, request);

        let unfolding =
            record_mark_request_from_flags(&flags(&["--unfold-scan", "5"])).expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "step_action": {"kind": "unfold_scan", "step": 5}
        }))
        .expect("the request form");
        assert_eq!(unfolding, request);

        for args in [
            &["--fold-scan", "5"][..],
            &["--fold-first", "2"][..],
            &[
                "--fold-scan",
                "5",
                "--fold-first",
                "2",
                "--unfold-scan",
                "5",
            ][..],
            &["--unfold-scan", "5", "--drop-step", "3"][..],
        ] {
            let error = record_mark_request_from_flags(&flags(args)).expect_err("refused");
            assert_eq!(
                error.code, "validation_failed",
                "{args:?}: {}",
                error.message
            );
        }
    }

    // #463 KR-1 fix round 1 (the independent review's (h); contracts/lab-recording.md, "Key
    // steps"): `record mark --key back` is the request form's `"key": {"key": "back"}` and
    // `--no-key` its `"key": false`, and beside `--optional-after` `--key back` is the inserted
    // step's `optional_after.key`, so the command line and the MCP tool (which hands the request
    // form on unchanged) give the Lab the same request; both flags at once are refused.
    #[test]
    fn kr1_the_key_flags_declare_the_request_forms_key() {
        let declared = record_mark_request_from_flags(&flags(&[
            "--step",
            "2",
            "--key",
            "back",
            "--replace-click",
            "--click-guard",
            "ui/title",
        ]))
        .expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "step": 2,
            "key": {"key": "back"},
            "replace_click": true,
            "click_guard": "ui/title"
        }))
        .expect("the request form");
        assert_eq!(declared, request);

        let taken_back =
            record_mark_request_from_flags(&flags(&["--step", "2", "--no-key"])).expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "step": 2,
            "key": false
        }))
        .expect("the request form");
        assert_eq!(taken_back, request);

        let inserted = record_mark_request_from_flags(&flags(&[
            "--optional-after",
            "3",
            "--frame",
            "notice.png",
            "--color",
            "popup/notice=20,50,4,4",
            "--key",
            "back",
        ]))
        .expect("request");
        let request: MarkRequest = serde_json::from_value(json!({
            "schema_version": LAB_RECORD_MARK_SCHEMA,
            "optional_after": {
                "step": 3,
                "frame": "notice.png",
                "add": [{"id": "popup/notice", "family": "color",
                         "region": {"x": 20, "y": 50, "width": 4, "height": 4}}],
                "key": {"key": "back"}
            }
        }))
        .expect("the request form");
        assert_eq!(inserted, request);

        let error = record_mark_request_from_flags(&flags(&["--key", "back", "--no-key"]))
            .expect_err("--key beside --no-key");
        assert_eq!(error.code, "validation_failed", "{}", error.message);
    }
}
