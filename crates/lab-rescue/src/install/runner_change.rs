// SPDX-License-Identifier: AGPL-3.0-only

//! External runners E3 (`contracts/install-cli.md`, "Changing one external runner";
//! `contracts/runtime-interface.md`, "The external runners"): how a change of one external runner's
//! entry (`super::runner_edit`) takes effect in a running Runtime without a restart, and how it is
//! resumed and undone. The way is `instance add`'s (`super::instance_change`), shorter: no hold, no
//! pause of any instance, no device.
//!
//! - **Who is asked** ([`applies`]): a Runtime whose root's Runtime manifest declares
//!   `runtime-client` [`APPLY_REVISION`] or later. External runners L1: and, running or not, no runner
//!   is attached for one that declares less than `actingd-config` [`ATTACHMENT_REVISION`]
//!   ([`reads_attachment`]): it refuses a file whose runners name an application, so none is written.
//! - **The dry run** ([`dry_run`]), after check-config. The answer that only the external runners
//!   differ takes the hot path; so does the answer that nothing does (the file held a change that
//!   was never in effect and this one takes it back, or the reverse): the file is then swapped and
//!   nothing asked of the Runtime (`already_in_effect`). Every answer that needs a restart **stops
//!   the command** ([`DryRun::Stops`]): another instance or key of the file differs from what the
//!   Runtime uses, or the Runtime does not know the request. No restart follows by itself; the
//!   answer names `config replace` of the candidate, which a person chooses.
//! - **The operation**: one `config_replace` with no hold, S0 or guards: the candidate staged and
//!   swapped in (the live file kept as `.prev-<ms>`), then the step `apply_change` ([`planned`],
//!   [`apply_step`]): the apply of the new file's hash and one read of the Runtime's configuration
//!   facts with two checks: `config`, the new file is the one in use, and `external_runner`, the
//!   entry in effect is the one written, or there is none after a removal. A check that fails ends
//!   the operation `post_check_failed` naming it, the file kept.
//! - **The tasks a pause still holds** (External runners E4; `contracts/policy-suspension.md`, "A pair
//!   whose runs keep failing", *Released by its external runner*). A Runtime that takes a change
//!   releases the tasks that only waited for a runner it registers; one a rule paused stays paused.
//!   Every apply here, an undo's too, asks a Runtime that declares `runtime-client`
//!   [`PAUSED_TASKS_REVISION`] for those ([`apply`]), and the answer names them ([`PAUSED_TASKS`]), a
//!   person's to lift with `task lift`. Of an older one nothing is asked and nothing said of them.
//!   Since 0.12.195 `op resume` names them too ([`resumed_paused_tasks`]): those the apply it sent
//!   again answered; a change already in use, whose answer was lost, cannot be asked for them again
//!   (the Runtime refuses the apply of a file it uses), and `null` says that they are not known.
//! - **A refused apply** wrote nothing in the Runtime. The refusal is recorded first; then, unless
//!   the Runtime uses the new file after all, the file from before is put back and the operation
//!   ends `config_refused_by_target` caused by the refusal, for a runner a run uses
//!   (`external_runner_in_use`) with the instances of those runs as its own `aliases`. A file another
//!   hand put there since is left and named.
//! - **An apply with no answer** leaves the file and the step `started`: `op resume` ends a refusal
//!   that was recorded, checks the change when the new file is in use, and sends the apply again
//!   otherwise; with no Runtime answering it applies the stopped rule and is done unchecked (the
//!   next start reads the file).
//! - **Undo** ([`undo_applies`], [`undo_applied`]) is allowed after the apply too: the same made
//!   backwards is the state from before. The file is put back; when the answering Runtime uses the
//!   change (whichever way it came to: applied, or started on the file), or was sent it, the file
//!   from before is applied and checked. A change that was sent may still be being made while the
//!   Runtime shows the file from before, and would take effect after the undo; the apply of the undo
//!   waits its turn behind it. A Runtime that never took the change refuses that apply, which has
//!   nothing to change, and uses the file from before: that is the undo's end too. A runner in use
//!   refuses the undo: the change's file is swapped in again and the operation stands as it did.
//!   With no Runtime running only the file is put back. Since 0.12.195 what the Runtime uses is
//!   journalled before the undo's apply is first sent, so that an undo run again after an apply with
//!   no answer tells a Runtime that took the file from before then from one that never took the change
//!   ([`undo_applied`]).
//! - **A file from before that another hand put back** (the kept copy copied over it) needs no
//!   put-back (`config_swap::back_already`), here and after a refused apply: the rest is done as if
//!   the module had. An undo refused then leaves that file, with the Runtime on the change as it was,
//!   and passes once the runs that use the runner ended.

