// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.205 (Workflow #453; `contracts/install-cli.md`, "Stopped while a file is replaced"): the
//! way on from an operation that stopped while the root's configuration or a build manifest was not
//! at its path.
//!
//! This build never leaves such a path without a file, neither in a swap (`super::update::swap_step`)
//! nor where an undo or an automatic rollback puts the kept file back (`super::undo::reverse_step`). A
//! build before 0.12.205 does, between the two renames of each (its Lab runs the update to this one,
//! and a kept build's may run any row). Every row finds its root by the manifest and the state root by
//! the configuration, so none reached such a root, and only a person could rename the file back.
//!
//! - [`location`]: `undo`, `op resume` and `op status` find the root by the folders the program lies in
//!   and by the unfinished operation there, whose journal names the missing file and the copy its swap
//!   kept; the state root is read from that copy.
//! - [`settle`]: `undo` and `op resume` put that copy back at its path first, one rename that leaves
//!   the swap as it was before it began, and go on from there as from any other stop.
//! - [`stand`]: what `op status` says of an unfinished operation: where it stands and what to run.
//!
//! Nothing goes on by itself: a person, or an agent, runs the command.

use super::config_swap;
use super::files;
use super::host::{Host, RunningImage};
use super::journal::{self, Journal, Operation, Step, StepKind, StepState};
use super::launch;
use super::lock::WriterLock;
use super::plan;
use super::state::{self, CurrentState, OperationKind, Paths};
use super::undo;
use super::update::{self, SwapIntent};
use super::{instance_binding, instance_change, instance_hot, runner_change};
use crate::cli_line;
use crate::codes::{InstallLocation, InstallRefusal};
use crate::watchdog::observe::{self, WriterProbe};
use actingcommand_contract::outcome::{CauseRelation, IoOp, Outcome};
use actingcommand_lab_ops::locate::{self, Location};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The manifest every row finds its root by, as a swap's intent names it.
const RUNTIME_MANIFEST: &str = "runtime/BUILD-MANIFEST.json";

/// The command the outcomes of the row `row` name, of the three rows that go on from a stopped
/// operation or say where it stands; `None` for every other row, which finds its root as before.
fn command_of(row: &str) -> Option<InstallLocation> {
    match row {
        "undo" => Some(InstallLocation::Undo),
        "op resume" => Some(InstallLocation::Resume),
        "op status" => Some(InstallLocation::Status),
        _ => None,
    }
}

/// Where the row `row` of the program at `program` acts: as `locate::locate_from` finds it, and for
/// `undo`, `op resume` and `op status` also where that finds no root or no state root because the
/// unfinished operation of the root stopped while the file was away. The root is then the folder the
/// program's place names, the state root the one the kept copy of the configuration names (the live
/// file's when that is there). Everywhere else the answer is that of `locate_from`; with an unfinished
/// operation whose journal does not account for what is missing, it names that operation too
/// (`operation_unfinished`, a `related` link). Nothing is written.
pub(crate) fn location(host: &dyn Host, row: &str, program: &Path) -> Result<Location, Outcome> {
    let unlocated = match locate::locate_from(program) {
        Ok(location) => return Ok(location),
        Err(unlocated) => unlocated,
    };
    let Some(command) = command_of(row) else {
        return Err(unlocated);
    };
    let Some(root) = locate::folder_of_place(program)? else {
        return Err(unlocated);
    };
    let Ok(paths) = Paths::resolve(&root) else {
        return Err(unlocated);
    };
    let current = match state::read_current(&paths) {
        CurrentState::None => return Err(unlocated),
        CurrentState::Unfinished(current) => current,
        CurrentState::Unreadable(cause) => {
            let unread = journal::state_invalid(command, paths.current(), Some(cause));
            return Err(unlocated.joined(CauseRelation::Related, unread));
        }
    };
    let lacking = match Operation::load(host, &paths, &current.operation_id, command)
        .and_then(|operation| lacking(&operation, command))
    {
        Ok(lacking) => lacking,
        Err(unread) => return Err(unlocated.joined(CauseRelation::Related, unread)),
    };
    let unfinished = || {
        super::refusal(command, InstallRefusal::OperationUnfinished)
            .install_operation_id(current.operation_id.clone())
    };
    let kept = |dst: &str| lacking.iter().find(|file| file.dst == dst);
    if !paths.is_single_location() && kept(RUNTIME_MANIFEST).is_none() {
        return Err(unlocated.joined(CauseRelation::Related, unfinished()));
    }
    let config = root.join(state::CONFIG_FILE);
    let named = kept(state::CONFIG_FILE).map_or(&config, |file| &file.old);
    let state_root = locate::configured_state_root(named)
        .map_err(|unread| unread.joined(CauseRelation::Related, unfinished()))?;
    Ok(Location {
        root,
        config,
        state_root,
    })
}

