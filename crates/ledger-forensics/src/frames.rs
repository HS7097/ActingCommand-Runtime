// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #375 R5e: `actingledger frames`, the read-only frame listing (model-375 §2.8).
//!
//! It reads the whole ledger, a large one only when asked to (#285 S2, [`WholeLedgerRead`]), and no
//! material, takes the two dedup switches of the frame retention from the latest
//! `config.parameters.top_level` runtime fact (which actingd writes at each start), and evaluates
//! the frame retention view at the tool's clock, so it classes frames as the running actingd
//! does. Then it stats the frames it prints, and only after that walks
//! `kept\` for the folder sizes: a frame moved between the two is found by the walk, and a
//! frame found in both places counts `in_folder`. It writes nothing and reads no file contents.
//!
//! #422 LN-7c Q (`rd-1026/ln7c/final-query.md` §1, §4): the classes and due times of the frames
//! in the live frame store are the frame cleaner's own, statement L's answers on a read-only
//! connection of the listing's own; the kept frames are answered by statement K (`evidence`):
//! which ones the next pass removes as confirmed or at `frame_retention_evidence_max_age_days`,
//! which kept files this ledger does not know (`kept_unknown`), and who confirmed each confirmed
//! evidence frame (`confirmed_by`). A frame index that does not cover the ledger fails the listing
//! (`ledger_index_mismatch`): the cleaner would decide nothing either.

use super::{
    ForensicError, ForensicOutput, ForensicReport, ForensicResult, WholeLedgerRead,
    map_ledger_error,
};
use crate::codes::{ForensicsCode, ForensicsLocation};
use actingcommand_artifact_store::{KEPT_DIRECTORY, KeptLeafListing, list_kept_folders};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::CodeStr;
use actingcommand_contract::{
    ArtifactId, ArtifactKind, CONFIG_TOP_LEVEL_SECTION, EventPayload, EventType, FactScalar,
    FactValue, InstanceId, RunId, RuntimeFactRecord, RuntimePayload, TaskPayload, TaskSemanticFact,
    config_parameters_fact_key,
};
use actingcommand_ledger::{
    FrameConfirmation, FrameErrorPoint, FrameQuery, FrameQueryAction, FrameQueryOutcome,
    FrameQuerySettings, FrameRetentionClass, FrameRetentionFrame, FrameRetentionSwitches,
    FrameRetentionView, GlobalLedger, GlobalLedgerEvidenceConfig, LedgerCode, LiveFrameAnswer,
    PersistedEvent, live_frame_ids,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The runtime fact `actingctl clear-kept` records for each cleared folder (model-375 §2.7):
/// one row `folder`, `cleared_at_unix_ms`.
pub const KEPT_FOLDER_CLEARED_FACT_KEY: &str = "host.kept_folder_cleared";
/// The configuration keys of the switches the classes read (actingd-config revision 4). Workflow
/// #513 A1 retired the third, `frame_retention_enabled` (the cleaner always runs): a fact an
/// earlier actingd wrote still names it, and the listing reads past it.
const DEDUP_ERROR_KEY: &str = "frame_retention_dedup_error";
const DEDUP_LAB_KEY: &str = "frame_retention_dedup_lab";
/// #422 LN-7c Q: the evidence-frame rule's age (actingd-config revision 16). A fact written before
/// the key leaves the listing at the key's default, and the statements take the defaults of
/// `ledger_observer.read_check_vm_steps` and `ledger_observer.frame_query_chunk_frames`: all three
/// are read from actingd's defaults file (`SHIPPED_DEFAULTS`; review F4), not kept here.
const EVIDENCE_MAX_AGE_KEY: &str = "frame_retention_evidence_max_age_days";
const CHECK_VM_STEPS_KEY: &str = "ledger_observer.read_check_vm_steps";
const CHUNK_FRAMES_KEY: &str = "ledger_observer.frame_query_chunk_frames";
/// #422 LN-7c Q (review F4): actingd's defaults file, as the program embeds it (the key table of
/// `actingcommand-runtime-config` reads the same bytes, `SHIPPED_DEFAULTS` there).
const SHIPPED_DEFAULTS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../distribution/windows/actingd.defaults.json"
));
const DAY_MS: i64 = 86_400_000;
const DAY: u64 = 86_400_000;
/// A resource reading frame stays 7 days.
const RESOURCE_DAYS: u64 = 7;
/// `ERROR_DELETE_PENDING`: a file that is being deleted is no longer there.
const DELETE_PENDING: i32 = 303;

/// `--class`: the frames the listing selects. `All` is every settled class and never includes
/// `Running`; `Due` is every duplicate, default and resource frame whose due time has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameClassFilter {
    All,
    Lab,
    Error,
    Resource,
    Duplicate,
    Default,
    Due,
    Running,
}

impl FrameClassFilter {
    /// `lab`, `error`, `resource`, `duplicate`, `default`, `due`, `running` or `all`.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "all" => Self::All,
            "lab" => Self::Lab,
            "error" => Self::Error,
            "resource" => Self::Resource,
            "duplicate" => Self::Duplicate,
            "default" => Self::Default,
            "due" => Self::Due,
            "running" => Self::Running,
            _ => return None,
        })
    }
}

/// `--before <YYYY-MM-DD>`: a calendar date, which the listing reads as its local midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDate {
    year: i64,
    month: i64,
    day: i64,
}