use super::config_swap::{self, Candidate, RUNNER_INPUT};
use super::deploy::StepEnd;
use super::files;
use super::host::Host;
use super::instance_change::{
    self, CONFIG, CONFIG_REPLACE, PUT_BACK, RESTART_PROBLEMS, RESUMED, VERIFIED, envelope,
    next_form, problem, refusal_record, resumed,
};
use super::journal::{Journal, Operation, PlannedStep, Step, StepKind, StepState};
use super::plan::{self, Loaded};
use super::runner_edit;
use super::runtime::{ChangeFailed, ConfigSeen};
use super::state::{KindLocation, Paths};
use crate::codes::{InstallLocation, InstallRefusal};
use actingcommand_contract::outcome::{CauseRelation, Outcome, OutcomeEnvelope};
use actingcommand_contract::{InstanceChange, InstanceChangeKind};
use actingcommand_runtime_client::ClientCode;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::path::Path;

/// The `runtime-client` revision whose `ApplyInstanceChange` takes a change of the external runners.
pub(crate) const APPLY_REVISION: u64 = 38;
/// External runners L1: the interface of the configuration file, its revision whose runners name the
/// application they are attached to (`kind`, `home`, `instance`), and the check of the edge a Runtime
/// that declares less fails.
const CONFIG_INTERFACE: &str = "actingd-config";
const ATTACHMENT_REVISION: u64 = 71;
const ATTACHMENT_EDGE_CHECK: &str = "runtime_reads_attachment";
/// External runners E4: the `runtime-client` revision whose `ApplyInstanceChange` is asked for the
/// tasks a pause still holds over a runner it registers.
const PAUSED_TASKS_REVISION: u64 = 40;
/// External runners E4: the member of the Runtime's answer, and of the command's, that names them.
pub(crate) const PAUSED_TASKS: &str = "paused_tasks";
/// The command of every outcome of an undo here.
const UNDO: InstallLocation = InstallLocation::Undo;
/// The check that the entry in effect is the one written.
const ENTRY: &str = "external_runner";
/// The member of the change's record that says the Runtime used what the file now says before the
/// file said so, so that nothing is asked of it.
pub(crate) const ALREADY: &str = "already_in_effect";
/// The member of the change's record and of the answers that names the other runners that take effect
/// with it (`runner_edit::Composed::also_takes_effect`).
pub(crate) const ALSO: &str = "also_takes_effect";
/// The member of the record of an apply the Runtime took: the change it answered.
const CHANGE: &str = "change";
/// The journal's inputs an undo of an applied change adds: what the Runtime answered its apply, or
/// the refusal it was taken back for.
const UNDO_APPLY: &str = "undo_apply";
const UNDO_REFUSED: &str = "undo_refused";
/// Since 0.12.195, members of `undo_apply`: whether the Runtime used the change when the undo's apply
/// was first sent, there from before it is sent; and, once an apply that was refused ended the undo,
/// what the undo answers as `applied` (`null` when it cannot be told).
const CHANGE_IN_EFFECT: &str = "change_in_effect";
const APPLIED: &str = "applied";

/// Whether the root's Runtime applies a change of the external runners.
pub(crate) fn applies(paths: &Paths) -> bool {
    instance_change::declares(paths, APPLY_REVISION)
}

/// External runners L1: whether the root's Runtime reads the members that attach a runner to an
/// application. One that does not refuses a file that names them whole, and so does its next start.
pub(crate) fn reads_attachment(paths: &Paths) -> bool {
    instance_change::declares_of(paths, CONFIG_INTERFACE, ATTACHMENT_REVISION)
}

/// External runners L1: the edge a runner is not attached by when [`reads_attachment`] says no.
pub(crate) fn attachment_edge(paths: &Paths) -> plan::Edge {
    instance_change::edge_at(
        paths,
        CONFIG_INTERFACE,
        ATTACHMENT_EDGE_CHECK,
        ATTACHMENT_REVISION,
    )
}

