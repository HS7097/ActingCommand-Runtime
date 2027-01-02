// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl install update plan|apply` and `rollback plan|apply` (Workflow #421 INST-1;
//! `contracts/install-cli.md`, "Update and rollback", "The rollback gate"). Apply takes the
//! writer lock, recomputes the plan under it (a different `plan_id` refuses `plan_changed`),
//! evaluates a rollback's gate again, reads S0, then journals its steps: the ledger verification
//! when the `ledger` ranges differ, each changed file staged as `<dst>.new-<ms>.part`, swapped
//! (`tools\` first, a replaced file kept as `<dst>.old-<ms>`; since 0.12.205 a build manifest and the
//! configuration stay at their path the whole time, [`swap_step`]), every manifest file verified in
//! place, and the state recorded. Unchanged files are never touched; nothing is deleted but by
//! the `prune` step that ends an update that succeeded (#503 INST-KEEP, `super::keep`).
//!
//! The rollback gate's open-time part (INST-1b-F, #421 deploy design §4 and §8 S1) judges the
//! target build's own last ledger open on this root: the start logs are attributed to builds by
//! the operation journals (the build live on the root when each start began), and the open's
//! time is the sum of all eight phases its `ledger_opened` daemon line reports, unscaled. Without
//! a start of the target the newest open of any build is judged, with the caveat
//! `open_time_from_other_build`.
//!
//! INST-1b-F fix round 1 (review S1): S0 is a bounded head read (F2); the gate passes only toward
//! the build the live one replaced (F3); the target's newest start decides the open-time part
//! (F8); the reader part names the first refused sequence as precisely as the reader allows
//! (F11); every child runs within its deadline (F4), and a ledger verification left running
//! keeps the operation for `resume` or `undo`.

use super::files;
use super::host::Host;
use super::journal::{self, Opening, Operation, PlannedStep, Previous, S0, StepKind, StepState};
use super::lock::WriterLock;
use super::manifest::{self, Half};
use super::plan::{self, Action, Loaded, PlanInputs, PlanKind, Planned, Refused};
use super::programs::{self, Deadline, PageRefused};
use super::state::{self, KindLocation, LiveBuild, OperationKind, Paths};
use super::{Answer, Face, Flags};
use crate::codes::{
    ActingctlCode, InstallCaveat, InstallLocation, InstallRefusal, RollbackGatePart,
};
use actingcommand_contract::codes::SanitizationCode;
use actingcommand_contract::outcome::{CauseRelation, Outcome, OutcomeEnvelope};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// How much of a start log the open-time part reads, from its beginning: the open is among a
/// start's first lines.
const LOG_HEAD_BYTES: u64 = 4 * 1024 * 1024;
/// The configuration member of the target's open deadline.
const OPEN_TIMEOUT: &str = "ledger_observer.open_timeout_ms";
/// The daemon line of a start log.
const DAEMON_LINE: &str = "OUTCOME actingd: ";
/// The phases of a ledger open as its daemon line reports them: the four of a complete read,
/// then (since LN-8) the four of the writer open. A build before LN-8 reports only the first
/// four; a phase a line does not report counts 0.
const OPEN_PHASES: [&str; 8] = [
    "sql_read_ms",
    "verify_ms",
    "material_ms",
    "restore_ms",
    "meta_ms",
    "tail_ms",
    "index_ms",
    "import_ms",
];
/// How many of the first phases every open line carries (since #378 A6a): how a line is known
/// to report an open, by its values rather than by the spelling of its code.
const OPEN_LINE_PHASES: usize = 4;
/// A start log's name: `actingd-<ms>.log`, `<ms>` the Unix milliseconds of the start.
const START_LOG_PREFIX: &str = "actingd-";
const START_LOG_SUFFIX: &str = ".log";

fn kind_flag(kind: PlanKind) -> &'static str {
    match kind {
        PlanKind::Update => "--build",
        PlanKind::Rollback => "--to",
    }
}

/// `update plan` / `rollback plan`. Workflow #434 LAB-3: with the rescue module's face a one-way
/// ledger edge passes without `--accept-ledger-one-way` (contracts/lab-two-entries.md §5).
pub(crate) fn plan_command(
    words: &[&str],
    host: &dyn Host,
    kind: PlanKind,
    face: Face,
) -> Result<Answer, Outcome> {
    let flags = Flags::parse(
        words,
        &["--root", kind_flag(kind)],
        &["--preview", "--accept-ledger-one-way"],
    )?;
    let paths = super::resolve_root(&flags)?;
    let inputs = PlanInputs {
        kind,
        commit: flags.required(kind_flag(kind))?.to_ascii_lowercase(),
        accept_ledger_one_way: face.rescue() || flags.switch("--accept-ledger-one-way"),
        preview: flags.switch("--preview"),
        operation: kind.location(false),
    };
    let planned = match plan::plan(host, &paths, inputs) {
        Ok(planned) => planned,
        Err(refused) => return Ok(refused.into_answer()),
    };
    // #503 INST-DISK: the plan of an apply that stops the Runtime judges the state disk as that
    // apply does, before the rollback gate.
    if let Some(refusal) = state_disk_refusal(host, &paths, &planned) {
        return planned.answer(refusal);
    }
    if kind == PlanKind::Rollback {
        let gate = gate(host, &paths, &planned);
        let outcome = match gate.refusal(&planned) {
            Some(refusal) => refusal,
            None => gate.with_notes(plan::planned_outcome(&planned)),
        };
        return planned.answer(outcome)?.with("gate", &gate.rows);
    }
    planned.answer(plan::planned_outcome(&planned))
}

/// #503 INST-DISK (`contracts/install-cli.md`, "The state disk before a restart"): the state disk
/// of a plan whose apply stops the Runtime and starts it again (`--preview`, which apply's `--stop`
/// sets), held to the soft line (`super::state_disk::refuse_low`) by `update plan` and `rollback
/// plan` as by their apply, so that the plan says what the apply would. A plan that changes nothing
/// (the target is live and no file changes) reads nothing: its apply answers `unchanged` and stops
/// nothing. `None` when nothing refuses.
fn state_disk_refusal(host: &dyn Host, paths: &Paths, planned: &Planned) -> Option<Outcome> {
    let unchanged =
        planned.changes().next().is_none() && planned.live.commit == planned.target.commit;
    if !planned.inputs.preview || unchanged {
        return None;
    }
    super::state_disk::refuse_low(
        host,
        &planned.config,
        &paths.config(),
        &planned.state_root,
        planned.inputs.operation,
    )
    .err()
}

/// One part of the rollback gate as the result lists it.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct GateRow {
    part: &'static str,
    result: &'static str,
    values: Value,
}

