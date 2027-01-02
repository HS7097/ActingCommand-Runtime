// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl install undo --root <root> --operation <id>` (Workflow #421 INST-1;
//! `contracts/install-cli.md`, "Undo and resume", "Steps"): reverses an unfinished operation, or
//! the last finished one when no operation followed it. An update or rollback, finished or not,
//! in which a Runtime of its own build has started, or after which an owner started, is undone
//! only when a rollback to the build before it would pass: the interface edges, then the whole
//! rollback gate (register §1.242). Each started or done step is reversed from the last: a part
//! renamed
//! `<name>.abandoned-<ms2>`, a swapped file renamed `<dst>.rolledback-<ms2>` and its `.old-<ms>`
//! put back (since 0.12.205 the configuration and the build manifests, copied there instead and
//! replaced in one rename, [`put_back_in_place`]), a placed build renamed aside, the previous state
//! rewritten. Nothing is deleted.
//!
//! Workflow #463 S3-18 (`contracts/install-cli.md`, "The packages the undo of a placement makes
//! enter or leave scheduling"): the undo of a `pack_place` operation computes, before its first
//! step, which packages it makes enter and leave its game's scheduling
//! (`super::place::undone`), answers them as `schedule_changes`, warns when packages enter or when
//! that cannot be known, and records the two lists in its undo record; `--plan` (the rescue
//! module's, for such an operation only) answers the same and what the undo would reverse, and
//! writes nothing. It asks for no authorization. Fix round 1: once the undo record is written, an
//! undo run again after it stopped and its plan form answer and warn of the lists that record
//! holds, computing nothing again; the steps an undo reverses are [`reversed_steps`]'s.

use super::deploy::of_rollback;
use super::files;
use super::host::Host;
use super::journal::{self, Operation, StepKind, StepState};
use super::lock::WriterLock;
use super::place::{self, UndoneScheduling};
use super::plan::{self, PlanInputs, PlanKind};
use super::state::{self, CurrentState, KindLocation, OperationKind, Paths};
use super::update::{self, SwapIntent};
use super::{Answer, FlagLists, Flags};
use crate::cli_line;
use crate::codes::{ArgumentProblem, InstallLocation, InstallRefusal, RollbackGatePart};
use crate::watchdog::decide::{Journal as OwnerJournal, OwnerLock};
use crate::watchdog::observe;
use actingcommand_contract::outcome::{CauseRelation, Outcome};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::path::Path;

/// The command of every outcome here.
const UNDO: InstallLocation = InstallLocation::Undo;

/// The intent members the reversal reads; the others are ignored.
#[derive(Debug, Deserialize)]
struct Moved {
    #[serde(default)]
    part: Option<String>,
    #[serde(default)]
    build: Option<String>,
    #[serde(default)]
    commit: Option<String>,
}

/// `<path>` renamed `<path-without-.new-<ms>.part>.<marker>-<ms2>`, when it exists.
pub(crate) fn set_aside(path: &Path, marker: &str, ms: u64) -> Result<Option<String>, Outcome> {
    if !path.exists() {
        return Ok(None);
    }
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let base = name.split(".new-").next().unwrap_or(&name).to_owned();
    let mut ms = ms;
    let aside = loop {
        let candidate = path.with_file_name(format!("{base}.{marker}-{ms}"));
        if !candidate.exists() {
            break candidate;
        }
        ms += 1;
    };
    files::rename(path, &aside)?;
    Ok(Some(files::plain(&aside)))
}

/// When the last owner of the state root started; `None` when its journal names none. An owner
/// journal that cannot be read, or whose record this installer does not recognise, refuses
/// `processes_unreadable`, and one a running owner holds locked refuses `owner_lock_held` (review
/// S1 F6): neither is taken for "no owner started".
fn owner_started_at(state_root: &Path) -> Result<Option<u64>, Outcome> {
    let unreadable = || super::refusal(UNDO, InstallRefusal::ProcessesUnreadable).path(state_root);
    let (lock, journal) =
        observe::owner_journal(state_root).map_err(|cause| unreadable().caused_by(cause))?;
    if lock == OwnerLock::Locked {
        return Err(super::refusal(UNDO, InstallRefusal::OwnerLockHeld).path(state_root));
    }
    match journal {
        OwnerJournal::Record { record, .. } => Ok(Some(record.started_at_unix_ms)),
        OwnerJournal::Absent => Ok(None),
        OwnerJournal::Unrecognised { failure } => Err(unreadable().caused_by(failure)),
    }
}