/// Whether `journal` is a change of an external runner's: its input says so.
pub(crate) fn of_runner(journal: &Journal) -> bool {
    journal.inputs.get(RUNNER_INPUT).is_some()
}

/// What the dry run decided.
pub(crate) enum DryRun {
    /// The hot path.
    Applies(InstanceChange),
    /// Only a restart would take the file: what the Runtime answered, or why that is no answer to
    /// go on with.
    Stops(Outcome),
}

/// The dry run of `candidate`, staged as `part` beside the configuration file, for the command
/// `command` (module documentation). Nothing is written. A refusal no restart mends is
/// `config_refused_by_target`, no answer `runtime_not_running`.
pub(crate) fn dry_run(
    host: &dyn Host,
    loaded: &Loaded,
    candidate: &Candidate,
    part: &str,
    command: InstallLocation,
) -> Result<DryRun, Outcome> {
    let config_sha256 = format!("sha256:{}", candidate.sha256);
    match host
        .runtime()
        .apply_instance_change(&loaded.state_root, &config_sha256, Some(part), true)
    {
        Ok(change)
            if matches!(
                change.kind,
                InstanceChangeKind::ExternalRunners | InstanceChangeKind::Unchanged
            ) =>
        {
            Ok(DryRun::Applies(change))
        }
        // An instance's change: the live file holds one that is not in effect.
        Ok(_) => Ok(DryRun::Stops(Outcome::new(
            ClientCode::RuntimeResultUnexpected,
        ))),
        Err(ChangeFailed::Refused(refused))
            if problem(&refused).is_some_and(|value| RESTART_PROBLEMS.contains(&value)) =>
        {
            Ok(DryRun::Stops(refused))
        }
        Err(ChangeFailed::Refused(refused)) => {
            Err(refused_by_target(command, &candidate.path, refused))
        }
        Err(ChangeFailed::Unsupported(unsupported)) => Ok(DryRun::Stops(unsupported)),
        Err(ChangeFailed::Unknown(cause)) => {
            Err(super::refusal(command, InstallRefusal::RuntimeNotRunning)
                .path(&loaded.state_root)
                .joined(CauseRelation::CausedBy, cause))
        }
    }
}

/// The apply of the configuration file whose hash is `config_sha256` by the Runtime of `state_root`,
/// asked for the tasks a pause still holds when it answers them (module documentation).
fn apply(
    host: &dyn Host,
    paths: &Paths,
    state_root: &Path,
    config_sha256: &str,
) -> Result<InstanceChange, ChangeFailed> {
    let runtime = host.runtime();
    if instance_change::declares(paths, PAUSED_TASKS_REVISION) {
        runtime.apply_runner_change(state_root, config_sha256)
    } else {
        runtime.apply_instance_change(state_root, config_sha256, None, false)
    }
}

/// The tasks the Runtime's answer in `record` (what the step `apply_change`, or an undo, recorded)
/// says a pause still holds; none when it names none.
pub(crate) fn paused_tasks(record: &Value) -> Option<Value> {
    record.get(CHANGE)?.get(PAUSED_TASKS).cloned()
}

/// Since 0.12.195: what `op resume` answers of the tasks a pause still holds over the runner the
/// change of the operation `operation_id` registered: those the Runtime's answer to a run of its apply
/// named, the resume's own or one before it; `null` when the Runtime uses the change and no run got
/// its answer, so that whether a pause holds one is not known. None for a removal, which registers
/// nothing, for a change no running Runtime was asked for or that was in effect before, and for a
/// Runtime that names no such task.
pub(crate) fn resumed_paused_tasks(
    host: &dyn Host,
    paths: &Paths,
    operation_id: &str,
) -> Option<Value> {
    let operation = Operation::load(host, paths, operation_id, InstallLocation::Status).ok()?;
    let journal = operation.journal();
    if !of_runner(journal) || journal.undo.is_some() || already(journal) {
        return None;
    }
    let step = apply_of(journal)?;
    let evidence = step.evidence.as_ref()?;
    let runs = evidence
        .get(RESUMED)
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    if let Some(answered) = std::iter::once(evidence)
        .chain(runs)
        .find(|run| run.get(CHANGE).is_some())
    {
        return paused_tasks(answered);
    }
    let registers = step
        .intent
        .get("entry_sha256")
        .is_some_and(|digest| !digest.is_null());
    // Checked in a running Runtime, that is: one that is gone ends the resume unchecked.
    let in_use = evidence.get(VERIFIED).is_some();
    (registers && in_use && instance_change::declares(paths, PAUSED_TASKS_REVISION))
        .then_some(Value::Null)
}