/// The rollback gate's evaluation.
pub(crate) struct Gate {
    pub(crate) rows: Vec<GateRow>,
    failed: Vec<RollbackGatePart>,
    /// The first page the target's reader refused or gave no usable answer for.
    unreadable: Option<PageRefused>,
    /// The target's check-config refusal, when it refused the configuration.
    config_refusal: Option<Outcome>,
    /// What the evaluation noted (`open_time_from_other_build`), `note` links of its result.
    notes: Vec<Outcome>,
}

impl Gate {
    fn part(&mut self, part: RollbackGatePart, passes: bool, values: Value) {
        self.rows.push(GateRow {
            part: part.as_str(),
            result: if passes { "pass" } else { "fail" },
            values,
        });
        if !passes {
            self.failed.push(part);
        }
    }

    /// `outcome` with the gate's caveats as `note` links.
    pub(crate) fn with_notes(&self, outcome: Outcome) -> Outcome {
        plan::with_notes(outcome, &self.notes)
    }

    /// The gate's refusal, `None` when every part passes: `rollback_gate_failed` of the plan's
    /// command with every failed part (`rollback_gate_parts`); when the target's reader refused a
    /// page, `ledger_sequence` (the first sequence it refuses) and the reader's failure (a read
    /// left running at its deadline as `pid` and `config_key`); the target's check-config refusal
    /// as a link; and the plan's and the gate's caveats as `note` links.
    pub(crate) fn refusal(&self, planned: &Planned) -> Option<Outcome> {
        if self.failed.is_empty() {
            return None;
        }
        let refusal = super::refusal(planned.inputs.operation, InstallRefusal::RollbackGateFailed)
            .rollback_gate_parts(self.failed.iter().copied())
            .commit_sha(planned.target.commit.clone());
        let refusal = match &self.unreadable {
            Some(page) => {
                let refusal = match page.sequence {
                    Some(sequence) => refusal.ledger_sequence(sequence),
                    None => refusal,
                };
                page.clone().onto(refusal)
            }
            None => refusal,
        };
        let refusal = match &self.config_refusal {
            Some(config) => refusal.joined(CauseRelation::CausedBy, config.clone()),
            None => refusal,
        };
        Some(self.with_notes(plan::with_notes(refusal, &planned.warnings)))
    }
}

/// The operation that installed the live build: the S0 it recorded and the build it replaced.
/// Nothing when no journalled operation installed it (an adopted root).
fn live_operation(
    paths: &Paths,
    planned: &Planned,
    host: &dyn Host,
) -> (Option<u64>, Option<String>) {
    let Some(operation_id) = planned
        .state
        .live
        .as_ref()
        .and_then(|live| live.operation_id.as_ref())
    else {
        return (None, None);
    };
    match Operation::load(host, paths, operation_id, planned.inputs.operation) {
        Ok(operation) => {
            let journal = operation.journal();
            (
                journal.s0.as_ref().and_then(|s0| s0.head),
                journal.previous.live.clone(),
            )
        }
        Err(_) => (None, None),
    }
}

/// When each build became the root's live build, as the operation journals record it, oldest
/// first: from `.0` (Unix milliseconds) on, the build `.1` was live. An adopt records the build
/// it found live; an update or rollback the build live when it began, its target once it ended
/// with the state recorded, and the previous build again once an undo of it ended. Before the
/// first journalled operation the journals say nothing.
pub(crate) fn live_changes(
    host: &dyn Host,
    paths: &Paths,
    operation: InstallLocation,
) -> Vec<(u64, String)> {
    let mut changes = Vec::new();
    for id in journal::operation_ids(paths).unwrap_or_default() {
        let Ok(loaded) = Operation::load(host, paths, &id, operation) else {
            continue;
        };
        let started = loaded.ms();
        let journal = loaded.journal();
        let recorded = journal.steps.iter().any(|step| {
            step.kind == StepKind::RecordState
                && matches!(step.state, StepState::Done | StepState::Undone)
        });
        match journal.kind {
            OperationKind::Adopt => {
                let commit = journal
                    .steps
                    .first()
                    .and_then(|step| step.intent.get("commit"))
                    .and_then(Value::as_str);
                if recorded && let Some(commit) = commit {
                    changes.push((started, commit.to_owned()));
                }
            }
            OperationKind::Update | OperationKind::Rollback => {
                if let Some(previous) = &journal.previous.live {
                    changes.push((started, previous.clone()));
                }
                // Workflow #421 INST-2: each start the operation made names the build it
                // started, from its spawn on; an automatic rollback makes the previous build
                // live again once it reversed the files, and the target was then never live at
                // the operation's end.
                for step in journal
                    .steps
                    .iter()
                    .filter(|step| step.kind == StepKind::Start)
                {
                    if let Some(evidence) = &step.evidence
                        && let Some(at) = evidence.get("at_unix_ms").and_then(Value::as_u64)
                        && let Some(commit) = evidence.get("commit").and_then(Value::as_str)
                        && at > 0
                    {
                        changes.push((at, commit.to_owned()));
                    }
                }
                let reversed = journal
                    .rollback
                    .as_ref()
                    .and_then(|rollback| rollback.reversed_at_unix_ms);
                let target = journal.inputs.get("commit").and_then(Value::as_str);
                if recorded
                    && reversed.is_none()
                    && let Some(target) = target
                    && let Some(finished) = journal.finished_at_unix_ms
                {
                    changes.push((finished, target.to_owned()));
                }
                if let Some(reversed) = reversed
                    && let Some(previous) = &journal.previous.live
                {
                    changes.push((reversed, previous.clone()));
                }
                if let Some(undo) = &journal.undo
                    && let Some(undone) = undo.finished_at_unix_ms
                    && let Some(previous) = &journal.previous.live
                {
                    changes.push((undone, previous.clone()));
                }
            }
            // Workflow #453 S4: the rescue module's `new` makes its build the root's first live
            // build, from its start on, once it recorded the state (as an adopt does).
            OperationKind::New => {
                let commit = journal.inputs.get("commit").and_then(Value::as_str);
                if recorded && let Some(commit) = commit {
                    changes.push((started, commit.to_owned()));
                }
            }
            // Workflow #434 LAB-3: `config replace` and `place` change no build.
            OperationKind::ReleaseStage
            | OperationKind::Stop
            | OperationKind::Start
            | OperationKind::ReleaseHold
            | OperationKind::ConfigReplace
            | OperationKind::PackPlace
            // Workflow #453 S9: nor does `vision place`; External runners L3: nor a host's placement.
            | OperationKind::VisionPlace
            | OperationKind::RunnerHostPlace => {}
        }
    }
    changes.sort_by_key(|(since, _)| *since);
    changes
}

/// The build live at `at_unix_ms` by `changes` (the latest change at or before it).
fn live_at(changes: &[(u64, String)], at_unix_ms: u64) -> Option<&str> {
    changes
        .iter()
        .rev()
        .find(|(since, _)| *since <= at_unix_ms)
        .map(|(_, commit)| commit.as_str())
}