/// A file a swap replaced that is not at its path while the copy the swap kept is there.
struct Lacking {
    /// The file, as its swap's step and intent name it.
    dst: String,
    /// The copy.
    old: PathBuf,
    /// Its swap's step.
    state: StepState,
}

/// The files `operation` left so, in the order of its steps; none once its end is journalled. Only the
/// files that stay in their place are looked at: any other program file finds its way back by its step.
/// A swap of a file that is away must name, in its intent, that same file and a copy beside it
/// ([`names_its_own`]), or the journal is `state_invalid` of `command`: no other file is read or renamed.
fn lacking(operation: &Operation<'_>, command: InstallLocation) -> Result<Vec<Lacking>, Outcome> {
    let mut lacking = Vec::new();
    if operation.ended() {
        return Ok(lacking);
    }
    let paths = operation.paths();
    for step in &operation.journal().steps {
        if step.kind != StepKind::SwapFile
            || !matches!(step.state, StepState::Started | StepState::Done)
            || !update::stays_in_place(&step.target)
            || there(&paths.step(&step.target))?
        {
            continue;
        }
        let intent = operation.intent::<SwapIntent>(step.n)?;
        if !names_its_own(&intent, &step.target) {
            let journal = paths.journal(operation.id());
            return Err(journal::state_invalid(command, journal, None));
        }
        let Some(old) = intent.old.as_deref().map(|old| paths.step(old)) else {
            continue;
        };
        if there(&old)? {
            lacking.push(Lacking {
                dst: intent.dst,
                old,
                state: step.state,
            });
        }
    }
    Ok(lacking)
}

/// Whether the swap `intent` of the step that replaces `target`, a file of the root, is of that file and
/// names as its copy a file beside it, `<target>.<marker>`, as every build writes it.
fn names_its_own(intent: &SwapIntent, target: &str) -> bool {
    intent.dst == target
        && intent.old.as_deref().is_none_or(|old| {
            files::is_plain_relative(old)
                && old
                    .strip_prefix(target)
                    .is_some_and(|marker| marker.starts_with('.') && !marker.contains('/'))
        })
}

/// Whether there is a file at `path`; one whose presence cannot be told is the OS's failure, never
/// taken for absent.
fn there(path: &Path) -> Result<bool, Outcome> {
    path.try_exists()
        .map_err(|error| files::os_failure(path, &error, IoOp::Metadata))
}

/// Whether the stop of an operation with `journal` can have left `file` away: its swap is recorded
/// started, or an undo or an automatic rollback, which goes back from the done ones too, began. The file
/// of any other done swap that is gone is another hand's doing.
fn by_its_stop(journal: &Journal, file: &Lacking) -> bool {
    file.state == StepState::Started
        || journal.undo.is_some()
        || journal
            .rollback
            .as_ref()
            .is_some_and(|rollback| rollback.reversed_at_unix_ms.is_none())
}

/// The files `command` puts back before it goes on: those the stop left away ([`by_its_stop`]). One
/// another hand took is not put back here: an undo may still be refused after this, and would leave the
/// file from before beside the operation's others; the reads after this name it. None for a `resume` of
/// an operation whose undo began, which is refused; none for a change with a guard of its own, which
/// looks at its files itself (`super::instance_hot`).
fn owed(operation: &Operation<'_>, command: InstallLocation) -> Result<Vec<Lacking>, Outcome> {
    let journal = operation.journal();
    if instance_hot::guarded(journal)
        || (journal.undo.is_some() && command != InstallLocation::Undo)
    {
        return Ok(Vec::new());
    }
    let mut owed = lacking(operation, command)?;
    owed.retain(|file| by_its_stop(journal, file));
    Ok(owed)
}