/// Whether a start step's evidence shows a process spawned: an attempt that came ready or ended,
/// a progress sample of a process under way, or an owner a resumed start found. An attempt whose
/// spawn failed, one the memory guard stopped and a step skipped for a rollback show none.
fn spawned(evidence: &Value) -> bool {
    !evidence["ready"].is_null()
        || evidence["samples"]
            .as_array()
            .is_some_and(|samples| !samples.is_empty())
        || evidence["attempts"].as_array().is_some_and(|attempts| {
            attempts
                .iter()
                .any(|attempt| attempt.get("ready").is_some() || attempt.get("ended").is_some())
        })
}

/// Register §1.242: whether this operation started a Runtime of the build it installed (an
/// automatic rollback's start of the previous build does not count). A start step with no evidence
/// is one refused before its spawn when the operation ended (`launch::start`'s error), and one
/// that may have spawned when it did not (a crash before its first progress): that is not taken
/// for "none started".
fn started_inside(journal: &journal::Journal) -> bool {
    journal
        .steps
        .iter()
        .filter(|step| step.kind == StepKind::Start && !of_rollback(&step.intent))
        .any(|step| match (step.state, &step.evidence) {
            (StepState::Started, None) => !journal.finished(),
            (StepState::Started | StepState::Done, Some(evidence)) => spawned(evidence),
            _ => false,
        })
}

/// Workflow #463 S3-18 fix round 1: the steps an undo reverses, in its order: those started or
/// done, from the last. The one statement of them: the undo's own loop, its plan form's
/// `reverses` and the places the undo of a placement changes (`super::place::undone_items`) read
/// it.
pub(crate) fn reversed_steps(steps: &[journal::Step]) -> impl Iterator<Item = &journal::Step> {
    steps
        .iter()
        .rev()
        .filter(|step| matches!(step.state, StepState::Started | StepState::Done))
}

/// Workflow #463 S3-18: the switch of the rescue module's `undo` that answers what the undo of a
/// `pack_place` operation would do and does nothing.
const PLAN_FLAG: &str = "--plan";

/// The flags `install undo` takes (Workflow #434 LAB-5B1c; Workflow #463 S3-18: and
/// [`PLAN_FLAG`], which only the rescue module's face takes).
pub(crate) static UNDO_FLAGS: FlagLists = FlagLists {
    with_value: &["--root", "--operation"],
    lists: &[],
    switches: &[PLAN_FLAG],
};

