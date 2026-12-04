// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-2 (the coordinator's rulings 27 to 31 on board #513; `contracts/install-cli.md`,
//! "Without a restart"; `contracts/runtime-interface.md`, "Changing one instance while the Runtime
//! runs"): the rescue module's `instance add` while a Runtime runs that applies an added instance
//! (`ApplyInstanceChange`, `runtime-client` 21), without a hold, a pause of another instance, a
//! shutdown or a start.
//!
//! - **Who is asked** ([`applies`]): a Runtime whose root's Runtime manifest declares
//!   `runtime-client` 21 or later. The module reads no revision from the Runtime itself (its
//!   `runtime-info` carries none); a declaration below 21, or one that cannot be read, keeps the
//!   restart path as it was.
//! - **The dry run** ([`dry_run`]): after check-config, the candidate's part and hash. The answer
//!   "this one instance added" takes the hot path; a refusal whose `instance_change_problem` is
//!   `not_single_instance`, `subsystems_changed` or `unsupported_change` ([`RESTART_PROBLEMS`])
//!   the restart path, unchanged; every other refusal refuses the command
//!   (`config_refused_by_target`, the Runtime's refusal as its cause) and a dry run with no answer
//!   (`runtime_not_running`, the client's failure as its cause), each before anything is held,
//!   swapped or journalled.
//! - **The operation**: one `config_replace` with no hold, S0 or guards: the candidate staged (it
//!   is the part), swapped in (the live file kept as `.prev-<ms>`), then the step `apply_change`
//!   ([`planned`], [`apply_step`]): the apply of the new file's hash, and after it one read of the
//!   Runtime's status and configuration facts with three checks (ruling 30): the alias registered
//!   (`bindings`), held by `instance.added` (`pauses`, judged of a registered instance), and
//!   `config.selection` the new file's hash (`config`). A check that fails ends the operation
//!   `post_check_failed` (`alias`, `count`, `failed_checks`); the file stays (the Runtime applied
//!   it).
//! - **A refused apply** (ruling 28): the Runtime wrote nothing. Its configuration in use is read
//!   first: the new file already (a Runtime that came up on it) is the change applied, checked as
//!   above; otherwise the swap is put back (`config_swap::put_back`: only the operation's own file
//!   is replaced) and the operation ends `config_refused_by_target`, the refusal its cause; the
//!   command takes the restart path when the problem is one of [`RESTART_PROBLEMS`].
//! - **An apply with no answer** (ruling 28): nothing is moved and the step stays `started`, the
//!   operation `install_operation_interrupted`. `op resume` of such a step (ruling 29) reads the
//!   Runtime first: none answering, the stopped rule and the step done (the Runtime's next start
//!   reads the new file, whose entry starts paused); the new file in use, the checks above, no
//!   apply; otherwise the apply is sent again.
//! - **Undo** ([`undo_refused`], ruling 29): before the apply is sent the swap is put back as any
//!   swap; once it is sent (answered or not), and unless a refusal put the file back, the undo is
//!   refused `change_applied` (`alias`): only removing the instance takes it back.

use super::config_swap::Candidate;
use super::deploy::StepEnd;
use super::files;
use super::host::Host;
use super::journal::{Journal, Operation, PlannedStep, StepKind, StepState};
use super::manifest::{self, Half};
use super::plan::Loaded;
use super::runtime::{ChangeFailed, ConfigSeen};
use super::state::{KindLocation, Paths};
use crate::codes::{InstallLocation, InstallRefusal};
use actingcommand_contract::outcome::{CauseRelation, Detail, Outcome};
use actingcommand_contract::{INSTANCE_ADDED_PAUSE_REASON, InstanceChange, InstanceChangeKind};
use actingcommand_runtime_client::ClientCode;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::path::Path;