impl LocalDate {
    /// `YYYY-MM-DD`, a real date of the proleptic Gregorian calendar.
    pub fn parse(value: &str) -> Option<Self> {
        let bytes = value.as_bytes();
        let shaped = bytes.len() == 10
            && bytes.iter().enumerate().all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            });
        if !shaped {
            return None;
        }
        // Every byte is ASCII, so these slices are character boundaries.
        let year = value[0..4].parse::<i64>().ok()?;
        let month = value[5..7].parse::<i64>().ok()?;
        let day = value[8..10].parse::<i64>().ok()?;
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        (1..=days)
            .contains(&day)
            .then_some(Self { year, month, day })
    }

    /// The UTC instant of this date's local midnight, at the offset `local` gives for an
    /// instant (milliseconds east of UTC); `None` when the offset is unknown.
    fn midnight_unix_ms(self, local: fn(u64) -> Option<i64>) -> Option<u64> {
        let year = if self.month <= 2 {
            self.year - 1
        } else {
            self.year
        };
        let era = year.div_euclid(400);
        let year_of_era = year - era * 400;
        let day_of_year = (153 * ((self.month + 9) % 12) + 2) / 5 + self.day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        let days = era * 146_097 + day_of_era - 719_468;
        let wall = days.checked_mul(DAY_MS)?;
        let first = wall.checked_sub(local(u64::try_from(wall).ok()?)?)?;
        let utc = wall.checked_sub(local(u64::try_from(first).ok()?)?)?;
        u64::try_from(utc).ok()
    }
}

/// One `actingledger --state-root <root> frames` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForensicFramesRequest {
    pub state_root: PathBuf,
    pub class: FrameClassFilter,
    /// Only frames captured before this date's local midnight.
    pub before: Option<LocalDate>,
    pub instance: Option<InstanceId>,
    pub run: Option<RunId>,
    /// Only the frames of this error point's window; it must name an error point.
    pub error_sequence: Option<u64>,
    /// Print every selected settled frame's path with its class.
    pub paths: bool,
    /// #285 S2: how much of the ledger the listing may read; it reads it whole.
    pub whole_ledger: WholeLedgerRead,
}

/// A number of frames and their bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct FrameCount {
    pub frames: u64,
    pub bytes: u64,
}

impl FrameCount {
    fn count(&mut self, bytes: u64) {
        self.frames = self.frames.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes);
    }
}

/// The selected frames of one settled class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct FrameClassTotals {
    pub frames: u64,
    pub bytes: u64,
    /// What the next sweep deletes: a due duplicate, default or resource frame still at its
    /// object key.
    pub due_now: FrameCount,
    /// A Lab or error frame with its folder, still at its object key.
    pub to_move: FrameCount,
    /// Found in `kept\` by the walk, whatever the frame's class is now.
    pub in_folder: FrameCount,
    /// In neither place: deleted by hand, or already removed.
    pub absent: FrameCount,
}

impl FrameClassTotals {
    fn count(&mut self, bytes: u64) {
        self.frames = self.frames.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes);
    }
}

/// The selected frames per class; `running` carries counts only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct FrameTotals {
    pub lab: FrameClassTotals,
    pub error: FrameClassTotals,
    pub resource: FrameClassTotals,
    pub duplicate: FrameClassTotals,
    pub default: FrameClassTotals,
    pub running: FrameCount,
}

/// The switches the view was evaluated with, from the latest `config.parameters.top_level`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FrameSwitchesReport {
    pub dedup_error: bool,
    pub dedup_lab: bool,
}

/// One error point: its sequence, event type, code, time, run, and its run's package and task
/// labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FrameErrorPointReport {
    pub sequence: u64,
    pub event_type: EventType,
    pub code: CodeStr,
    pub at_unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_label: Option<String>,
}

/// One kept leaf: a leaf the walk found, or one the index places frames in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeptFolderReport {
    /// `kept/<date>/<leaf>`, relative to the state root.
    pub path: String,
    pub date: String,
    pub leaf: String,
    /// The kept frame files the walk found in it.
    pub present: FrameCount,
    /// The frames the index places in it.
    pub placed: u64,
    /// Its owner point, then any later points whose windows hold its error frames.
    pub error_points: Vec<FrameErrorPointReport>,
}

/// One error point with its window (`--class error` or `--error-sequence`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ErrorPointFramesReport {
    #[serde(flatten)]
    pub point: FrameErrorPointReport,
    /// The frames its window holds.
    pub window: FrameCount,
    /// Those of them kept as error frames.
    pub kept: FrameCount,
    /// The folders holding its kept frames.
    pub folders: Vec<String>,
}

/// One `host.kept_folder_cleared` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClearedFolderReport {
    pub sequence: u64,
    pub folder: String,
    pub cleared_at_unix_ms: u64,
}

/// Artifacts that are not capture frames; they are never deleted automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct NonFrameTotals {
    pub artifacts: u64,
    pub bytes: u64,
}

/// One printed frame path (`--paths`): `kept/…` when the walk found it, else its object key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FramePathReport {
    pub path: String,
    pub class: &'static str,
}