/// `install undo`. Workflow #434 LAB-3: the rescue module's `undo` runs it with its face, and the
/// journal's undo record carries its initiator. Workflow #463 S3-18: the undo of a `pack_place`
/// operation also answers, warns and records what it changes of its game's scheduling
/// ([`UndoneScheduling`]), and the rescue module's `--plan` answers it without undoing
/// ([`planned`]).
pub(crate) fn undo(words: &[&str], host: &dyn Host, face: super::Face) -> Result<Answer, Outcome> {
    let flags = Flags::parse_by(words, &UNDO_FLAGS)?;
    // Workflow #463 S3-18: the installer's own face (`actingctl install undo`'s until Workflow #434
    // LAB-7) keeps its words: `--plan` is unknown to it.
    let plan_only = flags.switch(PLAN_FLAG);
    if plan_only && !face.rescue() {
        return Err(cli_line::usage_invalid(
            Some(PLAN_FLAG),
            ArgumentProblem::Unknown,
        ));
    }
    let paths = super::resolve_root(&flags)?;
    let operation_id = flags.required("--operation")?;
    if journal::operation_ms(operation_id).is_none() || !paths.journal(operation_id).is_file() {
        return Err(super::unusable("--operation"));
    }
    match state::read_current(&paths) {
        CurrentState::Unfinished(current) if current.operation_id == operation_id => {}
        CurrentState::Unfinished(_) | CurrentState::Unreadable(_) => {
            journal::refuse_unfinished(UNDO, &paths)?;
            return Err(super::unusable("--operation"));
        }
        CurrentState::None => {}
    }
    let mut operation = Operation::load(host, &paths, operation_id, UNDO)?;
    // Since 0.12.205: a file every row finds the root by, away since the stop, is put back first; the
    // plan form writes nothing.
    if !plan_only {
        super::recover::settle(&operation, UNDO)?;
    }
    let kind = operation.journal().kind;
    // Workflow #463 S3-18: the plan form is a placement's only.
    if plan_only && kind != OperationKind::PackPlace {
        return Err(super::unusable(PLAN_FLAG));
    }
    if super::instance_binding::is_binding(operation.journal()) {
        return super::instance_binding::recover(operation, Some(face));
    }
    if super::instance_hot::guarded(operation.journal()) {
        return super::instance_hot::recover(operation, Some(face));
    }
    // Workflow #453 S4: the rescue module's `new` sets aside what it wrote by its own table.
    if kind == OperationKind::New {
        return super::new::undo(operation, host, face);
    }
    // Workflow #513 B1-2 (the coordinator's ruling 29): an `instance add` a running Runtime was
    // asked to apply is undone under the writer lock, its journal read again under it, and only
    // while its apply was not sent: once sent, answered or not, only removing the instance takes it
    // back (`change_applied`). Fix round 1 (rulings 35 and 36): unless the apply took no effect
    // (refused), or no Runtime runs (judged by the stopped rule): then the swap is put back.
    // Workflow #513 B1-3b (the coordinator's rulings 95, 104 and 105): `instance remove`'s alike,
    // but once its apply was sent, or while a Runtime runs on its new file already, it is refused
    // whatever runs, its `next` the way on (`instance_change::way_back`); before, the pause its hold
    // set on its target is handed back once the file is (`removal`: its Runtime's state root).
    // External runners E3: a change of an external runner is undone under the same lock, whether a
    // Runtime applied it or it was made while none ran: the file put back and, when the answering
    // Runtime uses the change or was sent it, applied (`runner_change::undo_applies`, `reapply` its
    // Runtime's state root); a file another hand put there, and a Runtime that takes no such change, refuse it.
    let mut removal = None;
    let mut reapply = None;
    let runner = kind == OperationKind::ConfigReplace
        && super::runner_change::of_runner(operation.journal());
    let _hot_lock = if kind == OperationKind::ConfigReplace
        && (runner
            || super::instance_change::is_hot(operation.journal())
            || (super::config_swap::needs_binding_writer(operation.journal())
                && !super::config_swap::is_cold(&operation)))
    {
        let (state_root, lock_wait_ms) =
            super::config_swap::stopped_target(&paths, &operation, UNDO)?;
        let lock = WriterLock::take(&paths, lock_wait_ms, UNDO)?;
        operation = Operation::load(host, &paths, operation_id, UNDO)?;
        let writer = super::config_swap::resume_binding_writer(&operation, &state_root, UNDO)?;
        if runner {
            if super::runner_change::undo_applies(&operation, &state_root)? {
                reapply = Some(state_root);
            }
        } else if let Err(refusal) = super::instance_change::undo_allowed(&operation, &state_root) {
            return match super::instance_change::way_back(&operation, &refusal) {
                Some(next) => Answer::new(refusal).with("next", next),
                None => Err(refusal),
            };
        } else if super::instance_change::holds_target(operation.journal()) {
            // Workflow #513 B1-4: and a change's whose operation held its instance first.
            removal = Some(state_root);
        }
        Some((lock, writer))
    } else {
        None
    };
    let changes_program = matches!(kind, OperationKind::Update | OperationKind::Rollback);
    // Workflow #421 INST-2: a composite update starts the Runtime; its program files are never
    // reversed under a running actingd.
    if changes_program {
        let images = host.processes_under(&paths.root).map_err(|cause| {
            super::refusal(UNDO, InstallRefusal::ProcessesUnreadable).caused_by(cause)
        })?;
        let daemon = format!("\\{}", super::programs::DAEMON);
        if let Some(image) = images
            .iter()
            .find(|image| image.path.to_ascii_lowercase().ends_with(&daemon))
        {
            return Err(super::refusal(UNDO, InstallRefusal::RuntimeRunning)
                .path(&image.path)
                .pid(image.pid));
        }
    }
    let mut notes = Vec::new();
    // An undo already under way goes on from where it stopped: nothing here judges it again.
    if operation.journal().undo.is_none() {
        // A Runtime owner started since the operation began, inside it or after its end.
        let mut owner_started = false;
        if operation.journal().finished() {
            // The last finished operation only.
            let ids = journal::operation_ids(&paths)?;
            if ids.last().map(String::as_str) != Some(operation_id) {
                return Err(super::unusable("--operation"));
            }
            if changes_program {
                let loaded = plan::load(&paths, UNDO)?;
                let installed_here = loaded
                    .state
                    .live
                    .as_ref()
                    .and_then(|live| live.operation_id.as_deref())
                    == Some(operation_id);
                if !installed_here {
                    return Err(super::unusable("--operation"));
                }
                owner_started = owner_started_at(&loaded.state_root)?
                    .is_some_and(|started| started > operation.ms());
            }
        }
        // Register §1.242: once a Runtime of the undone build has started, also inside the
        // operation, the undo is a rollback: the edges, then the whole gate. An automatic rollback
        // records itself only once its gate passed, and its files may be reversed by now.
        if changes_program
            && (owner_started || started_inside(operation.journal()))
            && operation.journal().rollback.is_none()
        {
            let loaded = plan::load(&paths, UNDO)?;
            match refuse_by_edges(host, &paths, &loaded, operation.journal())? {
                Ok(warnings) => notes = warnings,
                Err(refused) => return Ok(refused),
            }
            notes.extend(refuse_by_gate(host, &paths, operation.journal())?);
        }
    }
    // Workflow #453 S6 fix 1: a placement begun while no Runtime ran moved a game root's files
    // with no hold, so its undo takes the writer lock and then applies the stopped rule the
    // placement applied (`launch::refuse_running`: `owner_lock_held`, `runtime_running`,
    // `processes_unreadable`), before anything is moved; the undo of any other operation is
    // unchanged. Workflow #453 S3 fix 1: so does the undo of a `config_replace` begun while no
    // Runtime answered (no hold, no S0), judged by the live configuration or, after a swap stopped
    // between its two renames, by the file the swap kept (`config_swap::stopped_target`). Workflow
    // #453 S9: so does the undo of a `vision place`, which always moved its files with the Runtime
    // stopped.
    let cold = (kind == OperationKind::PackPlace && super::place::is_cold(&operation))
        || kind == OperationKind::VisionPlace;
    let cold_config =
        kind == OperationKind::ConfigReplace && !runner && super::config_swap::is_cold(&operation);
    // Workflow #463 S3-18: the plan form judges what the undo judges before its first write, in
    // the same order, but takes no writer lock: it writes nothing, as no plan form does. Then the
    // refusal `begin_undo` would give before its write.
    if plan_only {
        if cold {
            let loaded = plan::load(&paths, UNDO)?;
            super::launch::refuse_running(host, &paths, &loaded.state_root, UNDO)?;
        }
        if operation.journal().undo.is_none() && operation.journal().finished() {
            journal::refuse_unfinished(UNDO, &paths)?;
        }
        return planned(&operation, place::undone(&operation).as_ref());
    }
    let _lock = if changes_program || cold {
        let loaded = plan::load(&paths, UNDO)?;
        let lock = WriterLock::take(&paths, loaded.settings.lock_wait_ms, UNDO)?;
        if cold {
            super::launch::refuse_running(host, &paths, &loaded.state_root, UNDO)?;
        }
        Some((lock, None))
    } else if cold_config {
        let (state_root, lock_wait_ms) =
            super::config_swap::stopped_target(&paths, &operation, UNDO)?;
        let lock = WriterLock::take(&paths, lock_wait_ms, UNDO)?;
        let writer = super::config_swap::resume_binding_writer(&operation, &state_root, UNDO)?;
        super::launch::refuse_running(host, &paths, &state_root, UNDO)?;
        Some((lock, writer))
    } else {
        None
    };
    // Workflow #515 START-ROLLBACK fix round 2: a swap whose kept copy is gone while its file is
    // still the operation's version refuses before anything is moved or written.
    refuse_kept_copy_gone(&operation)?;
    // Workflow #513 hot slice 5 fix round 1: nor is one of a handset's two files put back beside one
    // another hand replaced since, when the two would then not agree; `next` names what to run instead.
    let left = match super::config_swap::undo_pair(&operation)? {
        Ok(left) => left,
        Err(apart) => {
            let answer = Answer::new(apart.refusal).with(super::config_swap::PAIR, apart.pair)?;
            return match super::instance_change::instead_of_undo(&operation) {
                Some(next) => answer.with("next", next),
                None => Ok(answer),
            };
        }
    };
    // Since 0.12.205: so does a `vision place` whose configuration another hand changed since: its
    // files are not taken from under a `vision` section that stays.
    if kind == OperationKind::VisionPlace {
        super::vision::refuse_undo(&operation)?;
    }
    // External runners L3: so does a placed host a registered runner uses.
    if kind == OperationKind::RunnerHostPlace {
        super::runner_host::refuse_in_use(&operation)?;
    }
    // Workflow #463 S3-18: what the undo of a placement changes of its game's scheduling, read
    // before its first step and recorded with its start; fix round 1: an undo run again after it
    // stopped answers what its record holds.
    let scheduling = if kind == OperationKind::PackPlace {
        place::undone(&operation)
    } else {
        None
    };
    let ms2 = operation.begin_undo_with(
        face.initiator(),
        scheduling.as_ref().map(UndoneScheduling::record),
    )?;
    // External runners E3: the file from before the change put back and applied, before any step is
    // recorded undone: a runner in use refuses the undo, the change standing as it did.
    if let Some(state_root) = &reapply {
        super::runner_change::undo_applied(&mut operation, state_root)?;
    }
    let mut kept = Vec::new();
    let steps = operation.journal().steps.clone();
    let previous = operation.journal().previous.clone();
    // Workflow #513 B1-3b (the coordinator's ruling 100): a removal's pause step is left as it is
    // here, its record whole; it is recorded undone only once its pause is handed back (below).
    let mut held_step = None;
    for step in reversed_steps(&steps) {
        if removal.is_some() && step.kind == StepKind::Pause {
            held_step = Some(step.n);
            continue;
        }
        let evidence = reverse_step(&operation, step, &previous, ms2)
            .map_err(|cause| operation.interrupted(cause))?;
        kept.extend(evidence.iter().cloned());
        operation
            .undone(step.n, Some(undone_record(step, &evidence)))
            .map_err(|cause| operation.interrupted(cause))?;
        // Workflow #463 S3-18 fix round 1: a test stops the undo here, as if the process died.
        host.after_undone(operation.id(), step.n)
            .map_err(|cause| operation.interrupted(cause))?;
    }
    if changes_program && let Some(previous_commit) = &previous.live {
        super::adopt::verify_live_as(UNDO, &paths, previous_commit)
            .map_err(|cause| operation.interrupted(cause))?;
    }
    // Workflow #513 B1-3b (the coordinator's rulings 95 and 100): an `instance remove` undone before
    // its apply was sent hands back the pause its hold set once the file is back, then records its
    // pause step undone (its record kept, `kept` beside it). A hand-back the Runtime does not take
    // (none answers) leaves the step done and its record whole, so that `release-hold` of the
    // reason still finds the pause as the module's own: the answer says it stays (`hold` `kept:
    // true`, its failure a note, `next` its `release-hold`).
    let handed = match &removal {
        Some(state_root) => {
            let handed = super::deploy::hand_back_own_at(&operation, state_root, &mut notes, false)
                .map_err(|cause| operation.interrupted(cause))?;
            if let Some(n) = held_step
                && super::deploy::handed_back(&handed)
            {
                operation
                    .undone(n, Some(undone_record(&steps[n - 1], &[])))
                    .map_err(|cause| operation.interrupted(cause))?;
                host.after_undone(operation.id(), n)
                    .map_err(|cause| operation.interrupted(cause))?;
            }
            handed
        }
        None => Map::new(),
    };
    let operation_id = operation.id().to_owned();
    let runner_record = runner.then(|| super::runner_change::undone(operation.journal()));
    // Workflow #463 S3-18: and the warnings of what the undo of a placement changes of scheduling.
    if let Some(undone) = &scheduling {
        notes.extend(undone.notes());
    }
    let outcome = plan::with_notes(
        super::done(UNDO)
            .install_operation_id(operation_id.clone())
            .installation_changed(true),
        &notes,
    );
    operation.finish_undo(&outcome)?;
    let mut answer = Answer::new(outcome)
        .with("operation_id", operation_id)?
        .with("kept", kept)?;
    // Hot slice 5 fix round 1: the files another hand wrote, which stay as they are.
    if !left.is_empty() {
        answer = answer.with("left", left)?;
    }
    for (member, value) in handed {
        answer = answer.with(&member, value)?;
    }
    if let Some(record) = runner_record {
        answer = answer.with(super::config_swap::RUNNER_INPUT, record)?;
    }
    match &scheduling {
        Some(undone) => answer.with("schedule_changes", undone.value()),
        None => Ok(answer),
    }
}