/// The `runtime-client` revision of `ApplyInstanceChange`.
pub(crate) const APPLY_REVISION: u64 = 21;
/// The interface whose declaration says which revisions a Runtime serves.
const CLIENT_INTERFACE: &str = "runtime-client";
/// The problems of a refused change that the restart path answers (ruling 27): a change of more
/// than one instance, of the subsystems, or one this Runtime does not apply (a handset, an
/// installed Runtime, a Runtime that serves the dry run alone).
pub(crate) const RESTART_PROBLEMS: [&str; 3] = [
    "not_single_instance",
    "subsystems_changed",
    "unsupported_change",
];
/// The Runtime's code of a refused change, and the value that says why.
const CHANGE_REFUSED: &str = "instance_change_refused";
const CHANGE_PROBLEM: &str = "instance_change_problem";
/// The three checks after an apply (ruling 30), named as the restart path's post-start rows that
/// judge the same: the alias registered, its pause, the configuration the Runtime uses.
const BINDINGS: &str = "bindings";
const PAUSES: &str = "pauses";
const CONFIG: &str = "config";

/// Whether the root's Runtime applies an added instance: its Runtime manifest declares
/// `runtime-client` [`APPLY_REVISION`] or later. A manifest or a declaration that cannot be read
/// says no.
pub(crate) fn applies(paths: &Paths) -> bool {
    manifest::read_manifest(&paths.root.join(Half::Runtime.dir()))
        .ok()
        .and_then(|manifest| manifest.speaks())
        .and_then(|speaks| speaks.get(CLIENT_INTERFACE).copied())
        .is_some_and(|[_, max]| max >= APPLY_REVISION)
}

/// The problem of a refused change in `outcome` (it, or a cause below it) when the restart path
/// answers it ([`RESTART_PROBLEMS`]).
pub(crate) fn restart_problem(outcome: &Outcome) -> Option<&str> {
    if outcome.code().as_str() == CHANGE_REFUSED {
        return outcome
            .value(CHANGE_PROBLEM)
            .and_then(Value::as_str)
            .filter(|problem| RESTART_PROBLEMS.contains(problem));
    }
    outcome
        .causes()
        .iter()
        .find_map(|link| restart_problem(link.outcome()))
}

/// What the dry run decided.
pub(crate) enum DryRun {
    /// The Runtime takes the candidate as the one instance added: the hot path.
    Applies(InstanceChange),
    /// The Runtime refused it with a problem of [`RESTART_PROBLEMS`]: the restart path; its
    /// refusal.
    Restart(Outcome),
}

/// The id an answer names, as the configuration spells it.
fn id_text(change: &InstanceChange) -> Option<String> {
    change
        .instance_id
        .as_ref()
        .and_then(|id| serde_json::to_value(id).ok())
        .and_then(|id| id.as_str().map(str::to_owned))
}

/// Whether `change` is the addition `added` records (`instance_add`'s record): its alias and id.
fn names_added(change: &InstanceChange, added: &Value) -> bool {
    change.kind == InstanceChangeKind::Add
        && change.instance_alias.as_deref() == added.get("alias").and_then(Value::as_str)
        && id_text(change).as_deref() == added.get("instance_id").and_then(Value::as_str)
}

/// The dry run of `candidate`, staged as `part` beside the configuration file, for the instance
/// `added` records, as the command `command` (module documentation). Nothing is written.
pub(crate) fn dry_run(
    host: &dyn Host,
    loaded: &Loaded,
    candidate: &Candidate,
    part: &str,
    added: &Value,
    command: InstallLocation,
) -> Result<DryRun, Outcome> {
    let config_sha256 = format!("sha256:{}", candidate.sha256);
    let refused_by_target = |cause: Outcome| {
        super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
            .path(&candidate.path)
            .joined(CauseRelation::CausedBy, cause)
    };
    match host
        .runtime()
        .apply_instance_change(&loaded.state_root, &config_sha256, Some(part), true)
    {
        Ok(change) if names_added(&change, added) => Ok(DryRun::Applies(change)),
        // Another change than the one composed: the configuration in use is not the one the
        // candidate was composed from.
        Ok(_) => Err(refused_by_target(Outcome::new(
            ClientCode::RuntimeResultUnexpected,
        ))),
        Err(ChangeFailed::Refused(refused)) if restart_problem(&refused).is_some() => {
            Ok(DryRun::Restart(refused))
        }
        Err(ChangeFailed::Refused(refused)) => Err(refused_by_target(refused)),
        Err(ChangeFailed::Unknown(cause)) => {
            Err(super::refusal(command, InstallRefusal::RuntimeNotRunning)
                .path(&loaded.state_root)
                .joined(CauseRelation::CausedBy, cause))
        }
    }
}