/// One start log: its path and when its start began.
struct StartLog {
    path: PathBuf,
    at_unix_ms: u64,
}

/// Every start log (`actingd-<ms>.log`) in the folders a start of `root` logs to, the newest
/// first: when its start began is the `<ms>` of its name, else its modified time. A folder that
/// cannot be listed holds no log the part can use.
fn start_logs(host: &dyn Host, root: &Path) -> Vec<StartLog> {
    let mut logs = Vec::new();
    for directory in host.log_dirs(root) {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let Some(stem) = name
                .strip_prefix(START_LOG_PREFIX)
                .and_then(|rest| rest.strip_suffix(START_LOG_SUFFIX))
            else {
                continue;
            };
            // WD-MT (Workflow #421): the modified time is the file's own, not its directory
            // entry's, which NTFS can leave stale while another process holds the log open.
            let at_unix_ms = stem.parse::<u64>().ok().or_else(|| {
                fs::metadata(entry.path())
                    .and_then(|metadata| metadata.modified())
                    .ok()
                    .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
                    .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
            });
            if let Some(at_unix_ms) = at_unix_ms {
                logs.push(StartLog {
                    path: entry.path(),
                    at_unix_ms,
                });
            }
        }
    }
    logs.sort_by_key(|log| std::cmp::Reverse(log.at_unix_ms));
    logs
}

/// The ledger open a start log reports: the sum of the phases of its first daemon line, within
/// the log's first `LOG_HEAD_BYTES`, whose top carries the phases of an open; `None` when it
/// reports none (a start refused before its open, or a log that cannot be read).
fn open_of(path: &Path) -> Option<u64> {
    let file = fs::File::open(path).ok()?;
    let mut reader = BufReader::new(file.take(LOG_HEAD_BYTES));
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match reader.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => return None,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&bytes);
        let Some(envelope) = line.trim().strip_prefix(DAEMON_LINE) else {
            continue;
        };
        let Ok(envelope) = serde_json::from_str::<OutcomeEnvelope>(envelope) else {
            continue;
        };
        let outcome = envelope.into_outcome();
        let phases = OPEN_PHASES
            .iter()
            .map(|key| outcome.value(key).and_then(Value::as_u64))
            .collect::<Vec<_>>();
        if phases[..OPEN_LINE_PHASES].iter().all(Option::is_some) {
            return Some(phases.into_iter().flatten().fold(0, u64::saturating_add));
        }
    }
}

/// The rollback gate (`contracts/install-cli.md`, "The rollback gate"): the interface edges, the
/// target's own reader over the ledger after S0, the target's own last open within its deadline
/// minus the margin, and the live configuration passing the target's check-config. Workflow #515
/// CONFIG-PREFLIGHT: and, toward a target that records every instance's configuration rows as one
/// fact, those rows with the ones the running Runtime's instructions add within that fact's bound
/// ([`MergedRows`]).
pub(crate) fn gate(host: &dyn Host, paths: &Paths, planned: &Planned) -> Gate {
    let mut gate = Gate {
        rows: Vec::new(),
        failed: Vec::new(),
        unreadable: None,
        config_refusal: None,
        notes: Vec::new(),
    };
    let operation = planned.inputs.operation;
    let target = planned.target.commit.as_str();
    // 1. The interface edges (the check-config edge is part 4).
    let edges_pass = planned
        .edges
        .iter()
        .filter(|edge| edge.check != "next_check_config")
        .all(|edge| edge.result != plan::EdgeResult::Fail);
    gate.part(RollbackGatePart::InterfaceEdges, edges_pass, Value::Null);
    // 2. The target's own reader reads every page after S0. S0 covers the records written since
    // the live build was installed, so the part passes only toward the build it replaced
    // (review S1 F3); any other target fails, `previous` naming the one it may pass for.
    let target_tools = paths.build(target).join(Half::Tools.dir());
    let (s0, previous) = live_operation(paths, planned, host);
    match s0.filter(|_| previous.as_deref() == Some(target)) {
        None => gate.part(
            RollbackGatePart::LedgerReadability,
            false,
            json!({"s0": Value::Null, "previous": previous}),
        ),
        Some(s0) => match programs::read_pages(
            host,
            &target_tools,
            &planned.state_root,
            s0,
            Deadline::ledger_read(&planned.settings),
        ) {
            Ok(head) => gate.part(
                RollbackGatePart::LedgerReadability,
                true,
                json!({"s0": s0, "head": head, "previous": previous}),
            ),
            Err(refused) => {
                gate.part(
                    RollbackGatePart::LedgerReadability,
                    false,
                    json!({
                        "s0": s0,
                        "previous": previous,
                        "page_after": refused.after,
                        "first_refused": refused.sequence,
                    }),
                );
                gate.unreadable = Some(refused);
            }
        },
    }
    // 3. The target build's own last open on this root, all eight phases, within the target's
    // deadline minus the margin; without one, the newest open of another build, noted.
    let deadline = actingcommand_runtime_config::member(&planned.config, OPEN_TIMEOUT)
        .and_then(Value::as_u64)
        .or_else(|| {
            actingcommand_runtime_config::member(
                &plan::defaults_of(&paths.build(target)),
                OPEN_TIMEOUT,
            )
            .and_then(Value::as_u64)
        });
    let margin = planned.settings.rollback_open_margin_ms;
    let changes = live_changes(host, paths, operation);
    let logs = start_logs(host, &paths.root);
    // The target's newest start decides (review S1 F8): one whose open failed (its log holds no
    // open line: a budget exit, a stall) fails the part; an older open is not judged instead.
    // Without a start of the target, the newest open of any build is judged, noted.
    let (log, estimate, from_target) = match logs
        .iter()
        .find(|log| live_at(&changes, log.at_unix_ms) == Some(target))
    {
        Some(own) => (Some(own.path.clone()), open_of(&own.path), true),
        None => match logs
            .iter()
            .find_map(|log| open_of(&log.path).map(|sum| (log.path.clone(), sum)))
        {
            Some((other, sum)) => (Some(other), Some(sum), false),
            None => (None, None, false),
        },
    };
    if let Some(log) = &log
        && !from_target
    {
        gate.notes.push(
            super::caveat(operation, InstallCaveat::OpenTimeFromOtherBuild)
                .commit_sha(target.to_owned())
                .path(log),
        );
    }
    let open_passes = matches!((deadline, estimate), (Some(deadline), Some(estimate))
        if estimate.saturating_add(margin) <= deadline);
    gate.part(
        RollbackGatePart::OpenTime,
        open_passes,
        json!({
            "deadline_ms": deadline,
            "margin_ms": margin,
            "estimate_ms": estimate,
            "log": log.as_deref().map(files::plain),
            "from_target_build": log.as_ref().map(|_| from_target),
        }),
    );
    // 4. The live configuration passes the target's check-config (without `--install-root` for
    // a target that does not take it, judged by its outcome's category: review S1 F1). Workflow
    // #515 CONFIG-PREFLIGHT: and a target that records every instance's configuration rows as one
    // fact holds them there, with those the running Runtime's instructions add at its restore.
    let passes = planned.target_check.passed();
    let rows = merged_rows(host, paths, planned);
    let rows_fit = rows.as_ref().is_none_or(MergedRows::fit);
    if !passes {
        gate.config_refusal = Some(planned.target_check.received.clone());
    } else if !rows_fit {
        // Fix round 1: the target's check-config as `plan` ran it, named when its report holds no
        // manifest.
        let program = paths
            .build(target)
            .join(Half::Runtime.dir())
            .join(programs::DAEMON);
        gate.config_refusal = rows.as_ref().map(|rows| rows.refusal(&program));
    }
    gate.part(
        RollbackGatePart::Config,
        passes && rows_fit,
        json!({
            "check_config": planned.target_check.summary,
            "install_root": planned.target_check.install_root,
            "instance_rows": rows.as_ref().map(MergedRows::value),
        }),
    );
    gate
}