/// Workflow #463 S3-18: the rescue module's `undo --plan` of a `pack_place` operation, judged as
/// the undo is up to its first write: `install_command_done` of `install_undo`
/// (`installation_changed` false, the warnings of `scheduling` as notes), with `operation_id`, the
/// steps the undo would reverse in its order (`reverses`, each `{n, kind, target}`:
/// [`reversed_steps`]) and `schedule_changes`. Nothing is written. Fix round 1: of an undo under
/// way, `scheduling` is its record's; an undo an earlier build began, whose record holds none,
/// answers no `schedule_changes` and no warning.
fn planned(
    operation: &Operation<'_>,
    scheduling: Option<&UndoneScheduling>,
) -> Result<Answer, Outcome> {
    let reverses = reversed_steps(&operation.journal().steps)
        .map(|step| json!({"n": step.n, "kind": step.kind, "target": step.target}))
        .collect::<Vec<_>>();
    let outcome = plan::with_notes(
        super::done(UNDO)
            .install_operation_id(operation.id())
            .installation_changed(false),
        &scheduling.map(UndoneScheduling::notes).unwrap_or_default(),
    );
    let answer = Answer::new(outcome)
        .with("operation_id", operation.id())?
        .with("reverses", reverses)?;
    match scheduling {
        Some(undone) => answer.with("schedule_changes", undone.value()),
        None => Ok(answer),
    }
}