/// The listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FramesReport {
    pub through_sequence: u64,
    pub evaluated_at_unix_ms: u64,
    /// `--before`, as the UTC instant of its local midnight.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_unix_ms: Option<u64>,
    pub switches: FrameSwitchesReport,
    pub totals: FrameTotals,
    pub folders: Vec<KeptFolderReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_points: Option<Vec<ErrorPointFramesReport>>,
    /// Every clear event, not only the latest fact.
    pub cleared: Vec<ClearedFolderReport>,
    pub non_frame: NonFrameTotals,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<FramePathReport>>,
    /// #422 LN-7c Q: the evidence-frame rule as the frame cleaner's statements answer it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<EvidenceFramesReport>,
}

/// #422 LN-7c Q (final-query §4): the evidence frames, as statements K and L answer them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EvidenceFramesReport {
    /// `frame_retention_evidence_max_age_days` the answers use: the latest
    /// `config.parameters.top_level` fact's, else the key's default.
    pub max_age_days: u64,
    /// Kept frames that stay: unconfirmed and younger than `max_age_days`.
    pub kept_staying: FrameCount,
    /// Kept frames the next pass removes because a read confirmation covers them.
    pub kept_remove_confirmed: FrameCount,
    /// Kept frames the next pass removes at `max_age_days`.
    pub kept_remove_expired: FrameCount,
    /// Kept frame files whose artifact id has no `artifact.verified` row in this ledger: the
    /// cleaner leaves them.
    pub kept_unknown: FrameCount,
    /// Live Lab and error frames the next pass removes, instead of moving them, because a read
    /// confirmation covers them.
    pub live_remove_confirmed: FrameCount,
    /// Every confirmed evidence frame, kept or live, with who confirmed it.
    pub confirmed: Vec<ConfirmedFrameReport>,
}

/// One confirmed evidence frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfirmedFrameReport {
    /// `kept/<date>/<leaf>/<file>`, or its object key while it is live.
    pub path: String,
    pub artifact_id: ArtifactId,
    /// Its ingestion time, the time its ages count from.
    pub captured_at_unix_ms: u64,
    pub confirmed_by: FrameConfirmation,
}

/// What the listing reads from the ledger besides the frame view.
pub(crate) struct FrameLedgerFacts {
    switches: FrameSwitchesReport,
    /// #422 LN-7c Q: `frame_retention_evidence_max_age_days` of the same fact, when it names it.
    evidence_max_age_days: Option<u64>,
    cleared: Vec<ClearedFolderReport>,
    /// The package and task labels of each run.
    labels: BTreeMap<RunId, (String, String)>,
    non_frame: NonFrameTotals,
}

/// Collects [`FrameLedgerFacts`] in ledger order.
#[derive(Default)]
pub(crate) struct FrameFactsBuilder {
    /// The latest `config.parameters.top_level` value.
    parameters: Option<FactValue>,
    cleared: Vec<ClearedFolderReport>,
    labels: BTreeMap<RunId, (String, String)>,
    non_frame: BTreeMap<ArtifactId, u64>,
}

impl FrameFactsBuilder {
    /// A runtime fact recorded at `sequence`.
    pub(crate) fn fact(&mut self, sequence: u64, record: &RuntimeFactRecord) -> ForensicResult<()> {
        if record.key == config_parameters_fact_key(CONFIG_TOP_LEVEL_SECTION) {
            self.parameters = Some(record.value.clone());
        } else if record.key == KEPT_FOLDER_CLEARED_FACT_KEY {
            self.cleared.push(cleared_folder(sequence, &record.value)?);
        }
        Ok(())
    }

    /// A run's `PackageAdmitted` labels; the first one stays.
    pub(crate) fn package(&mut self, run: RunId, package_label: &str, task_label: &str) {
        self.labels
            .entry(run)
            .or_insert_with(|| (package_label.to_owned(), task_label.to_owned()));
    }

    /// An artifact an event names.
    pub(crate) fn artifact(&mut self, artifact: ArtifactId, kind: ArtifactKind, byte_count: u64) {
        if kind != ArtifactKind::CaptureFrame {
            self.non_frame.entry(artifact).or_insert(byte_count);
        }
    }

    /// The facts; the two switches must be in the latest `config.parameters.top_level`.
    pub(crate) fn finish(self) -> ForensicResult<FrameLedgerFacts> {
        let switches = self
            .parameters
            .as_ref()
            .and_then(parameter_switches)
            .ok_or_else(|| {
                ForensicError::new(
                    ForensicsCode::FrameSwitchesUnavailable.code(),
                    ForensicsLocation::ListFrames.location(),
                    format!(
                        "the latest {} fact does not name {DEDUP_ERROR_KEY} and {DEDUP_LAB_KEY}",
                        config_parameters_fact_key(CONFIG_TOP_LEVEL_SECTION)
                    ),
                )
            })?;
        let evidence_max_age_days = self.parameters.as_ref().and_then(evidence_max_age_days);
        Ok(FrameLedgerFacts {
            switches,
            evidence_max_age_days,
            cleared: self.cleared,
            labels: self.labels,
            non_frame: NonFrameTotals {
                artifacts: self.non_frame.len() as u64,
                bytes: self
                    .non_frame
                    .values()
                    .fold(0_u64, |sum, bytes| sum.saturating_add(*bytes)),
            },
        })
    }
}