/// `config_refused_by_target` of `command` naming the file at `path`, caused by the Runtime's answer
/// `refused`; the instances a refusal names (the runs that use the runner) its own `aliases` too.
pub(crate) fn refused_by_target(
    command: InstallLocation,
    path: &Path,
    refused: Outcome,
) -> Outcome {
    let refusal = super::refusal(command, InstallRefusal::ConfigRefusedByTarget).path(path);
    let aliases = refused
        .value("aliases")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|alias| alias.as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    let refusal = if aliases.is_empty() {
        refusal
    } else {
        refusal.aliases(aliases)
    };
    refusal.joined(CauseRelation::CausedBy, refused)
}

/// The step `apply_change` of the operation that swaps `candidate` in for the change `record`
/// records, the configuration's swap its step `swap`.
pub(crate) fn planned(candidate: &Candidate, record: &Value, swap: usize) -> PlannedStep {
    let mut intent = json!({
        "config_sha256": format!("sha256:{}", candidate.sha256),
        "replaced_sha256": format!("sha256:{}", candidate.live_sha256),
        "external_runner": record.get("runner"),
        "entry_sha256": record.get("entry_sha256"),
        "swap": swap,
    });
    if record.get(ALREADY).and_then(Value::as_bool) == Some(true) {
        intent[ALREADY] = Value::Bool(true);
    }
    (StepKind::ApplyChange, "runtime".to_owned(), intent)
}

/// The intent members the step reads; the other (`replaced_sha256`) is the record's.
#[derive(Debug, Deserialize)]
struct ApplyIntent {
    config_sha256: String,
    external_runner: String,
    /// The digest of the entry the change leaves; none for a removal.
    entry_sha256: Option<String>,
    swap: usize,
    #[serde(default)]
    already_in_effect: bool,
}

/// Whether the Runtime that answered `config` uses the file whose hash is `config_sha256`.
fn uses(config: &ConfigSeen, config_sha256: &str) -> bool {
    config.selection.as_deref() == Some(config_sha256)
}

/// The digest of the entry `runner` in effect in the Runtime that answered `config`; none when it
/// has no such runner (or one whose value does not digest, which then matches none written).
fn entry_in_effect(config: &ConfigSeen, runner: &str) -> Option<String> {
    let entry = config.external_runners.as_ref()?.get(runner)?;
    Some(runner_edit::entry_sha256(entry).unwrap_or_default())
}

/// Runs the step `apply_change` `n` of `operation` (module documentation). A failure here is the
/// caller's `install_operation_interrupted`, the step left as it is.
pub(crate) fn apply_step(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
) -> Result<StepEnd, Outcome> {
    let intent: ApplyIntent = operation.intent(n)?;
    let state_root = loaded.state_root.as_path();
    let step = &operation.journal().steps[n - 1];
    if step.state != StepState::Started {
        // From here on the apply counts as sent.
        operation.start(n)?;
        if intent.already_in_effect {
            return verify(operation, n, state_root, &intent, json!({"sent": false}));
        }
        return send(operation, n, state_root, &intent, None);
    }
    // Begun before: sent, or perhaps sent. What the first run recorded stays; this run adds its own.
    let evidence = step.evidence.clone().unwrap_or_else(|| json!({}));
    if let Some(record) = refusal_record(&evidence) {
        let refused = serde_json::from_value::<OutcomeEnvelope>(record.clone())
            .map_err(|error| files::json_failure(&error))?
            .into_outcome();
        return refused_apply(operation, n, state_root, &intent, evidence, refused, true);
    }
    let host = operation.host();
    let runtime = host.runtime();
    if runtime.status(state_root)?.is_none() {
        super::launch::refuse_running(
            host,
            operation.paths(),
            state_root,
            InstallLocation::Resume,
        )?;
        let record = json!({"sent": false, "runtime_running": false});
        return Ok(StepEnd::Done(Some(resumed(evidence, record))));
    }
    let config = runtime.config(state_root, &operation.paths().root)?;
    if intent.already_in_effect || uses(&config, &intent.config_sha256) {
        let evidence = resumed(evidence, json!({"sent": false}));
        return verify(operation, n, state_root, &intent, evidence);
    }
    send(operation, n, state_root, &intent, Some(evidence))
}