/// The record of a step the undo reversed: `{kept}`, the paths it set aside. Workflow #515
/// START-ROLLBACK (3a; the form of Workflow #513 B1-3b's ruling 100): of a `pause` step, its own
/// record whole with `kept` beside it, so that the module's `release-hold` of its reason still finds
/// the pauses the step set as its own after the undo (`super::deploy::owned_hold` reads its `drained`
/// and `own_pauses`, the global pause's revision among them) and hands back the global pause and
/// every instance pause; before, the record was replaced and that `release-hold` answered
/// `hold_not_owned`. Since 0.12.205 a `close` step's alike: an undo starts no Runtime, and the next
/// start reads from it that the Runtime it stopped was in its root's first epoch (`first_epoch`,
/// `super::deploy::last_stop`); before, that start's seeding, which its design asks for, failed
/// `no_seeding`.
fn undone_record(step: &journal::Step, kept: &[String]) -> Value {
    if !matches!(step.kind, StepKind::Pause | StepKind::Close) {
        return json!({ "kept": kept });
    }
    let mut record = step
        .evidence
        .clone()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    record["kept"] = json!(kept);
    record
}

/// Workflow #515 START-ROLLBACK fix round 2 (`contracts/install-cli.md`, "Undo and resume"): the
/// undo refuses, before it moves or writes anything, while a swap step it would reverse replaced a
/// file (`old` and `old_sha256` in its intent) whose kept copy (`old`) is gone and its file still
/// holds the operation's version (`sha256`): reversed, that file would be set aside and its path
/// left without one, the undo answering done. The refusal is `swap_not_reversed` of `install undo`
/// with `files` ([`super::config_swap::swap_files`]: the file, the kept copy and the part, each as
/// it is now), caused by `build_invalid` naming the kept copy, as a put-back that finds no copy is
/// refused. A copy put back, the undo runs again as before.
fn refuse_kept_copy_gone(operation: &Operation<'_>) -> Result<(), Outcome> {
    let paths = operation.paths();
    for step in reversed_steps(&operation.journal().steps) {
        if step.kind != StepKind::SwapFile {
            continue;
        }
        let intent: SwapIntent = operation.intent(step.n)?;
        let (Some(old), Some(_)) = (&intent.old, &intent.old_sha256) else {
            continue;
        };
        let old = paths.step(old);
        let own = files::sha256_file(&paths.step(&intent.dst))
            .is_ok_and(|(actual, _)| actual == intent.sha256);
        if own && !old.exists() {
            return Err(super::refusal(UNDO, InstallRefusal::SwapNotReversed)
                .files(super::config_swap::swap_files(operation, step.n)?)
                .joined(
                    CauseRelation::CausedBy,
                    super::refusal(UNDO, InstallRefusal::BuildInvalid).path(&old),
                ));
        }
    }
    Ok(())
}