/// The listing's selection, with `--before` at its UTC instant.
pub(crate) struct FrameSelection {
    pub(crate) class: FrameClassFilter,
    pub(crate) before_unix_ms: Option<u64>,
    pub(crate) instance: Option<InstanceId>,
    pub(crate) run: Option<RunId>,
    pub(crate) error_sequence: Option<u64>,
    pub(crate) paths: bool,
}

/// `actingledger frames`: the frame listing of one state root, read-only.
pub fn list_frames(request: ForensicFramesRequest) -> ForensicResult<ForensicOutput> {
    if request.state_root.as_os_str().is_empty() {
        return Err(ForensicError::new(
            ForensicsCode::InvalidStateRoot.code(),
            ForensicsLocation::ValidateForensicRequest.location(),
            "state root is empty",
        ));
    }
    request.whole_ledger.admit(&request.state_root)?;
    // Read-only and without material: no artifact is opened or verified, so the listing
    // holds no recovery authority.
    let config = GlobalLedgerEvidenceConfig::new(&request.state_root);
    let snapshot = GlobalLedger::open_evidence(config.sqlite_material_not_read(), |_| None)
        .map_err(map_ledger_error)?;
    let facts = ledger_facts(snapshot.events())?;
    let now_unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .ok_or_else(clock_failed)?;
    let switches = FrameRetentionSwitches {
        dedup_error: facts.switches.dedup_error,
        dedup_lab: facts.switches.dedup_lab,
    };
    let mut view = snapshot
        .frame_retention_view(now_unix_ms, switches)
        .map_err(map_ledger_error)?;
    drop(snapshot);
    // #422 LN-7c Q: the cleaner's own answers, on a read-only connection of the listing's own.
    // Review F4: the keys' defaults come from actingd's defaults file.
    let max_age_days = match facts.evidence_max_age_days {
        Some(days) => days,
        None => shipped_default(EVIDENCE_MAX_AGE_KEY)?,
    };
    let chunk_frames = usize::try_from(shipped_default(CHUNK_FRAMES_KEY)?)
        .unwrap_or(usize::MAX)
        .max(1);
    let check_vm_steps = u32::try_from(shipped_default(CHECK_VM_STEPS_KEY)?).unwrap_or(u32::MAX);
    let settings = FrameQuerySettings {
        now_unix_ms,
        switches,
        evidence_max_age_ms: max_age_days.saturating_mul(DAY),
    };
    let mut query = FrameQuery::open_state_root(&request.state_root, check_vm_steps)
        .map_err(map_ledger_error)?;
    let confirmed_live = class_live_frames(
        &request.state_root,
        &mut query,
        &mut view,
        &settings,
        chunk_frames,
    )?;
    let kept_leaves = list_kept_folders(&request.state_root).map_err(|error| {
        ForensicError::relayed(
            error.code(),
            ForensicsLocation::ListFrames.as_str(),
            error.to_string(),
        )
    })?;
    let evidence = evidence_report(
        &mut query,
        &view,
        &kept_leaves,
        &confirmed_live,
        &settings,
        max_age_days,
        chunk_frames,
    )?;
    drop(query);
    let before_unix_ms = match request.before {
        Some(date) => Some(
            date.midnight_unix_ms(actingcommand_ledger::local_time::machine_local_offset_ms)
                .ok_or_else(clock_failed)?,
        ),
        None => None,
    };
    let selection = FrameSelection {
        class: request.class,
        before_unix_ms,
        instance: request.instance,
        run: request.run,
        error_sequence: request.error_sequence,
        paths: request.paths,
    };
    let mut report = frames_report(&request.state_root, &view, facts, &selection)?;
    report.evidence = Some(evidence);
    Ok(ForensicOutput::Machine(ForensicReport::Frames(Box::new(
        report,
    ))))
}

/// #422 LN-7c Q (review F4): the defaults file's value of `key` (a top-level member, or
/// `<section>.<member>`), a non-negative integer. A defaults file that does not name it leaves the
/// listing without the cleaner's settings: `frame_switches_unavailable`, as for the switches.
fn shipped_default(key: &str) -> ForensicResult<u64> {
    let unavailable = || {
        ForensicError::new(
            ForensicsCode::FrameSwitchesUnavailable.code(),
            ForensicsLocation::ListFrames.location(),
            format!("the defaults file does not name {key} as an integer"),
        )
    };
    let defaults =
        serde_json::from_str::<serde_json::Value>(SHIPPED_DEFAULTS).map_err(|_| unavailable())?;
    key.split('.')
        .try_fold(&defaults, |value, member| value.get(member))
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(unavailable)
}

/// The frame index does not cover the ledger: the cleaner decides nothing, nor does the listing.
fn frame_refs_incomplete() -> ForensicError {
    ForensicError::new(
        LedgerCode::LedgerIndexMismatch.code(),
        ForensicsLocation::ListFrames.location(),
        "table=ledger_frame_refs frame_refs_incomplete",
    )
}

/// The answer of one statement, or the listing's error.
fn answered<T>(outcome: FrameQueryOutcome<T>) -> ForensicResult<T> {
    match outcome {
        FrameQueryOutcome::Answered { value, .. } => Ok(value),
        // The listing's query has no stop: a stopped statement is an incomplete answer too.
        FrameQueryOutcome::Incomplete | FrameQueryOutcome::Stopped => Err(frame_refs_incomplete()),
    }
}