/// The step `apply_change` of the operation that swaps `candidate` in for the instance `added`
/// records, the configuration's swap its step `swap`.
pub(crate) fn planned(candidate: &Candidate, added: &Value, swap: usize) -> PlannedStep {
    (
        StepKind::ApplyChange,
        "runtime".to_owned(),
        json!({
            "config_sha256": format!("sha256:{}", candidate.sha256),
            "replaced_sha256": format!("sha256:{}", candidate.live_sha256),
            "alias": added.get("alias"),
            "instance_id": added.get("instance_id"),
            "swap": swap,
        }),
    )
}

/// The intent members the step reads; the others (`replaced_sha256`, `instance_id`) are the
/// record's.
#[derive(Debug, Deserialize)]
struct ApplyIntent {
    config_sha256: String,
    alias: String,
    swap: usize,
}

/// Whether a journal is a hot one: it has a step `apply_change`.
pub(crate) fn is_hot(journal: &Journal) -> bool {
    journal
        .steps
        .iter()
        .any(|step| step.kind == StepKind::ApplyChange)
}

/// Whether the Runtime uses the file the step applies.
fn selected(config: &ConfigSeen, intent: &ApplyIntent) -> bool {
    config.selection.as_deref() == Some(intent.config_sha256.as_str())
}

/// An outcome as a step's evidence keeps it: its full envelope.
fn envelope(outcome: &Outcome) -> Result<Value, Outcome> {
    serde_json::to_value(outcome.envelope(Detail::Full))
        .map_err(|error| files::json_failure(&error))
}

/// Runs the step `apply_change` `n` of `operation` (module documentation). A failure here (a read
/// of the Runtime that fails, an apply with no answer, a swap that cannot be put back) is the
/// caller's `install_operation_interrupted`, the step left as it is.
pub(crate) fn apply_step(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
) -> Result<StepEnd, Outcome> {
    let intent: ApplyIntent = operation.intent(n)?;
    let host = operation.host();
    let runtime = host.runtime();
    let state_root = loaded.state_root.as_path();
    if operation.journal().steps[n - 1].state == StepState::Started {
        // Ruling 29: begun before, so sent or perhaps sent; the Runtime's state decides.
        if runtime.status(state_root)?.is_none() {
            // No Runtime answers: its next start reads the new file, whose entry starts paused.
            super::launch::refuse_running(
                host,
                operation.paths(),
                state_root,
                InstallLocation::Resume,
            )?;
            return Ok(StepEnd::Done(Some(
                json!({"sent": false, "runtime_running": false}),
            )));
        }
        if selected(&runtime.config(state_root)?, &intent) {
            return verify(operation, n, state_root, &intent, json!({"sent": false}));
        }
    } else {
        // From here on the apply counts as sent.
        operation.start(n)?;
    }
    match runtime.apply_instance_change(state_root, &intent.config_sha256, None, false) {
        Ok(change) => {
            let evidence = json!({"sent": true, "change": change});
            operation.progress(n, evidence.clone())?;
            verify(operation, n, state_root, &intent, evidence)
        }
        Err(ChangeFailed::Refused(refused)) => {
            refused_apply(operation, n, state_root, &intent, refused)
        }
        Err(ChangeFailed::Unknown(cause)) => Err(cause),
    }
}