/// Workflow #515 CONFIG-PREFLIGHT (`contracts/install-cli.md`, "The rollback gate", part 4): the
/// first `runtime-client` revision whose Runtime records each instance's configuration rows as a
/// fact of its own (`config.parameters.instance.<instance id>`). A build whose range ends below it
/// records every instance's rows together as the one fact [`MERGED_INSTANCE_FACT_KEY`], and a start
/// of it whose rows there pass a record list's bound fails at its configuration stage.
const OWN_INSTANCE_FACTS_REVISION: u64 = 29;
/// The interface whose revision says so.
const RUNTIME_CLIENT: &str = "runtime-client";
/// The one fact of every instance's configuration rows of a build before
/// [`OWN_INSTANCE_FACTS_REVISION`].
const MERGED_INSTANCE_FACT_KEY: &str = "config.parameters.instance";

/// Workflow #515 CONFIG-PREFLIGHT: the rows of [`MERGED_INSTANCE_FACT_KEY`] a start of the target
/// would record: `file`, the per-instance rows of the live configuration as the target's
/// check-config renders them (its report's `config_manifest`; `None` when the report carries
/// none), and `restored`, the rows the running Runtime's instructions add when the target restores
/// them: each instruction in effect on a per-instance key of an instance the configuration has
/// that the file layer has no row of (a key whose default is none that the file does not write;
/// `None` when no Runtime answered the read of its instructions).
struct MergedRows {
    file: Option<usize>,
    restored: Option<usize>,
}

impl MergedRows {
    /// The rows together; `None` when the file layer's are unknown.
    fn count(&self) -> Option<usize> {
        self.file
            .map(|file| file.saturating_add(self.restored.unwrap_or(0)))
    }

    /// Whether they are known and within a record list's bound.
    fn fit(&self) -> bool {
        self.count()
            .is_some_and(|count| count <= actingcommand_contract::MAX_RUNTIME_FACT_RECORD_ROWS)
    }

    /// The gate row's member `instance_rows`.
    fn value(&self) -> Value {
        json!({
            "count": self.count(),
            "limit_count": actingcommand_contract::MAX_RUNTIME_FACT_RECORD_ROWS,
            "file": self.file,
            "restored": self.restored,
        })
    }

    /// The gate's cause when they do not fit: the refusal a start of the target would meet, the
    /// record's code with its key and its rows against the bound, as the Runtime's own refusal of
    /// it names them. Fix round 1: when the rows are unknown (the row's `file` is `null`: the
    /// target's check-config report holds no manifest), `check_config_failed` naming that
    /// check-config's program (`program`), as the installer names a check-config whose report it
    /// cannot use, never the bound.
    fn refusal(&self, program: &Path) -> Outcome {
        match self.count() {
            Some(count) => Outcome::new(SanitizationCode::RuntimeFactRecordListTooLarge)
                .fact_key(MERGED_INSTANCE_FACT_KEY)
                .count(count)
                .limit_count(actingcommand_contract::MAX_RUNTIME_FACT_RECORD_ROWS),
            None => Outcome::new(ActingctlCode::CheckConfigFailed).path(program),
        }
    }
}

/// Workflow #515 CONFIG-PREFLIGHT: [`MergedRows`] of the rollback `planned` toward a target whose
/// `runtime-client` range ends below [`OWN_INSTANCE_FACTS_REVISION`]; `None` toward any other
/// target, whose start records each instance's rows apart. The instructions are those in effect in
/// the Runtime of the root, read once.
fn merged_rows(host: &dyn Host, paths: &Paths, planned: &Planned) -> Option<MergedRows> {
    let merges = planned
        .target
        .speaks()
        .and_then(|speaks| speaks.get(RUNTIME_CLIENT).copied())
        .is_some_and(|range| range[1] < OWN_INSTANCE_FACTS_REVISION);
    if !merges {
        return None;
    }
    let Some(parameters) = planned.target_check.report["config_manifest"]["parameters"].as_array()
    else {
        return Some(MergedRows {
            file: None,
            restored: None,
        });
    };
    let keys = parameters
        .iter()
        .filter_map(|row| row["key"].as_str())
        .filter(|key| instance_of(key).is_some())
        .collect::<BTreeSet<_>>();
    let instances = keys
        .iter()
        .copied()
        .filter_map(instance_of)
        .collect::<BTreeSet<_>>();
    let restored = host
        .runtime()
        .config(&planned.state_root, &paths.root)
        .ok()
        .map(|seen| {
            seen.instructions
                .iter()
                .map(|(key, _)| key.as_str())
                .filter(|key| {
                    !keys.contains(key)
                        && instance_of(key).is_some_and(|instance| instances.contains(instance))
                })
                .count()
        });
    Some(MergedRows {
        file: Some(keys.len()),
        restored,
    })
}

/// The instance id a per-instance configuration key `instance.<instance id>.<member>` names;
/// `None` for any other key.
fn instance_of(key: &str) -> Option<&str> {
    key.strip_prefix(actingcommand_contract::CONFIG_INSTANCE_SECTION)?
        .strip_prefix('.')?
        .split_once('.')
        .map(|(instance, _)| instance)
        .filter(|instance| !instance.is_empty())
}

/// A step's intent: the file, its part, the kept build's source and the wanted SHA-256.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StageIntent {
    dst: String,
    part: String,
    source: String,
    sha256: String,
}

/// A swap's intent: the file, its part, where a replaced file goes, and both SHA-256 values.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SwapIntent {
    pub(crate) dst: String,
    pub(crate) part: String,
    pub(crate) old: Option<String>,
    pub(crate) old_sha256: Option<String>,
    pub(crate) sha256: String,
}