/// #422 LN-7c Q: classes the frames in the live frame store by statement L, as the cleaner does
/// (W once, L per chunk of `chunk_frames`), and sets each one's due time from its action. Returns
/// the live frames L removes as confirmed evidence.
fn class_live_frames(
    root: &Path,
    query: &mut FrameQuery,
    view: &mut FrameRetentionView,
    settings: &FrameQuerySettings,
    chunk_frames: usize,
) -> ForensicResult<Vec<LiveFrameAnswer>> {
    let live = live_frame_ids(root)
        .map_err(|error| {
            ForensicError::new(
                ForensicsCode::FrameStatFailed.code(),
                ForensicsLocation::ListFrames.location(),
                format!(
                    "path=artifacts io_kind={:?} os_error={:?}",
                    error.kind(),
                    error.raw_os_error()
                ),
            )
        })?
        .into_iter()
        .collect::<Vec<_>>();
    if live.is_empty() {
        return Ok(Vec::new());
    }
    let waits = answered(query.waits().map_err(map_ledger_error)?)?;
    let positions = view
        .frames
        .iter()
        .enumerate()
        .map(|(position, frame)| (frame.reference.artifact_id, position))
        .collect::<BTreeMap<_, _>>();
    let mut confirmed = Vec::new();
    for chunk in live.chunks(chunk_frames) {
        for answer in answered(
            query
                .live(chunk, &waits, settings)
                .map_err(map_ledger_error)?,
        )? {
            if let Some(frame) = positions
                .get(&answer.artifact_id)
                .and_then(|position| view.frames.get_mut(*position))
            {
                frame.class = answer.class;
                frame.due_unix_ms = due_of(&answer, settings.now_unix_ms);
            }
            if answer.action == FrameQueryAction::RemoveConfirmed {
                confirmed.push(answer);
            }
        }
    }
    Ok(confirmed)
}

/// A live frame's due time by its action: the 1-day or 7-day mark of a frame kept or removed by
/// age, the listing's clock for one removed as a duplicate or as confirmed evidence, none for a
/// frame that is moved or not settled.
fn due_of(answer: &LiveFrameAnswer, now: u64) -> Option<u64> {
    let resource = answer.class == FrameRetentionClass::Resource;
    let by_age =
        answer
            .created_at_unix_ms
            .saturating_add(if resource { RESOURCE_DAYS * DAY } else { DAY });
    match answer.action {
        FrameQueryAction::Keep | FrameQueryAction::KeepResource | FrameQueryAction::Remove => {
            Some(by_age)
        }
        FrameQueryAction::RemoveDuplicate
        | FrameQueryAction::RemoveConfirmed
        | FrameQueryAction::RemoveExpired => Some(now),
        FrameQueryAction::Running | FrameQueryAction::MoveLab | FrameQueryAction::MoveError => None,
    }
}

/// #422 LN-7c Q: statement K over the kept listing (per chunk of `chunk_frames`), and who
/// confirmed each confirmed evidence frame (the kept ones K removes as confirmed, and
/// `confirmed_live`).
fn evidence_report(
    query: &mut FrameQuery,
    view: &FrameRetentionView,
    leaves: &[KeptLeafListing],
    confirmed_live: &[LiveFrameAnswer],
    settings: &FrameQuerySettings,
    max_age_days: u64,
    chunk_frames: usize,
) -> ForensicResult<EvidenceFramesReport> {
    let mut report = EvidenceFramesReport {
        max_age_days,
        kept_staying: FrameCount::default(),
        kept_remove_confirmed: FrameCount::default(),
        kept_remove_expired: FrameCount::default(),
        kept_unknown: FrameCount::default(),
        live_remove_confirmed: FrameCount::default(),
        confirmed: Vec::new(),
    };
    // The first file of each artifact id, as the cleaner takes it.
    let mut kept = BTreeMap::<ArtifactId, (String, u64)>::new();
    for leaf in leaves {
        for file in &leaf.files {
            let path = format!(
                "{KEPT_DIRECTORY}/{}/{}/{}",
                leaf.date, leaf.leaf, file.file_name
            );
            match kept_artifact(&file.object_file) {
                Some(id) => {
                    kept.entry(id).or_insert((path, file.byte_count));
                }
                None => report.kept_unknown.count(file.byte_count),
            }
        }
    }
    let ids = kept.keys().copied().collect::<Vec<_>>();
    let mut answered_ids = BTreeSet::new();
    for chunk in ids.chunks(chunk_frames) {
        for answer in answered(query.kept(chunk, settings).map_err(map_ledger_error)?)? {
            let Some((path, bytes)) = kept.get(&answer.artifact_id) else {
                continue;
            };
            answered_ids.insert(answer.artifact_id);
            match answer.action {
                FrameQueryAction::RemoveConfirmed => {
                    report.kept_remove_confirmed.count(*bytes);
                    let confirmed_by = confirmed_by(
                        query,
                        answer.artifact_id,
                        answer.run_id,
                        answer.created_at_unix_ms,
                    )?;
                    report.confirmed.push(ConfirmedFrameReport {
                        path: path.clone(),
                        artifact_id: answer.artifact_id,
                        captured_at_unix_ms: answer.created_at_unix_ms,
                        confirmed_by,
                    });
                }
                FrameQueryAction::RemoveExpired => report.kept_remove_expired.count(*bytes),
                _ => report.kept_staying.count(*bytes),
            }
        }
    }
    for (id, (_, bytes)) in &kept {
        if !answered_ids.contains(id) {
            report.kept_unknown.count(*bytes);
        }
    }
    for answer in confirmed_live {
        let frame = view
            .frames
            .iter()
            .find(|frame| frame.reference.artifact_id == answer.artifact_id);
        report.live_remove_confirmed.count(
            frame
                .map(|frame| frame.reference.byte_count)
                .unwrap_or_default(),
        );
        let confirmed_by = confirmed_by(
            query,
            answer.artifact_id,
            frame.and_then(|frame| frame.run_id),
            answer.created_at_unix_ms,
        )?;
        report.confirmed.push(ConfirmedFrameReport {
            path: frame
                .and_then(|frame| frame.reference.object_key.clone())
                .unwrap_or_default(),
            artifact_id: answer.artifact_id,
            captured_at_unix_ms: answer.created_at_unix_ms,
            confirmed_by,
        });
    }
    Ok(report)
}