/// Ruling 30: one read of the Runtime after the change, three checks; the step done with
/// `evidence` and what they read, or the operation ended `post_check_failed` naming the checks that
/// failed. A read that fails leaves the step for `op resume`.
fn verify(
    operation: &mut Operation<'_>,
    n: usize,
    state_root: &Path,
    intent: &ApplyIntent,
    mut evidence: Value,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let runtime = operation.host().runtime();
    let seen = runtime.status(state_root)?.ok_or_else(|| {
        super::refusal(command, InstallRefusal::RuntimeNotRunning).path(state_root)
    })?;
    let config = runtime.config(state_root)?;
    let instance = seen.instance(&intent.alias);
    let pause = instance
        .and_then(|instance| instance.pause.as_ref())
        .map(|pause| pause.reason.as_str().to_owned());
    // Each check names its own fault: the pause is judged of a registered instance alone.
    let checks = [
        (BINDINGS, instance.is_some()),
        (
            PAUSES,
            instance.is_none() || pause.as_deref() == Some(INSTANCE_ADDED_PAUSE_REASON),
        ),
        (CONFIG, selected(&config, intent)),
    ];
    let failed = checks
        .iter()
        .filter(|(_, passed)| !passed)
        .map(|(name, _)| *name)
        .collect::<Vec<_>>();
    evidence["verified"] = json!({
        "registered": instance.is_some(),
        "pause": pause,
        "selection": config.selection,
        "failed": failed,
    });
    if failed.is_empty() {
        return Ok(StepEnd::Done(Some(evidence)));
    }
    operation.close_with_end(n, evidence);
    let refusal = super::refusal(command, InstallRefusal::PostCheckFailed)
        .alias(intent.alias.clone())
        .count(failed.len());
    let mut members = Map::new();
    members.insert("failed_checks".to_owned(), json!(failed));
    Ok(StepEnd::Ends(refusal, members))
}

/// Ruling 28: the apply refused (`refused`), so the Runtime wrote nothing. The new file already in
/// use is the change applied ([`verify`]); otherwise the configuration's swap is put back, recorded
/// undone, and the operation ends `config_refused_by_target` caused by the refusal.
fn refused_apply(
    operation: &mut Operation<'_>,
    n: usize,
    state_root: &Path,
    intent: &ApplyIntent,
    refused: Outcome,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let refusal_record = envelope(&refused)?;
    if selected(&operation.host().runtime().config(state_root)?, intent) {
        return verify(
            operation,
            n,
            state_root,
            intent,
            json!({"sent": true, "refused": refusal_record}),
        );
    }
    super::config_swap::put_back(operation, intent.swap)
        .map_err(|failure| failure.joined(CauseRelation::CausedBy, refused.clone()))?;
    operation.undone(intent.swap, Some(json!({"put_back": true})))?;
    operation.close_with_end(
        n,
        json!({"sent": true, "refused": refusal_record, "put_back": true}),
    );
    let refusal = super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
        .path(operation.paths().config())
        .joined(CauseRelation::CausedBy, refused);
    Ok(StepEnd::Ends(refusal, Map::new()))
}

/// The refusal of the undo of `operation` once its apply was sent, answered or not (ruling 29):
/// `change_applied` with the instance's `alias`; `None` before it was sent, after a refusal put
/// the file back, or for an operation with no apply.
pub(crate) fn undo_refused(operation: &Operation<'_>) -> Option<Outcome> {
    let step = operation
        .journal()
        .steps
        .iter()
        .find(|step| step.kind == StepKind::ApplyChange)?;
    let put_back = step
        .evidence
        .as_ref()
        .and_then(|evidence| evidence.get("put_back"))
        .and_then(Value::as_bool)
        == Some(true);
    let sent = match step.state {
        StepState::Started => true,
        StepState::Done => !put_back,
        StepState::Planned | StepState::Undone => false,
    };
    sent.then(|| {
        let alias = step
            .intent
            .get("alias")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        super::refusal(InstallLocation::Undo, InstallRefusal::ChangeApplied)
            .install_operation_id(operation.id())
            .alias(alias)
    })
}

/// What the step `apply_change` of the operation `operation_id` recorded (`null` when its journal
/// cannot be read or has none).
pub(crate) fn applied(host: &dyn Host, paths: &Paths, operation_id: &str) -> Value {
    Operation::load(host, paths, operation_id, InstallLocation::Status)
        .ok()
        .and_then(|operation| {
            operation
                .journal()
                .steps
                .iter()
                .find(|step| step.kind == StepKind::ApplyChange)
                .and_then(|step| step.evidence.clone())
        })
        .unwrap_or(Value::Null)
}