/// Since 0.12.205 (`contracts/install-cli.md`, "Stopped while a file is replaced"): the swap of `dst`,
/// a file that stays in its place (`super::update::stays_in_place`), put back the way it was made: a
/// copy of the operation's version (`sha256`) kept as `<dst>.rolledback-<ms2>` first, whole before it
/// has its name ([`files::write_copy`]), then the kept file `old` renamed over `dst` in one replacing
/// rename, so that a stop anywhere leaves a file at `dst`: the operation's or the one from before. Run
/// again after such a stop, the copy it kept is the copy. The path of that copy. Without `old`, or with
/// another file at `dst` by then, nothing is renamed: `build_invalid` of `command` naming the file.
fn put_back_in_place(
    command: InstallLocation,
    dst: &Path,
    old: &Path,
    sha256: &str,
    ms2: u64,
) -> Result<String, Outcome> {
    let refused = |path: &Path| super::refusal(command, InstallRefusal::BuildInvalid).path(path);
    if !old.exists() {
        return Err(refused(old));
    }
    let bytes = files::read_all(dst)?;
    if files::sha256_bytes(&bytes) != sha256 {
        return Err(refused(dst));
    }
    let mut ms = ms2;
    let aside = loop {
        let aside = files::with_suffix(dst, &format!(".rolledback-{ms}"));
        if !aside.exists() {
            files::write_copy(&aside, &bytes)?;
            break aside;
        }
        if files::read_all(&aside)? == bytes {
            break aside;
        }
        ms += 1;
    };
    files::rename(old, dst)?;
    Ok(files::plain(&aside))
}

/// Since 0.12.205: what an earlier run of this undo (`ms2` is the undo's own, the same in every run) kept
/// of the operation's version (`sha256`) of `dst` as `<dst>.rolledback-<ms2>`, when it stopped once that
/// was done and before the step was recorded undone: the run that finds nothing left to move names it in
/// its answer and in the step's record all the same. `None` when there is none, as for an automatic
/// rollback run again, whose `ms2` is a new one.
fn kept_before(dst: &Path, sha256: &str, ms2: u64) -> Option<String> {
    (ms2..)
        .map(|ms| files::with_suffix(dst, &format!(".rolledback-{ms}")))
        .take_while(|aside| aside.exists())
        .find(|aside| files::sha256_file(aside).is_ok_and(|(actual, _)| actual == sha256))
        .map(|aside| files::plain(&aside))
}