/// Who confirmed reading a frame the statements remove as confirmed: its first confirmation at or
/// after its capture. The statement found one, so none here is the index's mismatch.
fn confirmed_by(
    query: &mut FrameQuery,
    artifact: ArtifactId,
    run: Option<RunId>,
    at: u64,
) -> ForensicResult<FrameConfirmation> {
    query
        .confirmation(artifact, run, at)
        .map_err(map_ledger_error)?
        .ok_or_else(|| {
            ForensicError::new(
                LedgerCode::LedgerIndexMismatch.code(),
                ForensicsLocation::ListFrames.location(),
                "table=ledger_frame_refs confirmation not found",
            )
        })
}

/// The artifact id of a kept file's object file `artifact_<hex>.png`.
fn kept_artifact(object_file: &str) -> Option<ArtifactId> {
    let id = object_file.strip_suffix(".png")?;
    serde_json::from_value(serde_json::Value::String(id.to_owned())).ok()
}

/// `frame_retention_evidence_max_age_days` of a `config.parameters.top_level` value.
fn evidence_max_age_days(value: &FactValue) -> Option<u64> {
    let FactValue::RecordList(rows) = value else {
        return None;
    };
    rows.iter()
        .find_map(|row| match (row.get("key"), row.get("value")) {
            (Some(FactScalar::String(name)), Some(FactScalar::Integer(days)))
                if name == EVIDENCE_MAX_AGE_KEY =>
            {
                u64::try_from(*days).ok()
            }
            _ => None,
        })
}

fn ledger_facts(events: &[PersistedEvent]) -> ForensicResult<FrameLedgerFacts> {
    let mut builder = FrameFactsBuilder::default();
    for event in events {
        for artifact in event.artifacts() {
            builder.artifact(
                *artifact.artifact_id(),
                artifact.kind(),
                artifact.byte_count(),
            );
        }
        match event.payload() {
            EventPayload::Runtime(RuntimePayload::FactRecorded(payload)) => {
                builder.fact(event.sequence(), payload.record())?;
            }
            EventPayload::Task(TaskPayload::Semantic(payload)) => {
                if let TaskSemanticFact::PackageAdmitted {
                    package_label,
                    task_label,
                    ..
                } = payload.fact()
                    && let Some(run) = event.links().run_id()
                {
                    builder.package(*run, package_label, task_label);
                }
            }
            _ => {}
        }
    }
    builder.finish()
}

/// The two switches of a `config.parameters.top_level` value, `None` when one is missing.
fn parameter_switches(value: &FactValue) -> Option<FrameSwitchesReport> {
    let FactValue::RecordList(rows) = value else {
        return None;
    };
    let flag = |key: &str| {
        rows.iter()
            .find_map(|row| match (row.get("key"), row.get("value")) {
                (Some(FactScalar::String(name)), Some(FactScalar::Boolean(value)))
                    if name == key =>
                {
                    Some(*value)
                }
                _ => None,
            })
    };
    Some(FrameSwitchesReport {
        dedup_error: flag(DEDUP_ERROR_KEY)?,
        dedup_lab: flag(DEDUP_LAB_KEY)?,
    })
}

/// One clear event's row: `folder` and `cleared_at_unix_ms`.
fn cleared_folder(sequence: u64, value: &FactValue) -> ForensicResult<ClearedFolderReport> {
    let invalid = || {
        ForensicError::new(
            ForensicsCode::KeptFolderClearedRecordInvalid.code(),
            ForensicsLocation::ListFrames.location(),
            format!("sequence={sequence}"),
        )
    };
    let FactValue::RecordList(rows) = value else {
        return Err(invalid());
    };
    let [row] = rows.as_slice() else {
        return Err(invalid());
    };
    let Some(FactScalar::String(folder)) = row.get("folder") else {
        return Err(invalid());
    };
    let cleared_at_unix_ms = match row.get("cleared_at_unix_ms") {
        Some(FactScalar::TimestampMs(at)) => *at,
        Some(FactScalar::Integer(at)) => u64::try_from(*at).map_err(|_| invalid())?,
        _ => return Err(invalid()),
    };
    Ok(ClearedFolderReport {
        sequence,
        folder: folder.clone(),
        cleared_at_unix_ms,
    })
}