/// Whether `command` renames a file of `operation` back only by the stopped rule, as it goes on only by
/// that rule after it: every one but a change made while the Runtime runs, and but the undo of a
/// configuration replaced with a restart, which asks nothing of the Runtime the operation started: held
/// to the rule here, that undo would have no way on while it runs.
fn needs_it_stopped(operation: &Operation<'_>, command: InstallLocation) -> bool {
    let journal = operation.journal();
    if command == InstallLocation::Undo && journal.kind == OperationKind::ConfigReplace {
        config_swap::is_cold(operation)
    } else {
        !instance_change::is_hot(journal)
    }
}

/// What `undo` and `op resume` (`command`) of the unfinished `operation` do before anything else: each
/// file [`owed`] renamed back from its kept copy, under the writer lock and, where the command goes on by
/// it ([`needs_it_stopped`]), by the stopped rule (`launch::refuse_running`: `owner_lock_held`,
/// `runtime_running`, `processes_unreadable`). The swap is then as it was before it began, its part
/// still waiting, which `resume` swaps in again and `undo` sets aside. Nothing is read or taken when no
/// file is away, which is every other time.
pub(crate) fn settle(operation: &Operation<'_>, command: InstallLocation) -> Result<(), Outcome> {
    if owed(operation, command)?.is_empty() {
        return Ok(());
    }
    let paths = operation.paths();
    let (state_root, lock_wait_ms) = config_swap::stopped_target(paths, operation, command)?;
    let _lock = WriterLock::take(paths, lock_wait_ms, command)?;
    if needs_it_stopped(operation, command) {
        launch::refuse_running(operation.host(), paths, &state_root, command)?;
    }
    // Looked at again under the lock: another hand may have gone on from here meanwhile.
    for file in owed(operation, command)? {
        files::rename(&file.old, &paths.step(&file.dst))
            .map_err(|cause| operation.interrupted(cause))?;
    }
    Ok(())
}

/// What `stopped_at` says beside a `running` that is `null`.
const RUNNING_UNTOLD: &str = "whether a command still works on this operation cannot be told: one of \
                              this kind runs without the writer lock. While one does, no other may \
                              go on from here, so no next is named";

/// Where the unfinished operation `operation_id` stands, for `op status`: the members `stopped_at` and
/// `next`. `images` are the processes that run under the root, `None` when they cannot be read.
/// `stopped_at`:
/// - `running`: whether a command changes the root now, by the writer lock: `true` while it is held;
///   `false` when it is free and the operation holds it while it runs; `null` when that says nothing
///   (a stop, a release of a hold, a staging, an adopt and some undos run without it), with a `note`
///   that says so ([`RUNNING_UNTOLD`]);
/// - `undo`: an undo of it began; `ended`: its end, or its undo's, is journalled and only
///   `install\current.json` is left to retire;
/// - `step`: the step it stopped at, `{n, kind, target, state}`: the first one not done, or the next
///   one the undo reverses; `null` when none is left; `steps`: how many it has;
/// - `missing`: of the files it replaces that stay in their place, those not there now.
///
/// `next` names `op resume` and `undo`, each only where it goes on ([`ways_on`]), and only while
/// `running` is `false`: it is left out while a command runs and while that cannot be told, for a second
/// command would work on the same journal. A journal that cannot be read is `stopped_at.failure`.
pub(crate) fn stand(
    host: &dyn Host,
    paths: &Paths,
    operation_id: &str,
    images: Option<&[RunningImage]>,
) -> (Value, Option<Value>) {
    let operation = match Operation::load(host, paths, operation_id, InstallLocation::Status) {
        Ok(operation) => operation,
        Err(cause) => return (json!({"failure": cli_line::warning(&cause)}), None),
    };
    let journal = operation.journal();
    let ended = operation.ended();
    let step = if ended {
        None
    } else if journal.undo.is_some() {
        undo::reversed_steps(&journal.steps).next()
    } else {
        journal
            .steps
            .iter()
            .find(|step| matches!(step.state, StepState::Planned | StepState::Started))
    };
    let running = match observe::writer_lock(&paths.root) {
        Ok(WriterProbe::Busy) => Value::Bool(true),
        Ok(WriterProbe::Free(_)) if holds_the_lock(&operation) => Value::Bool(false),
        Ok(WriterProbe::Free(_)) => Value::Null,
        Err(failure) => json!({"failure": cli_line::warning(&failure)}),
    };
    let untold = running.is_null();
    let stopped = running.as_bool() == Some(false);
    let missing = journal
        .steps
        .iter()
        .filter(|step| replaces_in_place(step) && !paths.step(&step.target).exists())
        .map(|step| step.target.as_str())
        .collect::<Vec<_>>();
    let mut stopped_at = json!({
        "running": running,
        "undo": journal.undo.is_some(),
        "ended": ended,
        "step": step.map(|step| json!({
            "n": step.n,
            "kind": step.kind,
            "target": step.target,
            "state": step.state,
        })),
        "steps": journal.steps.len(),
        "missing": missing,
    });
    if untold {
        stopped_at["note"] = json!(RUNNING_UNTOLD);
    }
    let next = if stopped {
        ways_on(host, paths, &operation, images)
    } else {
        None
    };
    (stopped_at, next)
}