pub(crate) fn update_steps(planned: &Planned, ms: u64) -> Vec<PlannedStep> {
    let commit = &planned.target.commit;
    let whole = json!({"commit": commit});
    let mut steps = Vec::new();
    if planned.ledger_verify {
        steps.push((
            StepKind::LedgerVerify,
            format!("install/builds/{commit}/runtime/{}", programs::DAEMON),
            whole.clone(),
        ));
    }
    for file in planned.changes() {
        let part = format!("{}.new-{ms}.part", file.path);
        steps.push((
            StepKind::StageFile,
            part.clone(),
            json!({
                "dst": file.path,
                "part": part,
                "source": format!("install/builds/{commit}/{}", file.path),
                "sha256": file.sha256,
            }),
        ));
    }
    for file in planned.changes() {
        let replaced = file.action == Action::Replace;
        steps.push((
            StepKind::SwapFile,
            file.path.clone(),
            json!({
                "dst": file.path,
                "part": format!("{}.new-{ms}.part", file.path),
                "old": replaced.then(|| format!("{}.old-{ms}", file.path)),
                "old_sha256": if replaced { file.live_sha256.clone() } else { None },
                "sha256": file.sha256,
            }),
        ));
    }
    steps.push((StepKind::VerifyTree, "runtime".to_owned(), whole.clone()));
    steps.push((
        StepKind::RecordState,
        "install/state.json".to_owned(),
        whole,
    ));
    steps
}

/// `update apply` / `rollback apply`. Workflow #421 INST-2 adds the composite form `--stop --hold
/// <reason> [--known-pause ALIAS=REASON]... [--start] [--ack-guard <id>]... [--detach]`
/// (`super::deploy`): the plan is made while the Runtime runs, the Runtime is held and stopped
/// first, and with `--start` started and checked after the update's steps. Workflow #434 LAB-3:
/// with the rescue module's face the journal records the initiator, a one-way ledger edge passes
/// and is journalled `one_way`, and the guards report (`super::deploy`).
pub(crate) fn apply_command(
    words: &[&str],
    host: &dyn Host,
    kind: PlanKind,
    face: Face,
) -> Result<Answer, Outcome> {
    let operation = kind.location(true);
    let flags = Flags::parse_lists(
        words,
        &["--root", kind_flag(kind), "--plan", "--hold"],
        &["--known-pause", "--ack-guard"],
        &["--accept-ledger-one-way", "--stop", "--start", "--detach"],
    )?;
    let paths = super::resolve_root(&flags)?;
    let given = flags.required("--plan")?.to_owned();
    let hold = super::hold::parse_hold(&flags)?;
    let stop = flags.switch("--stop");
    let start = flags.switch("--start");
    let acks = super::guards::parse_acks(&flags.list("--ack-guard"))?;
    if stop && hold.is_none() {
        return Err(flags
            .required("--hold")
            .err()
            .unwrap_or_else(|| super::unusable("--stop")));
    }
    if !stop {
        for (flag, given) in [
            ("--hold", hold.is_some()),
            ("--start", start),
            ("--ack-guard", !acks.is_empty()),
            ("--detach", flags.switch("--detach")),
        ] {
            if given {
                return Err(super::unusable(flag));
            }
        }
    }
    let inputs = PlanInputs {
        kind,
        commit: flags.required(kind_flag(kind))?.to_ascii_lowercase(),
        accept_ledger_one_way: face.rescue() || flags.switch("--accept-ledger-one-way"),
        // INST-2: with `--stop` the plan is made while the Runtime runs; it stops first.
        preview: stop,
        operation,
    };
    if flags.switch("--detach") {
        // The cheap refusals before detaching (review S2 L3): an unfinished operation, and a
        // configuration or install section that cannot be read, answer here, not only in the
        // detached log.
        journal::refuse_unfinished(operation, &paths)?;
        let loaded = plan::load(&paths, operation)?;
        // #503 INST-DISK: and a state disk below the soft line (`--detach` is `--stop`'s): the
        // detached run judges it again in its plan.
        super::state_disk::refuse_low(
            host,
            &loaded.config,
            &paths.config(),
            &loaded.state_root,
            operation,
        )?;
        return super::deploy::detach(host, &paths, words, operation);
    }
    journal::refuse_unfinished(operation, &paths)?;
    let loaded = plan::load(&paths, operation)?;
    let _lock = WriterLock::take(&paths, loaded.settings.lock_wait_ms, operation)?;
    journal::refuse_unfinished(operation, &paths)?;
    let planned = match plan::plan(host, &paths, inputs) {
        Ok(planned) => planned,
        Err(Refused::Outcome(outcome)) => return Err(outcome),
        Err(Refused::Answer(answer)) => return Ok(answer),
    };
    if planned.id != given {
        return Err(super::refusal(operation, InstallRefusal::PlanChanged).plan_id(given));
    }
    if planned.changes().next().is_none() && planned.live.commit == planned.target.commit {
        return Answer::new(
            super::done(operation)
                .commit_sha(planned.target.commit.clone())
                .installation_changed(false),
        )
        .with("commit", planned.target.commit.as_str())?
        .with("unchanged", true);
    }
    // #503 INST-DISK: with `--stop`, the state disk under the writer lock, before the rollback gate,
    // the hold's reads and any pause, close or file step.
    if let Some(refusal) = state_disk_refusal(host, &paths, &planned) {
        return planned.answer(refusal);
    }
    let mut notes = planned.warnings.clone();
    if kind == PlanKind::Rollback {
        // The gate again, under the writer lock, immediately before the first change.
        let gate = gate(host, &paths, &planned);
        if let Some(refusal) = gate.refusal(&planned) {
            return planned.answer(refusal)?.with("gate", &gate.rows);
        }
        notes.extend(gate.notes.iter().cloned());
    }
    let opened = match &hold {
        Some(hold) => match super::deploy::open_composite(
            host, &paths, &loaded, &planned, hold, start, &acks, face,
        )? {
            Ok(opened) => opened,
            Err(answer) => return Ok(answer),
        },
        None => {
            // S0: the ledger head before the first change, read with the live build's reader
            // by its bounded head read (review S1 F2), within its deadline.
            let head = programs::ledger_head(
                host,
                &paths.root.join(Half::Tools.dir()),
                &planned.state_root,
                Deadline::ledger_read(&planned.settings),
            )
            .map_err(|failure| {
                failure.onto(
                    super::refusal(operation, InstallRefusal::LedgerHeadUnreadable)
                        .path(&planned.state_root),
                )
            })?;
            let opening = Opening {
                kind: match kind {
                    PlanKind::Update => OperationKind::Update,
                    PlanKind::Rollback => OperationKind::Rollback,
                },
                initiator: face.initiator(),
                one_way: face.rescue() && planned.one_way(),
                inputs: json!({
                    "commit": planned.target.commit,
                    "accept_ledger_one_way": planned.inputs.accept_ledger_one_way,
                }),
                plan_id: Some(planned.id.clone()),
                plan: Some(planned.document.clone()),
                // Workflow #434 LAB-3: the rescue module takes no acknowledgment (§5).
                acknowledged: if planned.inputs.accept_ledger_one_way && !face.rescue() {
                    vec!["accept_ledger_one_way".to_owned()]
                } else {
                    Vec::new()
                },
                s0: Some(S0 {
                    head: Some(head),
                    epoch: None,
                    pauses: None,
                    instructions: None,
                }),
                previous: Previous {
                    live: Some(planned.live.commit.clone()),
                    state: Some(planned.state.clone()),
                },
            };
            Operation::open(host, &paths, opening, |ms| update_steps(&planned, ms))?
        }
    };
    let answer = run(opened, &loaded, Entered::Opened)?;
    let renamed = &planned.running.renamed;
    if !renamed.is_empty() {
        notes.push(
            super::caveat(operation, InstallCaveat::McpClientsOnPreviousBuild).count(renamed.len()),
        );
    }
    let answer = Answer {
        outcome: plan::with_notes(answer.outcome, &notes),
        ..answer
    };
    answer
        .with("running_renamed", renamed)?
        .with("extra", &planned.extra)
}