/// The listing of `view` over the files below `root`. It stats every selected settled frame
/// first, then walks `kept\`.
pub(crate) fn frames_report(
    root: &Path,
    view: &FrameRetentionView,
    facts: FrameLedgerFacts,
    selection: &FrameSelection,
) -> ForensicResult<FramesReport> {
    let now = view.evaluated_at_unix_ms;
    // `--error-sequence` must name an error point; a sequence that names none is refused as
    // the usage error it is, never listed as an empty window.
    let named = match selection.error_sequence {
        Some(sequence) => {
            let named = view
                .error_points
                .iter()
                .enumerate()
                .filter(|(_, point)| point.sequence == sequence)
                .map(|(index, _)| index)
                .collect::<BTreeSet<_>>();
            if named.is_empty() {
                return Err(ForensicError::new(
                    SharedCode::InvalidArguments.code(),
                    ForensicsLocation::ListFrames.location(),
                    format!("no error point has sequence {sequence}"),
                ));
            }
            Some(named)
        }
        None => None,
    };
    let selected = view
        .frames
        .iter()
        .filter(|frame| selects(selection, named.as_ref(), frame, now))
        .collect::<Vec<_>>();
    let mut at_object = Vec::with_capacity(selected.len());
    for frame in &selected {
        at_object.push(frame.class != FrameRetentionClass::Running && object_present(root, frame)?);
    }
    let leaves = list_kept_folders(root).map_err(|error| {
        ForensicError::relayed(
            error.code(),
            ForensicsLocation::ListFrames.as_str(),
            error.to_string(),
        )
    })?;
    let mut kept_paths = BTreeMap::<&str, String>::new();
    for leaf in &leaves {
        for file in &leaf.files {
            kept_paths
                .entry(file.object_file.as_str())
                .or_insert_with(|| {
                    format!(
                        "{KEPT_DIRECTORY}/{}/{}/{}",
                        leaf.date, leaf.leaf, file.file_name
                    )
                });
        }
    }

    let mut totals = FrameTotals::default();
    let mut paths = Vec::new();
    for (frame, at_object) in selected.iter().zip(at_object) {
        let bytes = frame.reference.byte_count;
        let class = match frame.class {
            FrameRetentionClass::Running => {
                totals.running.count(bytes);
                continue;
            }
            FrameRetentionClass::Lab => &mut totals.lab,
            FrameRetentionClass::Error => &mut totals.error,
            FrameRetentionClass::Resource => &mut totals.resource,
            FrameRetentionClass::Duplicate => &mut totals.duplicate,
            FrameRetentionClass::Default => &mut totals.default,
        };
        class.count(bytes);
        let path = match object_file(frame).and_then(|file| kept_paths.get(file)) {
            Some(kept) => {
                class.in_folder.count(bytes);
                kept.clone()
            }
            None => {
                if !at_object {
                    class.absent.count(bytes);
                } else if is_due(frame, now) {
                    class.due_now.count(bytes);
                } else if matches!(
                    frame.class,
                    FrameRetentionClass::Lab | FrameRetentionClass::Error
                ) && frame.folder.is_some()
                {
                    class.to_move.count(bytes);
                }
                frame.reference.object_key.clone().unwrap_or_default()
            }
        };
        if selection.paths {
            paths.push(FramePathReport {
                path,
                class: class_name(frame.class),
            });
        }
    }

    // Every walked leaf, and every leaf the index places a frame in.
    let mut folders = BTreeMap::<(String, String), (FrameCount, Vec<&FrameRetentionFrame>)>::new();
    for leaf in &leaves {
        let (present, _) = folders
            .entry((leaf.date.clone(), leaf.leaf.clone()))
            .or_default();
        for file in &leaf.files {
            present.count(file.byte_count);
        }
    }
    for frame in &view.frames {
        if let Some(folder) = &frame.folder {
            folders
                .entry((folder.date.clone(), folder.leaf.clone()))
                .or_default()
                .1
                .push(frame);
        }
    }
    let folders = folders
        .into_iter()
        .map(|((date, leaf), (present, placed))| {
            let owner = view
                .error_points
                .iter()
                .position(|point| point.date == date && point.leaf == leaf);
            let owner_sequence = owner.map(|index| view.error_points[index].sequence);
            let later = placed
                .iter()
                .filter(|frame| frame.class == FrameRetentionClass::Error)
                .flat_map(|frame| frame.windows.iter().copied())
                .filter(|index| {
                    Some(*index) != owner
                        && view.error_points.get(*index).is_some_and(|point| {
                            owner_sequence.is_none_or(|first| point.sequence > first)
                        })
                })
                .collect::<BTreeSet<_>>();
            let error_points = owner
                .into_iter()
                .chain(later)
                .filter_map(|index| view.error_points.get(index))
                .map(|point| point_report(point, &facts.labels))
                .collect();
            KeptFolderReport {
                path: format!("{KEPT_DIRECTORY}/{date}/{leaf}"),
                date,
                leaf,
                present,
                placed: placed.len() as u64,
                error_points,
            }
        })
        .collect::<Vec<_>>();

    let error_points = (selection.class == FrameClassFilter::Error || named.is_some()).then(|| {
        view.error_points
            .iter()
            .enumerate()
            .filter(|(index, point)| match &named {
                Some(named) => named.contains(index),
                None => {
                    selection
                        .instance
                        .is_none_or(|instance| point.instance_id == instance)
                        && selection.run.is_none_or(|run| point.run_id == Some(run))
                        && selection
                            .before_unix_ms
                            .is_none_or(|before| point.at_unix_ms < before)
                }
            })
            .map(|(index, point)| {
                let mut window = FrameCount::default();
                let mut kept = FrameCount::default();
                let mut holders = BTreeSet::new();
                for frame in view
                    .frames
                    .iter()
                    .filter(|frame| frame.windows.contains(&index))
                {
                    window.count(frame.reference.byte_count);
                    if frame.class == FrameRetentionClass::Error {
                        kept.count(frame.reference.byte_count);
                        if let Some(folder) = &frame.folder {
                            holders.insert(format!(
                                "{KEPT_DIRECTORY}/{}/{}",
                                folder.date, folder.leaf
                            ));
                        }
                    }
                }
                ErrorPointFramesReport {
                    point: point_report(point, &facts.labels),
                    window,
                    kept,
                    folders: holders.into_iter().collect(),
                }
            })
            .collect()
    });

    Ok(FramesReport {
        through_sequence: view.through_sequence,
        evaluated_at_unix_ms: view.evaluated_at_unix_ms,
        before_unix_ms: selection.before_unix_ms,
        switches: facts.switches,
        totals,
        folders,
        error_points,
        cleared: facts.cleared,
        non_frame: facts.non_frame,
        paths: selection.paths.then_some(paths),
        evidence: None,
    })
}