/// The apply of `intent` sent by the step `n`: by its first run (`earlier` none) or by a later one
/// (`earlier` what the runs before recorded). An answered change is recorded and checked, a refusal
/// recorded before anything else and then ended; no answer that settles it is the caller's failure,
/// the step left `started`.
fn send(
    operation: &mut Operation<'_>,
    n: usize,
    state_root: &Path,
    intent: &ApplyIntent,
    earlier: Option<Value>,
) -> Result<StepEnd, Outcome> {
    let resuming = earlier.is_some();
    let record = |answer: Value| match &earlier {
        None => answer,
        Some(evidence) => resumed(evidence.clone(), answer),
    };
    let answered = apply(
        operation.host(),
        operation.paths(),
        state_root,
        &intent.config_sha256,
    );
    match answered {
        Ok(change) => {
            let evidence = record(json!({"sent": true, CHANGE: change}));
            operation.progress(n, evidence.clone())?;
            verify(operation, n, state_root, intent, evidence)
        }
        Err(ChangeFailed::Refused(refused)) => {
            let refusal = envelope(&refused)?;
            let evidence = record(json!({"sent": true, "refused": refusal}));
            operation.progress(n, evidence.clone())?;
            refused_apply(
                operation, n, state_root, intent, evidence, refused, resuming,
            )
        }
        Err(ChangeFailed::Unsupported(cause) | ChangeFailed::Unknown(cause)) => Err(cause),
    }
}

/// One read of the Runtime's configuration facts after the change, two checks (module
/// documentation); the step done with `evidence` and what they read, or the operation ended
/// `post_check_failed` naming the checks that failed. Of a change that was in effect already the
/// file's own check is not made: the Runtime keeps naming the file it read.
fn verify(
    operation: &mut Operation<'_>,
    n: usize,
    state_root: &Path,
    intent: &ApplyIntent,
    mut evidence: Value,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let config = operation
        .host()
        .runtime()
        .config(state_root, &operation.paths().root)?;
    let entry = entry_in_effect(&config, &intent.external_runner);
    let failed = failed_checks([
        (
            CONFIG,
            intent.already_in_effect || uses(&config, &intent.config_sha256),
        ),
        (ENTRY, entry == intent.entry_sha256),
    ]);
    evidence[VERIFIED] = json!({
        "selection": config.selection,
        "entry_sha256": entry,
        "failed": failed,
    });
    if failed.is_empty() {
        return Ok(StepEnd::Done(Some(evidence)));
    }
    operation.close_with_end(n, evidence);
    let mut members = Map::new();
    members.insert("failed_checks".to_owned(), json!(failed));
    Ok(StepEnd::Ends(
        super::refusal(command, InstallRefusal::PostCheckFailed)
            .external_runner(intent.external_runner.clone())
            .count(failed.len()),
        members,
    ))
}