/// Continues an unfinished update, rollback, stop, start or release of a hold; the writer lock
/// is taken for every kind that changes program files or starts the Runtime. Workflow #453 S6
/// fix 1: a placement begun while no Runtime ran goes on only while the Runtime is still stopped,
/// by the rule the placement applied, judged under the writer lock before any step runs. Workflow
/// #453 S3 fix 1: so does a `config_replace` begun while no Runtime answered (no hold, no S0).
/// Workflow #453 S9: so does a `vision place`, which always began with the Runtime stopped.
pub(crate) fn resume(mut operation: Operation<'_>) -> Result<Answer, Outcome> {
    let loaded = plan::load(operation.paths(), InstallLocation::Resume)
        .map_err(|cause| operation.interrupted(cause))?;
    let _lock = if matches!(
        operation.journal().kind,
        OperationKind::Stop | OperationKind::ReleaseHold
    ) {
        None
    } else {
        Some(
            WriterLock::take(
                operation.paths(),
                loaded.settings.lock_wait_ms,
                InstallLocation::Resume,
            )
            .map_err(|cause| operation.interrupted(cause))?,
        )
    };
    let _binding_writer = super::config_swap::resume_binding_writer(
        &operation,
        &loaded.state_root,
        InstallLocation::Resume,
    )
    .map_err(|cause| operation.interrupted(cause))?;
    let cold = match operation.journal().kind {
        OperationKind::PackPlace => super::place::is_cold(&operation),
        OperationKind::ConfigReplace => super::config_swap::is_cold(&operation),
        OperationKind::VisionPlace => true,
        _ => false,
    };
    if cold {
        super::launch::refuse_running(
            operation.host(),
            operation.paths(),
            &loaded.state_root,
            InstallLocation::Resume,
        )?;
    }
    super::config_swap::fixed_bindings(operation.journal(), &loaded.state_root)
        .map_err(|cause| operation.interrupted(cause))?;
    // A device move may have stopped before either swap. Settle it under the writer lock
    // before running even a stage step: no forward progress on an unconfirmed offline move.
    if super::instance_change::moves_device(operation.journal()) {
        // Another resume or undo could have won the lock while this caller waited.
        operation = Operation::load(
            operation.host(),
            operation.paths(),
            operation.id(),
            InstallLocation::Resume,
        )?;
        if operation.ended() || operation.journal().undo.is_some() {
            return Err(super::unusable("--operation"));
        }
        match state::read_current(operation.paths()) {
            state::CurrentState::Unfinished(current) if current.operation_id == operation.id() => {}
            state::CurrentState::Unreadable(cause) => {
                return Err(journal::state_invalid(
                    InstallLocation::Resume,
                    operation.paths().current(),
                    Some(cause),
                ));
            }
            _ => return Err(super::unusable("--operation")),
        }
        match super::instance_change::resume_device(&mut operation, &loaded) {
            Ok(Some(answer)) => {
                let notes =
                    plan::retired_caveats(operation.journal().kind.location(), &loaded.settings);
                return super::deploy::end(
                    operation,
                    answer.outcome,
                    answer.members,
                    notes,
                    &loaded,
                );
            }
            Err(cause) => {
                let members = super::instance_change::device_wait_members(&operation, &cause);
                return Ok(stays(&operation, cause, members, &[]));
            }
            Ok(None) => {}
        }
    }
    run(operation, &loaded, Entered::Continued)
}

/// Whether `path` holds `sha256`.
fn holds(path: &Path, sha256: &str) -> bool {
    files::sha256_file(path).is_ok_and(|(actual, _)| actual == sha256)
}

/// DEPLOY-READ (0.12.182; the coordinator's ruling of 12-20): how an operation came to [`run`],
/// as its caller says; never read from the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entered {
    /// `update apply` or `rollback apply` (plain, composite or detached) opened it just now, under
    /// the writer lock its plan was recomputed under, which verified the live tree and the target
    /// build whole: a file step its journal records as not started cannot be done already.
    Opened,
    /// Every other caller: `resume`, `stop`, `start`, `release-hold`, `vision place`, and the
    /// rescue module's configuration, instance and placement commands. Each step is looked at
    /// first, as the step table says.
    Continued,
}

/// Whether a `verify_tree` step comes after the step `n` of `journal`: it hashes every file the
/// target's manifests list, in place.
fn verify_tree_after(journal: &journal::Journal, n: usize) -> bool {
    journal
        .steps
        .iter()
        .skip(n)
        .any(|step| step.kind == StepKind::VerifyTree)
}

/// Whether `dst`, a program file a swap names relative to the root, is a half's manifest, which
/// `verify_tree` reads and checks but does not hash.
fn is_manifest(dst: &str) -> bool {
    dst.split_once('/').is_some_and(|(dir, name)| {
        name == manifest::MANIFEST_FILE
            && Half::TOOLS_FIRST.into_iter().any(|half| half.dir() == dir)
    })
}