fn selects(
    selection: &FrameSelection,
    named: Option<&BTreeSet<usize>>,
    frame: &FrameRetentionFrame,
    now: u64,
) -> bool {
    let class = match selection.class {
        FrameClassFilter::All => frame.class != FrameRetentionClass::Running,
        FrameClassFilter::Lab => frame.class == FrameRetentionClass::Lab,
        FrameClassFilter::Error => frame.class == FrameRetentionClass::Error,
        FrameClassFilter::Resource => frame.class == FrameRetentionClass::Resource,
        FrameClassFilter::Duplicate => frame.class == FrameRetentionClass::Duplicate,
        FrameClassFilter::Default => frame.class == FrameRetentionClass::Default,
        FrameClassFilter::Due => is_due(frame, now),
        FrameClassFilter::Running => frame.class == FrameRetentionClass::Running,
    };
    class
        && selection
            .instance
            .is_none_or(|instance| frame.instance_id == instance)
        && selection.run.is_none_or(|run| frame.run_id == Some(run))
        && selection
            .before_unix_ms
            .is_none_or(|before| frame.reference.created_at_unix_ms < before)
        && named.is_none_or(|named| frame.windows.iter().any(|index| named.contains(index)))
}

/// A duplicate, default or resource frame whose due time has come.
fn is_due(frame: &FrameRetentionFrame, now: u64) -> bool {
    matches!(
        frame.class,
        FrameRetentionClass::Resource
            | FrameRetentionClass::Duplicate
            | FrameRetentionClass::Default
    ) && frame.due_unix_ms.is_some_and(|due| due <= now)
}

/// The object's own file name, `artifact_<hex>.png`.
fn object_file(frame: &FrameRetentionFrame) -> Option<&str> {
    frame
        .reference
        .object_key
        .as_deref()
        .and_then(|key| key.rsplit('/').next())
}

/// Whether the frame's file is at its object key. Any error but "not there" fails the listing.
fn object_present(root: &Path, frame: &FrameRetentionFrame) -> ForensicResult<bool> {
    let Some(key) = frame.reference.object_key.as_deref() else {
        return Ok(false);
    };
    match std::fs::symlink_metadata(root.join(key)) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error)
            if error.kind() == ErrorKind::NotFound
                || error.raw_os_error() == Some(DELETE_PENDING) =>
        {
            Ok(false)
        }
        Err(error) => Err(ForensicError::new(
            ForensicsCode::FrameStatFailed.code(),
            ForensicsLocation::ListFrames.location(),
            format!(
                "path={key} io_kind={:?} os_error={:?}",
                error.kind(),
                error.raw_os_error()
            ),
        )),
    }
}

fn point_report(
    point: &FrameErrorPoint,
    labels: &BTreeMap<RunId, (String, String)>,
) -> FrameErrorPointReport {
    let label = point.run_id.as_ref().and_then(|run| labels.get(run));
    FrameErrorPointReport {
        sequence: point.sequence,
        event_type: point.event_type,
        code: point.code.clone(),
        at_unix_ms: point.at_unix_ms,
        run_id: point.run_id,
        package_label: label.map(|(package, _)| package.clone()),
        task_label: label.map(|(_, task)| task.clone()),
    }
}

const fn class_name(class: FrameRetentionClass) -> &'static str {
    match class {
        FrameRetentionClass::Lab => "lab",
        FrameRetentionClass::Error => "error",
        FrameRetentionClass::Resource => "resource",
        FrameRetentionClass::Duplicate => "duplicate",
        FrameRetentionClass::Default => "default",
        FrameRetentionClass::Running => "running",
    }
}

/// The tool's clock or the local time zone cannot be read.
fn clock_failed() -> ForensicError {
    ForensicError::new(
        LedgerCode::ArtifactRetentionClockFailed.code(),
        ForensicsLocation::ListFrames.location(),
        "the clock or the local offset is unavailable",
    )
}

#[cfg(test)]
mod tests;