/// Whether the command that works on `operation` holds the writer lock from before its first step to
/// after its last: the operation's own by its kind, an undo of it as [`undo::holds_the_lock`] says.
fn holds_the_lock(operation: &Operation<'_>) -> bool {
    let journal = operation.journal();
    if journal.undo.is_some() {
        return undo::holds_the_lock(operation);
    }
    matches!(
        journal.kind,
        OperationKind::Update
            | OperationKind::Rollback
            | OperationKind::Start
            | OperationKind::ConfigReplace
            | OperationKind::PackPlace
            | OperationKind::VisionPlace
            | OperationKind::New
    )
}

/// Whether `step` swaps in a file over one that stays in its place.
fn replaces_in_place(step: &Step) -> bool {
    step.kind == StepKind::SwapFile
        && update::stays_in_place(&step.target)
        && step.intent.get("old").is_some_and(Value::is_string)
}

/// The commands that go on from the unfinished `operation`, as the rescue module's words. `op resume`
/// goes on with it, ends one whose end is journalled, and ends an undo only of a change that recovers
/// itself (`super::instance_hot`, `super::instance_binding`). `undo` takes back every other one, but
/// not: a configuration on its way back to the file it replaced, which would be moved under its own
/// return; a change already sent to the Runtime, which would be refused `change_applied`; an update or
/// a rollback while an actingd is among `images`, or they cannot be read, which would be refused
/// `runtime_running` or `processes_unreadable`; an update whose build started and whose way back an
/// interface edge refuses. Nor is `op resume` named while a file of a done swap is gone by another hand,
/// nor `undo` when that file is the one the root of an update is known by. `None` when neither goes on
/// now.
fn ways_on(
    host: &dyn Host,
    paths: &Paths,
    operation: &Operation<'_>,
    images: Option<&[RunningImage]>,
) -> Option<Value> {
    let journal = operation.journal();
    let ended = operation.ended();
    let undoing = journal.undo.is_some() && !ended;
    let changes_program = matches!(
        journal.kind,
        OperationKind::Update | OperationKind::Rollback
    );
    let held_up =
        changes_program && images.is_none_or(|images| images.iter().any(RunningImage::is_daemon));
    let itself = instance_hot::guarded(journal) || instance_binding::is_binding(journal);
    let returning = journal.kind == OperationKind::ConfigReplace && journal.rollback.is_some();
    let sent = !runner_change::of_runner(journal)
        && journal
            .steps
            .iter()
            .any(|step| step.kind == StepKind::ApplyChange && step.state != StepState::Planned);
    let one_way = || {
        changes_program
            && plan::load(paths, InstallLocation::Status)
                .is_ok_and(|loaded| undo::edges_refuse_undo(host, paths, &loaded, journal))
    };
    // A file another hand took, which no command puts back before it reads the root.
    let taken = !lacking(operation, InstallLocation::Status)
        .is_ok_and(|files| files.iter().all(|file| by_its_stop(journal, file)));
    let rootless = taken && changes_program && !paths.is_single_location();
    let mut next = Map::new();
    if (itself || !undoing) && !taken {
        next.insert("resume".to_owned(), json!(["op", "resume", operation.id()]));
    }
    if !(itself || held_up || rootless) && (undoing || !(ended || returning || sent || one_way())) {
        next.insert("undo".to_owned(), json!(["undo", operation.id()]));
    }
    (!next.is_empty()).then(|| Value::Object(next))
}