/// The steps of an operation, each skipped when it is done (or reversed by an automatic
/// rollback) or its postcondition already holds; the steps an automatic rollback plans run
/// after the planned ones. The file steps are INST-1's; the hold, the close, the start, the
/// post-start checks, the release and the reversal are INST-2's (`super::deploy`). The children
/// run within the deadlines of the `install` section. DEPLOY-READ (0.12.182; the coordinator's
/// ruling of 12-20): of an operation `apply` opened just now (`entered`, [`Entered::Opened`]), a
/// `stage_file` or `swap_file` step its journal records as not started runs without the look
/// first, and such a swap of a listed file with a `verify_tree` step after it is not hashed again
/// once swapped in: its part was, and `verify_tree` hashes it in place.
pub(crate) fn run(
    mut operation: Operation<'_>,
    loaded: &Loaded,
    entered: Entered,
) -> Result<Answer, Outcome> {
    let settings = &loaded.settings;
    let paths = operation.paths().clone();
    let command = operation.journal().kind.location();
    let target = operation
        .journal()
        .inputs
        .get("commit")
        .and_then(Value::as_str)
        .map(str::to_owned);
    // A retired key the configuration names (decision 75, revision 18); an update or rollback
    // notes it with its plan.
    let mut notes = if operation.journal().plan.is_none() {
        plan::retired_caveats(command, settings)
    } else {
        Vec::new()
    };
    let (mut replaced, mut added) = (0_usize, 0_usize);
    let mut n = 1;
    loop {
        if n > operation.journal().steps.len() {
            // #503 INST-KEEP: an update whose every step is done, with no automatic rollback, ends
            // with its `prune` step, journalled here and not with the plan: an update refused,
            // interrupted or rolled back never reaches it.
            if !super::keep::due(operation.journal()) {
                break;
            }
            operation
                .append_steps(vec![super::keep::planned()])
                .map_err(|cause| operation.interrupted(cause))?;
        }
        let step = operation.journal().steps[n - 1].clone();
        if step.kind == StepKind::SwapFile {
            let intent: SwapIntent = operation
                .intent(n)
                .map_err(|cause| operation.interrupted(cause))?;
            if intent.old.is_some() {
                replaced += 1;
            } else {
                added += 1;
            }
        }
        if matches!(step.state, StepState::Done | StepState::Undone) {
            n += 1;
            continue;
        }
        // A binding that required no write is still one of the two inputs of a device move.
        // Drift must leave the hold and the operation in place, not hand a pause back.
        super::config_swap::fixed_bindings(operation.journal(), &loaded.state_root)
            .map_err(|cause| operation.interrupted(cause))?;
        // Workflow #513 hot slice 1: a `config_replace` whose candidate was composed from the live
        // configuration goes on only while that file is still there, looked at again before its close
        // and each file step until the configuration is swapped in, so that neither `op resume` nor a
        // long drain puts the candidate over another hand's change.
        if matches!(
            step.kind,
            StepKind::Close | StepKind::StageFile | StepKind::SwapFile
        ) && let Some(refusal) = super::config_swap::base_changed(&operation)
            .map_err(|cause| operation.interrupted(cause))?
        {
            let ended = super::config_swap::end_on_changed_base(
                &mut operation,
                &loaded.state_root,
                refusal,
                &mut notes,
            )
            .map_err(|cause| operation.interrupted(cause))?;
            return match ended {
                super::deploy::StepEnd::Stays(refusal, members) => {
                    Ok(stays(&operation, refusal, members, &notes))
                }
                super::deploy::StepEnd::Ends(refusal, members) => {
                    super::deploy::end(operation, refusal, members, notes, loaded)
                }
                // No step runs there, so none is done.
                super::deploy::StepEnd::Done(_) => Err(operation.interrupted(
                    journal::state_invalid(command, paths.journal(operation.id()), None),
                )),
            };
        }
        if matches!(
            step.kind,
            StepKind::Pause
                | StepKind::Close
                | StepKind::Start
                | StepKind::PostCheck
                | StepKind::ReleaseHold
                | StepKind::ReverseFiles
                | StepKind::PackItem
                | StepKind::VisionFile
                | StepKind::VisionConfig
                | StepKind::ApplyChange
                | StepKind::Prune
        ) {
            let ended = super::deploy::step(&mut operation, n, loaded, &mut notes)
                .map_err(|cause| operation.interrupted(cause))?;
            match ended {
                super::deploy::StepEnd::Done(evidence) => {
                    operation
                        .done(n, evidence)
                        .map_err(|cause| operation.interrupted(cause))?;
                }
                super::deploy::StepEnd::Ends(refusal, members) => {
                    return super::deploy::end(operation, refusal, members, notes, loaded);
                }
                super::deploy::StepEnd::Stays(refusal, members) => {
                    return Ok(stays(&operation, refusal, members, &notes));
                }
            }
            n += 1;
            continue;
        }
        let Some(target) = target.clone() else {
            return Err(operation.interrupted(journal::state_invalid(
                command,
                paths.journal(operation.id()),
                None,
            )));
        };
        // DEPLOY-READ (0.12.182; the coordinator's ruling of 12-20): a step of an operation
        // `apply` opened just now that its journal records as not started (`planned`); a step in
        // any other state, and every step of any other caller, is looked at first.
        let unstarted = entered == Entered::Opened && step.state == StepState::Planned;
        let mut evidence = None;
        match step.kind {
            StepKind::LedgerVerify => {
                operation
                    .start(n)
                    .map_err(|cause| operation.interrupted(cause))?;
                let config = paths.config();
                if let Err(failure) = programs::ledger_verify(
                    operation.host(),
                    &paths.build(&target).join(Half::Runtime.dir()),
                    &config,
                    Deadline::ledger_verify(settings),
                ) {
                    let timed_out = failure.timed_out();
                    let refusal = failure.onto(
                        super::refusal(command, InstallRefusal::LedgerVerifyFailed)
                            .commit_sha(target.clone()),
                    );
                    if timed_out {
                        // Left running at its deadline (review S1 F4): nothing has changed, and
                        // the operation stays unfinished for `resume` (which verifies again) or
                        // `undo`, so nothing starts the Runtime while the verification reads.
                        return Err(operation.interrupted(refusal));
                    }
                    // Nothing has changed yet: the operation ends refused (a fatal report of the
                    // verification tops the refusal by the fatal-link rule).
                    operation.finish(&refusal)?;
                    return Err(refusal);
                }
            }
            StepKind::StageFile => {
                let intent: StageIntent = operation
                    .intent(n)
                    .map_err(|cause| operation.interrupted(cause))?;
                let part = paths.step(&intent.part);
                let dst = paths.step(&intent.dst);
                if unstarted || (!holds(&part, &intent.sha256) && !holds(&dst, &intent.sha256)) {
                    operation
                        .start(n)
                        .map_err(|cause| operation.interrupted(cause))?;
                    files::copy_file(&paths.step(&intent.source), &part)
                        .map_err(|cause| operation.interrupted(cause))?;
                    if !holds(&part, &intent.sha256) {
                        return Err(operation.interrupted(
                            super::refusal(command, InstallRefusal::BuildInvalid)
                                .commit_sha(target.clone())
                                .path(paths.step(&intent.source)),
                        ));
                    }
                }
            }
            StepKind::SwapFile => {
                let intent: SwapIntent = operation
                    .intent(n)
                    .map_err(|cause| operation.interrupted(cause))?;
                let dst = paths.step(&intent.dst);
                if unstarted || !holds(&dst, &intent.sha256) {
                    if let Err(cause) =
                        super::instance_change::check_device_hold(&operation, loaded)
                    {
                        let members =
                            super::instance_change::device_wait_members(&operation, &cause);
                        return Ok(stays(&operation, cause, members, &notes));
                    }
                    operation
                        .start(n)
                        .map_err(|cause| operation.interrupted(cause))?;
                    // Workflow #479 INST-H fix round 1: the private binding file is replaced only
                    // while it is the version its part was staged against.
                    if let Some(cause) =
                        super::config_swap::bindings_changed(&operation, &intent, command)
                    {
                        return Err(super::config_swap::swap_failed(&mut operation, n, cause));
                    }
                    // DEPLOY-READ (0.12.182; the coordinator's ruling of 12-20): a listed file this
                    // step swaps in is hashed by the `verify_tree` step after it, its part already
                    // was; a manifest (read but not hashed there) and a swap of an operation without
                    // that step are checked here, as is every swap of any other caller.
                    let verified_later = unstarted
                        && !is_manifest(&intent.dst)
                        && verify_tree_after(operation.journal(), n);
                    let host = operation.host();
                    let operation_id = operation.id().to_owned();
                    let swapped = swap_step(command, &paths, &intent, || {
                        host.between_renames(&operation_id, n)
                    })
                    .and_then(|()| {
                        if verified_later || holds(&dst, &intent.sha256) {
                            Ok(())
                        } else {
                            Err(super::refusal(command, InstallRefusal::BuildInvalid).path(&dst))
                        }
                    });
                    if let Err(cause) = swapped {
                        // Workflow #479 INST-H: of a `config_replace` with two files, the first one
                        // swapped is put back first.
                        return Err(super::config_swap::swap_failed(&mut operation, n, cause));
                    }
                }
            }
            StepKind::VerifyTree => {
                operation
                    .start(n)
                    .map_err(|cause| operation.interrupted(cause))?;
                // DEPLOY-READ (the coordinator's ruling of 12-20): the files verified, journalled
                // for the operation's answer (`verified`), which hashes the tree no more.
                let live = super::adopt::verify_live_as(command, &paths, &target)
                    .map_err(|cause| operation.interrupted(cause))?;
                evidence = Some(super::deploy::files_verified(live.listed_files()));
            }
            StepKind::RecordState => {
                operation
                    .start(n)
                    .map_err(|cause| operation.interrupted(cause))?;
                let mut state = state::load_state_or_default(&paths)
                    .map_err(|cause| operation.interrupted(cause))?;
                state.live = Some(LiveBuild {
                    commit: target.clone(),
                    operation_id: Some(operation.id().to_owned()),
                });
                state::write_state(&paths, &state).map_err(|cause| operation.interrupted(cause))?;
            }
            _ => {
                return Err(operation.interrupted(journal::state_invalid(
                    command,
                    paths.journal(operation.id()),
                    None,
                )));
            }
        }
        operation
            .done(n, evidence)
            .map_err(|cause| operation.interrupted(cause))?;
        n += 1;
    }
    super::config_swap::fixed_bindings(operation.journal(), &loaded.state_root)
        .map_err(|cause| operation.interrupted(cause))?;
    super::deploy::finish(
        operation,
        notes,
        super::deploy::FileCounts { replaced, added },
        loaded,
    )
}