/// Since 0.12.205: whether an undo of `operation` holds the writer lock from before it begins to after
/// it ends, so that a free lock says none runs (`op status`, `super::recover::stand`): the kinds
/// [`undo`], and the undo of `new` and of a change that recovers itself, take it for. An undo of any
/// other (a configuration replaced with a restart, a placement made while the Runtime ran, a host
/// placed, a start) runs without it.
pub(crate) fn holds_the_lock(operation: &Operation<'_>) -> bool {
    let journal = operation.journal();
    match journal.kind {
        OperationKind::Update
        | OperationKind::Rollback
        | OperationKind::VisionPlace
        | OperationKind::New => true,
        OperationKind::PackPlace => place::is_cold(operation),
        OperationKind::ConfigReplace => {
            super::config_swap::is_cold(operation)
                || super::config_swap::needs_binding_writer(journal)
                || super::instance_change::is_hot(journal)
                || super::runner_change::of_runner(journal)
                || super::instance_hot::guarded(journal)
                || super::instance_binding::is_binding(journal)
        }
        _ => false,
    }
}

/// Reverses one started or done step of `operation` (`install undo`'s table, and an automatic
/// rollback's reversal, Workflow #421 INST-2): the paths it set aside, each kept. `ms2` names
/// what it moves aside. Since 0.12.205 the configuration and the build manifests go back without
/// leaving their path ([`put_back_in_place`]); one of them that is not at its path (a stop of a build
/// before, another hand) is renamed back as every other file is.
pub(crate) fn reverse_step(
    operation: &Operation<'_>,
    step: &journal::Step,
    previous: &journal::Previous,
    ms2: u64,
) -> Result<Vec<String>, Outcome> {
    let paths = operation.paths().clone();
    let moved: Moved =
        serde_json::from_value(step.intent.clone()).map_err(|error| files::json_failure(&error))?;
    Ok(match step.kind {
        StepKind::SwapFile => {
            let intent: SwapIntent = operation.intent(step.n)?;
            let dst = paths.step(&intent.dst);
            let mut evidence = Vec::new();
            let swapped = files::sha256_file(&dst).is_ok_and(|(actual, _)| actual == intent.sha256)
                || (!dst.exists() && intent.old.is_some());
            if swapped {
                match intent.old.as_deref().map(|old| paths.step(old)) {
                    Some(old) if dst.exists() && update::stays_in_place(&intent.dst) => {
                        let command = operation.journal().kind.location();
                        evidence.push(put_back_in_place(command, &dst, &old, &intent.sha256, ms2)?);
                    }
                    old => {
                        if let Some(aside) = set_aside(&dst, "rolledback", ms2)? {
                            evidence.push(aside);
                        }
                        if let Some(old) = old
                            && old.exists()
                            && !dst.exists()
                        {
                            files::rename(&old, &dst)?;
                        }
                    }
                }
            }
            if evidence.is_empty() {
                evidence.extend(kept_before(&dst, &intent.sha256, ms2));
            }
            // The part, when the swap never took it in.
            if let Some(aside) = set_aside(&paths.step(&intent.part), "abandoned", ms2)? {
                evidence.push(aside);
            }
            evidence
        }
        StepKind::StageFile | StepKind::Extract | StepKind::CopyBuild => {
            let part = moved.part.as_deref().map(|part| paths.step(part));
            match part {
                Some(part) => set_aside(&part, "abandoned", ms2)?.into_iter().collect(),
                None => Vec::new(),
            }
        }
        StepKind::PlaceBuild => {
            let kept_before = previous.state.as_ref().is_some_and(|state| {
                moved
                    .commit
                    .as_deref()
                    .is_some_and(|commit| state.kept(commit).is_some())
            });
            match moved.build.as_deref() {
                Some(build) if !kept_before => set_aside(&paths.at(build), "rolledback", ms2)?
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            }
        }
        StepKind::RecordState => {
            if let Some(state) = &previous.state {
                state::write_state(&paths, state)?;
            }
            Vec::new()
        }
        // Workflow #434 LAB-3: an item of the rescue module's `place`, reversed as a swap.
        StepKind::PackItem => super::place::reverse_item(operation, step, ms2)?,
        // Workflow #453 S4: the configuration and the state root's folder of the rescue module's
        // `new`.
        StepKind::WriteConfig | StepKind::CreateStateRoot | StepKind::CreateVisionRoot => {
            super::new::reverse_own(operation, step, ms2)?
        }
        // Workflow #453 S9: a file of the rescue module's `vision place`, reversed as a swap.
        StepKind::VisionFile => super::vision::reverse_file(step, ms2)?,
        // Since 0.12.205: the configuration it wrote a `vision` section into, put back in one rename.
        StepKind::VisionConfig => super::vision::reverse_config(operation, step, ms2)?,
        // External runners L3: a version of a runner's host the rescue module placed.
        StepKind::PlaceHost => super::runner_host::reverse(operation, step, ms2)?,
        // Only the original binding transaction may reverse its file, after reconciliation.
        StepKind::ApplyBinding | StepKind::ApplyGroupBinding => {
            return Err(
                super::refusal(UNDO, InstallRefusal::BindingOutcomeUnconfirmed)
                    .install_operation_id(operation.id()),
            );
        }
        StepKind::GuardInstance => return Err(super::unusable("--operation")),
        // Workflow #421 INST-2: the hold, the close, the start, the checks, the release and
        // a rollback's reversal change no file; a pause stays until `release-hold`. Workflow #513
        // B1-2: an apply changes no file (an undo after it was sent is judged before this). #503
        // INST-KEEP: what an update's `prune` removed is nothing an undo needs, and nothing of it
        // is put back.
        StepKind::VerifyTree
        | StepKind::LedgerVerify
        | StepKind::Pause
        | StepKind::Close
        | StepKind::Start
        | StepKind::PostCheck
        | StepKind::ReleaseHold
        | StepKind::ReverseFiles
        | StepKind::ApplyChange
        | StepKind::Prune => Vec::new(),
    })
}