/// The names of the checks that did not pass.
fn failed_checks(checks: [(&'static str, bool); 2]) -> Vec<&'static str> {
    checks
        .iter()
        .filter(|(_, passed)| !passed)
        .map(|(name, _)| *name)
        .collect()
}

/// The apply refused (`refused`, which `evidence` records on disk already): the end of the module's
/// documentation. `resuming`: as `op resume`. A refusal the restart path answers, met only when the
/// file or the Runtime changed since the dry run, names `config replace` of the candidate, which is
/// its part again.
fn refused_apply(
    operation: &mut Operation<'_>,
    n: usize,
    state_root: &Path,
    intent: &ApplyIntent,
    mut evidence: Value,
    refused: Outcome,
    resuming: bool,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let host = operation.host();
    let runtime = host.runtime();
    if runtime.status(state_root)?.is_some() {
        let config = runtime.config(state_root, &operation.paths().root)?;
        if uses(&config, &intent.config_sha256) {
            return verify(operation, n, state_root, intent, evidence);
        }
    } else {
        let location = if resuming {
            InstallLocation::Resume
        } else {
            command
        };
        super::launch::refuse_running(host, operation.paths(), state_root, location)?;
    }
    let refusal = refused_by_target(command, &operation.paths().config(), refused.clone())
        .external_runner(intent.external_runner.clone());
    if let Some(found) = config_swap::replaced(operation, intent.swap)? {
        evidence[PUT_BACK] = Value::Bool(false);
        operation.close_with_end(n, evidence);
        return Ok(StepEnd::Ends(
            refusal.joined(CauseRelation::Related, found),
            Map::new(),
        ));
    }
    let undone = operation
        .journal()
        .steps
        .get(intent.swap.saturating_sub(1))
        .is_some_and(|step| step.state == StepState::Undone);
    if !undone {
        if !config_swap::back_already(operation, intent.swap)? {
            config_swap::put_back(operation, intent.swap)
                .map_err(|failure| failure.joined(CauseRelation::CausedBy, refused.clone()))?;
        }
        operation.undone(intent.swap, Some(json!({"put_back": true})))?;
        host.after_undone(operation.id(), intent.swap)?;
    }
    evidence[PUT_BACK] = Value::Bool(true);
    operation.close_with_end(n, evidence);
    let mut members = Map::new();
    if problem(&refused).is_some_and(|value| RESTART_PROBLEMS.contains(&value))
        && let Some(file) = operation
            .journal()
            .inputs
            .get("file")
            .and_then(Value::as_str)
    {
        next_form(
            &mut members,
            CONFIG_REPLACE,
            json!(["config", "replace", file]),
        );
    }
    Ok(StepEnd::Ends(refusal, members))
}

/// What an undo reads of the change's journal.
struct Change {
    /// The hashes of the change's file and of the one from before it (`sha256:<hex>`).
    new: String,
    old: String,
    runner: String,
    /// The digest of the entry from before the change; none when there was none.
    old_entry: Option<String>,
    /// The configuration's swap step.
    swap: usize,
}

impl Change {
    /// The change `operation` journals; one that does not say it is a journal this build did not
    /// write (`state_invalid`).
    fn of(operation: &Operation<'_>) -> Result<Self, Outcome> {
        let journal = operation.journal();
        let input = |name: &str| journal.inputs.get(name).and_then(Value::as_str);
        let record = journal.inputs.get(RUNNER_INPUT);
        let recorded = |name: &str| {
            record
                .and_then(|record| record.get(name))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let swap = journal
            .steps
            .iter()
            .find(|step| step.kind == StepKind::SwapFile)
            .map(|step| step.n);
        match (
            input("config_sha256"),
            input("replaced_sha256"),
            recorded("runner"),
            swap,
        ) {
            (Some(new), Some(old), Some(runner), Some(swap)) => Ok(Self {
                new: new.to_owned(),
                old: old.to_owned(),
                runner,
                old_entry: recorded("replaced_entry_sha256"),
                swap,
            }),
            _ => Err(super::journal::state_invalid(
                UNDO,
                operation.paths().journal(operation.id()),
                None,
            )),
        }
    }
}

/// Whether the undo of the change `operation` journals also applies the file from before to the
/// Runtime of `state_root`, judged under the writer lock and before anything is written: it does
/// when the answering Runtime uses the change's file, or was sent it and did not refuse it, whatever
/// it shows now (module documentation). It does not for a change the Runtime had in effect before the
/// file did, which asked nothing of it: the file from before was not the one in effect. A
/// configuration file that is neither the change's nor the one from before is another hand's:
/// `config_base_changed`. With no Runtime answering, and for one that takes no change of the external
/// runners, the stopped rule. A status or facts that cannot be read are `processes_unreadable`.
pub(crate) fn undo_applies(operation: &Operation<'_>, state_root: &Path) -> Result<bool, Outcome> {
    let change = Change::of(operation)?;
    let journal = operation.journal();
    let paths = operation.paths();
    let live = paths.config();
    let holds = |sha256: &str| {
        config_swap::file_is(
            &live,
            Some(sha256.strip_prefix("sha256:").unwrap_or(sha256)),
        )
    };
    let swapped = matches!(
        journal.steps[change.swap - 1].state,
        StepState::Started | StepState::Done
    );
    if swapped && live.exists() && !holds(&change.new) && !holds(&change.old) {
        return Err(super::refusal(UNDO, InstallRefusal::ConfigBaseChanged)
            .path(&live)
            .install_operation_id(operation.id()));
    }
    let unreadable =
        |cause: Outcome| super::refusal(UNDO, InstallRefusal::ProcessesUnreadable).caused_by(cause);
    let host = operation.host();
    let runtime = host.runtime();
    if runtime.status(state_root).map_err(unreadable)?.is_none() {
        super::launch::refuse_running(host, paths, state_root, UNDO)?;
        return Ok(false);
    }
    let config = runtime
        .config(state_root, &paths.root)
        .map_err(unreadable)?;
    // Since 0.12.195 the undo of a change made while none ran, begun before: its own apply may be all
    // that was ever sent.
    let begun = undo_apply(journal).is_some();
    let applied = !already(journal) && (uses(&config, &change.new) || sent(journal) || begun);
    if applied && !applies(paths) {
        super::launch::refuse_running(host, paths, state_root, UNDO)?;
    }
    Ok(applied)
}

/// The step `apply_change` of `journal`; none for a change made while no Runtime ran.
fn apply_of(journal: &Journal) -> Option<&Step> {
    journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::ApplyChange)
}

/// Whether the Runtime used what `journal`'s change makes of the file before the file did.
fn already(journal: &Journal) -> bool {
    apply_of(journal)
        .and_then(|step| step.intent.get(ALREADY))
        .and_then(Value::as_bool)
        == Some(true)
}

/// Whether the apply of `journal`'s change was sent, or perhaps sent, and not refused.
fn sent(journal: &Journal) -> bool {
    apply_of(journal).is_some_and(|step| {
        matches!(step.state, StepState::Started | StepState::Done)
            && !step
                .evidence
                .as_ref()
                .is_some_and(instance_change::not_applied)
    })
}

/// The undo, begun, of a change the Runtime of `state_root` uses or was sent ([`undo_applies`]): the
/// file from before put back, unless another hand did, applied, and checked as a change is; what the
/// Runtime answered is the journal's input `undo_apply`, the change it made kept there by an undo run
/// again. Refused, the change's file is swapped in again (a file another hand put back stays), the
/// undo withdrawn and the refusal (`config_refused_by_target` of `install_undo`) the command's, kept
/// as the input `undo_refused`. Every other failure leaves the undo under way: `undo` again goes on
/// from there.
///
/// Since 0.12.195 `undo_apply` is there before the apply is first sent, with what the Runtime used
/// then ([`CHANGE_IN_EFFECT`]). An undo run again whose apply is refused, the Runtime on the file from
/// before, reads there what became of the one with no answer: a Runtime that used the change took that
/// file since, by that apply or by a start; one that did not show the change then may have been still
/// making it, and took the file back, or may never have had it, which nothing tells apart.
pub(crate) fn undo_applied(
    operation: &mut Operation<'_>,
    state_root: &Path,
) -> Result<(), Outcome> {
    let change = Change::of(operation)?;
    let host = operation.host();
    let runtime = host.runtime();
    let root = operation.paths().root.clone();
    let by_hand = config_swap::back_already(operation, change.swap)
        .map_err(|cause| operation.interrupted(cause))?;
    if !by_hand {
        config_swap::put_back(operation, change.swap)
            .map_err(|cause| operation.interrupted(cause))?;
    }
    let read = |operation: &Operation<'_>| {
        runtime
            .config(state_root, &root)
            .map_err(|cause| operation.interrupted(cause))
    };
    // What the runs of this undo before this one left; none in its first.
    let earlier = undo_apply(operation.journal()).cloned();
    if earlier.is_none() {
        let in_effect = uses(&read(operation)?, &change.new);
        operation
            .set_input(
                UNDO_APPLY,
                json!({"sent": true, CHANGE_IN_EFFECT: in_effect}),
            )
            .map_err(|cause| operation.interrupted(cause))?;
    }
    let record = match apply(host, operation.paths(), state_root, &change.old) {
        Ok(applied) => json!({"sent": true, CHANGE: applied}),
        Err(ChangeFailed::Refused(refused)) => {
            let refusal = envelope(&refused).map_err(|cause| operation.interrupted(cause))?;
            if !uses(&read(operation)?, &change.old) {
                if !by_hand {
                    config_swap::swap_again(operation, change.swap)
                        .map_err(|cause| operation.interrupted(cause))?;
                }
                // The next undo begins anew: what the Runtime uses by then is another matter.
                operation
                    .set_input(UNDO_REFUSED, refusal)
                    .and_then(|()| operation.set_input(UNDO_APPLY, Value::Null))
                    .and_then(|()| operation.withdraw_undo())
                    .map_err(|cause| operation.interrupted(cause))?;
                return Err(
                    refused_by_target(UNDO, &operation.paths().config(), refused)
                        .external_runner(change.runner)
                        .install_operation_id(operation.id()),
                );
            }
            let taken = match &earlier {
                // The first apply of this undo: the Runtime never took the change.
                None => Value::Bool(false),
                Some(earlier) => match earlier.get(APPLIED) {
                    Some(told) => told.clone(),
                    None if earlier.get(CHANGE_IN_EFFECT) == Some(&Value::Bool(true)) => {
                        Value::Bool(true)
                    }
                    None => Value::Null,
                },
            };
            json!({"sent": true, "refused": refusal, APPLIED: taken})
        }
        Err(ChangeFailed::Unsupported(cause) | ChangeFailed::Unknown(cause)) => {
            return Err(operation.interrupted(cause));
        }
    };
    // An undo that stopped after the Runtime took the file is refused its second apply, which has
    // nothing to change; what the first one did stays the record.
    if !took_back(operation.journal()) {
        operation
            .set_input(UNDO_APPLY, record)
            .map_err(|cause| operation.interrupted(cause))?;
    }
    let config = read(operation)?;
    let failed = failed_checks([
        (CONFIG, uses(&config, &change.old)),
        (
            ENTRY,
            entry_in_effect(&config, &change.runner) == change.old_entry,
        ),
    ]);
    if failed.is_empty() {
        return Ok(());
    }
    Err(operation.interrupted(
        super::refusal(UNDO, InstallRefusal::PostCheckFailed)
            .external_runner(change.runner)
            .count(failed.len()),
    ))
}

/// What the undo of the change `journal` records journalled of its apply; none before it began one.
fn undo_apply(journal: &Journal) -> Option<&Value> {
    journal
        .inputs
        .get(UNDO_APPLY)
        .filter(|record| !record.is_null())
}

/// Whether a running Runtime answered the undo of the change `journal` records that it took the file
/// from before.
fn took_back(journal: &Journal) -> bool {
    undo_apply(journal).is_some_and(|record| record.get(CHANGE).is_some())
}

/// The undo's answer of the change `journal` records: the runner, what had been done to it, and
/// whether a running Runtime took the file from before (`applied`; none runs otherwise, or none had
/// taken the change; since 0.12.195 `null` when that is not known: an apply of the undo got no answer,
/// and what the Runtime uses since, or that none runs any more, does not say). One that did still has
/// the other runners that took effect with the change, which that file has too: they are named as the
/// change's answer named them; External runners E4: and so are the tasks a pause still holds over a
/// runner that file registers again.
pub(crate) fn undone(journal: &Journal) -> Value {
    let record = journal.inputs.get(RUNNER_INPUT);
    let recorded = |name: &str| record.and_then(|record| record.get(name)).cloned();
    let applied = match undo_apply(journal) {
        None => Value::Bool(false),
        Some(_) if took_back(journal) => Value::Bool(true),
        Some(record) => record.get(APPLIED).cloned().unwrap_or(Value::Null),
    };
    let taken = applied == Value::Bool(true);
    let mut undone = json!({
        "runner": recorded("runner"),
        "undone": recorded("action"),
        APPLIED: applied,
    });
    if let Some(also) = recorded(ALSO).filter(|_| taken) {
        undone[ALSO] = also;
    }
    if let Some(paused) = undo_apply(journal).and_then(paused_tasks) {
        undone[PAUSED_TASKS] = paused;
    }
    undone
}