/// Workflow #513 hot slice 5 fix round 1: the answer of an operation that is not over
/// (`super::deploy::StepEnd::Stays`): its journal stays as it is for `op resume`.
fn stays(
    operation: &Operation<'_>,
    refusal: Outcome,
    members: Map<String, Value>,
    notes: &[Outcome],
) -> Answer {
    Answer {
        members,
        outcome: plan::with_notes(operation.interrupted(refusal), notes),
        text: None,
    }
}

/// Since 0.12.205 (`contracts/install-cli.md`, "Stopped while a file is replaced"): whether a file a
/// swap replaces stays at its path the whole time: the root's configuration, and the build manifests,
/// by which every row finds the root. `dst` is as the swap's intent names it, relative to the root.
pub(crate) fn stays_in_place(dst: &str) -> bool {
    dst == state::CONFIG_FILE || is_manifest(dst)
}

/// The swap `intent` names: [`swap_in_place`] of a replaced file that [`stays_in_place`], else
/// [`swap`]. `between` runs once the file replaced is kept and the part is not in yet.
pub(crate) fn swap_step(
    command: InstallLocation,
    paths: &Paths,
    intent: &SwapIntent,
    between: impl FnOnce() -> Result<(), Outcome>,
) -> Result<(), Outcome> {
    let dst = paths.step(&intent.dst);
    let part = paths.step(&intent.part);
    match intent.old.as_deref().map(|old| paths.step(old)) {
        Some(old) if stays_in_place(&intent.dst) => {
            swap_in_place(command, &dst, &part, &old, between)
        }
        old => swap(command, &dst, &part, old, between),
    }
}

/// Since 0.12.205: swaps `part` in at `dst` with a copy of the file there kept as `old` first, whole
/// before it has its name ([`files::write_copy`]), then the part renamed over `dst` in one replacing
/// rename, so that a stop anywhere leaves a file at `dst`: the one before or the new one. Each half is
/// done only when it is missing. What is replaced is what the copy holds: another file at `dst` by
/// then, or another hand's file at `old`, is `build_invalid` of `command` naming `dst`, which stays.
/// Without a part nothing is done, and the caller's look at `dst` says so.
fn swap_in_place(
    command: InstallLocation,
    dst: &Path,
    part: &Path,
    old: &Path,
    between: impl FnOnce() -> Result<(), Outcome>,
) -> Result<(), Outcome> {
    if !part.exists() {
        return Ok(());
    }
    if dst.exists() {
        if !old.exists() {
            files::write_copy(old, &files::read_all(dst)?)?;
        }
        between()?;
        if files::read_all(old)? != files::read_all(dst)? {
            return Err(super::refusal(command, InstallRefusal::BuildInvalid).path(dst));
        }
    }
    files::rename(part, dst)
}

/// Swaps `part` in at `dst`: a file at `dst` that is not yet the new one is renamed `old` first
/// (a new file has no `old`, so a file found at its place refuses `build_invalid` for the
/// command `command`), then the part renamed `dst`. Each half is done only when it is missing,
/// so a swap interrupted between the two renames is finished. `between` runs after the first
/// rename (the host's test hook).
pub(crate) fn swap(
    command: InstallLocation,
    dst: &Path,
    part: &Path,
    old: Option<PathBuf>,
    between: impl FnOnce() -> Result<(), Outcome>,
) -> Result<(), Outcome> {
    if dst.exists() {
        match &old {
            Some(old) if !old.exists() => {
                files::rename(dst, old)?;
                between()?;
            }
            Some(_) => {}
            None => {
                return Err(super::refusal(command, InstallRefusal::BuildInvalid).path(dst));
            }
        }
    }
    if part.exists() && !dst.exists() {
        files::rename(part, dst)?;
    }
    Ok(())
}