/// Register §1.242: the interface edges of a rollback to the build before the operation, for the
/// undo of an update or rollback whose build has started. The two builds' ranges are those the
/// operation's journalled plan read from their manifests, so an edge is judged whatever the live
/// tree holds at this point, and nothing else refuses. Failed edges are the answer `interface_edge`
/// with `commit_sha`, `count` and every row in `edges`; otherwise the caveats of the rows.
fn refuse_by_edges(
    host: &dyn Host,
    paths: &Paths,
    loaded: &plan::Loaded,
    journal: &journal::Journal,
) -> Result<Result<Vec<Outcome>, Answer>, Outcome> {
    let invalid = || journal::state_invalid(UNDO, paths.journal(&journal.operation_id), None);
    let document = journal.plan.as_ref().ok_or_else(invalid)?;
    let (previous, previous_speaks) = plan::planned_side(document, "live").ok_or_else(invalid)?;
    let (_, undone_speaks) = plan::planned_side(document, "target").ok_or_else(invalid)?;
    let mut warnings = Vec::new();
    let edges = plan::rollback_edges(
        host,
        loaded,
        &undone_speaks,
        &previous_speaks,
        UNDO,
        &mut warnings,
    );
    let failed = edges
        .iter()
        .filter(|edge| edge.result == plan::EdgeResult::Fail)
        .count();
    if failed == 0 {
        return Ok(Ok(warnings));
    }
    let refusal = plan::with_notes(
        super::refusal(UNDO, InstallRefusal::InterfaceEdge)
            .commit_sha(previous)
            .count(failed),
        &warnings,
    );
    Ok(Err(Answer::new(refusal).with("edges", &edges)?))
}

/// Register §1.242: whether `install undo` of this update or rollback, as it just ended, is certain
/// to be refused by the interface edges: what a composite's success leaves out of its `next`.
pub(crate) fn edges_refuse_undo(
    host: &dyn Host,
    paths: &Paths,
    loaded: &plan::Loaded,
    journal: &journal::Journal,
) -> bool {
    started_inside(journal) && !matches!(refuse_by_edges(host, paths, loaded, journal), Ok(Ok(_)))
}

/// The rollback gate toward the build before the operation, for the undo of an update or rollback
/// once a Runtime of its build has started: its refusal (`rollback_gate_failed` of `install undo`),
/// or the gate's caveats when it passes.
fn refuse_by_gate(
    host: &dyn Host,
    paths: &Paths,
    journal: &journal::Journal,
) -> Result<Vec<Outcome>, Outcome> {
    let Some(previous) = journal.previous.live.clone() else {
        return Err(super::refusal(UNDO, InstallRefusal::RollbackGateFailed)
            .rollback_gate_parts([RollbackGatePart::InterfaceEdges]));
    };
    let inputs = PlanInputs {
        kind: PlanKind::Rollback,
        commit: previous,
        accept_ledger_one_way: false,
        preview: false,
        operation: UNDO,
    };
    let planned = match plan::plan(host, paths, inputs) {
        Ok(planned) => planned,
        Err(refused) => return Err(refused.into_answer().outcome),
    };
    let gate = update::gate(host, paths, &planned);
    match gate.refusal(&planned) {
        Some(refusal) => Err(refusal),
        None => Ok(gate
            .with_notes(super::done(UNDO))
            .causes()
            .iter()
            .map(|link| link.outcome().clone())
            .collect()),
    }
}
