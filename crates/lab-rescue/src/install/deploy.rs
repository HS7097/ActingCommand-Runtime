// SPDX-License-Identifier: AGPL-3.0-only

//! The formal stop, the installer's start, the hold's release and the composite update
//! (Workflow #421 INST-2; `contracts/install-cli.md`, "Formal stop, start and the hold"; #421
//! deploy design §4, §8 S2; Alice's decisions 74 A and 75 as changed on 10-27):
//!
//! - `install stop --root R --hold <reason> [--known-pause ALIAS=REASON]... [--ack-guard <id>]...`
//!   journals S0 and what the hold defers, holds and drains, closes (`request-shutdown`) and
//!   reads S0's ledger head.
//! - `install start --root R [--ack-guard <id>]...` starts the root's Runtime (`launch`) and runs
//!   the post-start checks (`postcheck`) against the S0 of the operation that stopped it; a
//!   mismatch is the caveat `post_check_mismatch`.
//! - `install release-hold --root R --reason <reason>` resumes only the instances paused with
//!   exactly that reason and hands the deferred work back (`hold`).
//! - `install guards --root R --for stop|start [--hold <reason>] [--known-pause …]...` reports
//!   the guards and changes nothing.
//! - `install update apply … --stop --hold <reason> [--known-pause …]... [--start]
//!   [--ack-guard <id>]... [--detach]` is one operation: the hold, the close, the update's steps,
//!   the start and the post-start checks, and the release unless `install.hold_after_start`
//!   keeps the hold. **Between the new start and the resume** (decision 74 A) a failed
//!   fail-class check, or a start that ended, rolls the update back by itself. The rollback's
//!   steps are journalled before anything acts (fix round 1, review S2 H2): the new Runtime's
//!   close, the reversal, the previous build's start and checks, and the release of the hold
//!   (when its checks passed); the command ends refused `deploy_rolled_back`. The rollback gate
//!   toward the previous build (with this operation's S0) is evaluated before the new Runtime
//!   closes (Workflow #421 6441776975, P12): when it fails nothing is closed, the new build, its
//!   Runtime and the hold stay, and the command ends `rollback_gate_failed`. After the resume
//!   nothing rolls back by itself. `--detach` runs the same command again through the watchdog's
//!   manual-run method and answers at once.
//!
//! A stop or composite refused before it changed a file releases the hold it took (fix round 1,
//! review S2 M4) and still ends refused; one that already closed the Runtime names `install
//! start` in `next`. Every answer reports the idle wakes the Runtime derives again
//! (`idle_wakes_rederived`), never silently (review S2 M6). HOLD-WAIT: the hold's drains stop no
//! run, so no answer reports runs cut (`runs_not_continued` is gone); a run still in flight at the
//! end of a drain's time fails the pause step (`runtime_stop_failed` caused by
//! `scheduling_pause_drain_incomplete`) before anything changed, and the hold is handed back.
//! Every step is journalled and resumable (`install resume`); nothing is killed, and nothing is
//! deleted but by the `prune` step that ends an update that succeeded (#503 INST-KEEP).
//!
//! Workflow #434 LAB-3 fix 1: with the rescue face ([`super::Face::Rescue`]) a hold refuses a
//! reason an instance shows (`hold_not_owned`), keeps a global pause, records the pauses it set
//! (`own_pauses`), releases only those ([`owned_hold`], [`hold::release_own`]), and hands them
//! back at once on a refusal before any change on disk ([`hand_back_own`]); `actingctl install`
//! is unchanged. Fix 2: what is the module's own is its journal's pause step (the reason and the
//! instances it paused), in any owner epoch, since the Runtime's restore numbers the pauses anew;
//! an answer whose hold stays says `kept: true` and names in `next` the ways out that work today.
//!
//! Workflow #421 INST-5b: a pause step whose intent asks for it (the rescue module's `instance
//! add`) also sets one global pause with the hold's reason after the instance pauses, unless a
//! global pause is in effect, and records it in `own_pauses`; [`owned_hold`] reads it back and the
//! release hands it back first, with the hold's other pauses.
//!
//! Workflow #515 START-ROLLBACK (`contracts/install-cli.md`, "The return to the replaced
//! configuration"): a `config_replace` operation with a hold (`config replace`, `config restore`,
//! and `instance add` and `instance device` on their restart path) whose new start ends without
//! readiness returns by itself, once, to the file it replaced: the same build, so no rollback
//! gate; the close (none when no Runtime runs), the swapped files put back (in the reverse of the
//! order they were swapped in, the last one first), the start on the replaced file, its checks
//! (`config` judged against that file) and the release of the hold. Once every step of the return
//! ran, the command ends refused `config_rolled_back`, caused by the new start's
//! `runtime_start_failed`. Every answer of such an operation says where it stands (`rollback`).
//! Fix round 2: a close of the return that is refused (the Runtime does not stop; after it, the
//! owner lock held, an actingd under the root or processes that cannot be read) leaves the
//! operation unfinished, as the reversal's own check does, never ended on the new files; a return
//! that stopped names `op resume` alone; and an end reads the return as made by its files put back
//! (`reversed_at_unix_ms`), not by its record, which is written before the return's steps.
//!
//! LAB-DECOUPLE fix 1 (0.12.190; `contracts/install-cli.md`, "An actingd that is not the Runtime"): a
//! Lab command's child can start between the plan, which refuses one, and the close. The close knows
//! the Runtime it closed by its process id and waits for any other actingd
//! ([`launch::others_ended`], `install.stop.shutdown_wait_ms`, one wait per operation). One that stays
//! ends an update or a rollback before a file changed, and the Runtime it closed is started again by
//! the automatic rollback's own steps ([`begin_return`]); a start goes on beside it, and so does an
//! automatic rollback beside a child of a running Lab program (any other actingd leaves its reversal
//! unfinished, as before).

use super::guards;
use super::hold::{self, HoldInputs, HoldReport, PauseIntent, ReleaseEvidence, ReleaseIntent};
use super::host::Host;
use super::instance_change;
use super::journal::{self, Opening, Operation, PlannedStep, Previous, RollbackRecord, StepKind};
use super::journal::{StepState, state_invalid};
use super::launch;
use super::lock::WriterLock;
use super::manifest::{self, Half};
use super::plan::{self, Loaded, PlanInputs, PlanKind, Planned};
use super::postcheck;
use super::programs::{self, Deadline};
use super::runtime::PauseFailed;
use super::state::{self, KindLocation, OperationKind, Paths};
use super::update;
use super::{Answer, FlagLists, Flags};
use crate::codes::{
    InstallCaveat, InstallGuard, InstallLocation, InstallRefusal, RollbackGatePart,
};
use crate::watchdog::decide::CLOCK_SLACK_MS;
use actingcommand_contract::SchedulingPauseReason;
use actingcommand_contract::outcome::{CauseRelation, Outcome, OutcomeEnvelope};
use actingcommand_lab_ops::devices;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// Workflow #515 START-ROLLBACK: the input of a `config_replace` journal that records the SHA-256
/// of the file the operation replaces (`super::config_swap::open`), what its automatic return puts
/// back and judges `config` against.
const REPLACED_SHA256: &str = "replaced_sha256";
/// LAB-DECOUPLE fix 1: the member of the answer of an update or a rollback that started the Runtime it
/// closed again before it changed a file: what stayed ([`launch::BESIDE`] of its close).
const BLOCKED_BY: &str = "blocked_by";
/// Since 0.12.205: the member that names, by alias, the handsets of a configuration the private binding
/// file binds no device to, absent when there are none: of an operation's answer ([`say_unbound`]) and
/// of a commit's step `check_config` (`crate::rescue`).
pub(crate) const UNBOUND_HANDSETS: &str = "unbound_handsets";

/// How one INST-2 step ended.
pub(crate) enum StepEnd {
    /// The step is done, with its evidence.
    Done(Option<Value>),
    /// The operation ends with this refusal; the members say what stays (the hold, the build).
    Ends(Outcome, Map<String, Value>),
    /// Workflow #513 hot slice 5 fix round 1: the operation is not over, its two files left as another
    /// hand's change made them and not agreeing (`super::config_swap::stays_apart`): it stays for `op
    /// resume`, `install_operation_interrupted` caused by this refusal, with these members. Since
    /// 0.12.205 also a `vision place` whose configuration is another hand's (`super::vision`).
    Stays(Outcome, Map<String, Value>),
}

/// The members of an answer whose hold stays: `next` names `release-hold` with its reason, and
/// `install start` when the Runtime is down (closed, or a start that failed: review S2 M4).
pub(crate) fn hold_kept(
    paths: &Paths,
    reason: Option<&SchedulingPauseReason>,
    runtime_down: bool,
) -> Map<String, Value> {
    let mut members = Map::new();
    let mut next = Map::new();
    if runtime_down {
        next.insert(
            "start".to_owned(),
            json!(["install", "start", "--root", paths.plain]),
        );
    }
    if let Some(reason) = reason {
        next.insert(
            "release_hold".to_owned(),
            json!([
                "install",
                "release-hold",
                "--root",
                paths.plain,
                "--reason",
                reason
            ]),
        );
        members.insert(
            "hold".to_owned(),
            HoldReport {
                reason,
                kept: true,
                release: None,
            }
            .value(),
        );
    }
    if !next.is_empty() {
        members.insert("next".to_owned(), Value::Object(next));
    }
    members
}

/// INSTALL-BUSY (the coordinator's HR1 of 12-14): the members of an answer whose release of its
/// hold `reason` could not hand every pause back (`failed`): the hold kept ([`hold_kept`]), and,
/// when the release asked the Runtime anything, the hold's `release` saying what it did, every
/// instance it did not hand back named in `unreleased`.
pub(crate) fn release_kept(
    paths: &Paths,
    reason: &SchedulingPauseReason,
    runtime_down: bool,
    failed: &hold::ReleaseFailed,
) -> Map<String, Value> {
    let mut members = hold_kept(paths, Some(reason), runtime_down);
    if let Some(release) = failed.release.as_ref() {
        members.insert(
            "hold".to_owned(),
            HoldReport {
                reason,
                kept: true,
                release: Some(release),
            }
            .value(),
        );
    }
    members
}

/// The hold of a journal: its inputs' `hold`, else its pause step's reason.
pub(crate) fn hold_of(journal: &journal::Journal) -> Option<SchedulingPauseReason> {
    journal
        .inputs
        .get("hold")
        .and_then(Value::as_str)
        .and_then(|given| SchedulingPauseReason::new(given).ok())
        .or_else(|| pause_intent(journal).map(|intent| intent.reason))
}

/// The pause step's intent of a journal, else the hold a start copied (`inputs.hold_intent`).
fn pause_intent(journal: &journal::Journal) -> Option<PauseIntent> {
    journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::Pause)
        .and_then(|step| PauseIntent::of(&step.intent))
        .or_else(|| journal.inputs.get("hold_intent").and_then(PauseIntent::of))
}

/// The `--ack-guard` acknowledgments a journal recorded.
fn acks_of(journal: &journal::Journal) -> Vec<String> {
    journal
        .acknowledged
        .iter()
        .filter_map(|ack| ack.strip_prefix("guard:"))
        .map(str::to_owned)
        .collect()
}

/// Whether the operation is a composite update, the only operation that rolls back its build by
/// itself (Workflow #515 START-ROLLBACK: a `config_replace` with a hold returns to its replaced file,
/// [`config_with_hold`]).
fn composite_update(journal: &journal::Journal) -> bool {
    journal.kind == OperationKind::Update
        && journal
            .steps
            .iter()
            .any(|step| step.kind == StepKind::Pause)
        && journal
            .steps
            .iter()
            .any(|step| step.kind == StepKind::Start)
}

/// Workflow #515 START-ROLLBACK: whether the operation is a `config_replace` with a hold that starts
/// the Runtime on the file it put in place (`config replace` and `config restore`, `instance add`
/// and `instance device` on their restart path), and records the file it replaced: the operations
/// whose new start that ends without readiness returns to that file by itself
/// ([`begin_config_rollback`]). Not `instance remove` (no start), nor an operation without a hold.
fn config_with_hold(journal: &journal::Journal) -> bool {
    journal.kind == OperationKind::ConfigReplace
        && journal
            .inputs
            .get(REPLACED_SHA256)
            .and_then(Value::as_str)
            .is_some()
        && journal
            .steps
            .iter()
            .any(|step| step.kind == StepKind::Pause)
        && journal
            .steps
            .iter()
            .any(|step| step.kind == StepKind::Start)
}

/// Whether step `n`'s intent marks it as one of an automatic rollback's.
pub(crate) fn of_rollback(intent: &Value) -> bool {
    intent
        .get("rollback")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Runs the INST-2 step `n` of `operation`. A failure here is the journal's or the machine's
/// (the caller makes it `install_operation_interrupted`); a refusal is [`StepEnd::Ends`].
pub(crate) fn step(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    match operation.journal().steps[n - 1].kind {
        StepKind::Pause => pause(operation, n, loaded, notes),
        StepKind::Close => close(operation, n, loaded, notes),
        StepKind::Start => start(operation, n, loaded, notes),
        StepKind::PostCheck => post_check(operation, n, loaded, notes),
        StepKind::ReleaseHold => release_hold(operation, n, loaded),
        StepKind::ReverseFiles => reverse_files(operation, n, loaded, notes),
        // Workflow #434 LAB-3: the rescue module's `place`.
        StepKind::PackItem => super::place::item_step(operation, n, loaded, notes),
        // Workflow #453 S9: the rescue module's `vision place`.
        StepKind::VisionFile => super::vision::file_step(operation, n),
        // Since 0.12.205: and the `vision` section it writes with `--provider`.
        StepKind::VisionConfig => super::vision::config_step(operation, n, loaded),
        // Workflow #513 B1-2: the apply of the rescue module's `instance add` without a restart.
        // Workflow #513 B1-3b: and of its `instance remove`, whose hand-back notes its failure.
        // Workflow #513 B1-4: and of a `config replace` that changes one instance's entry.
        // External runners E3: and of a change of the external runners, of no instance.
        StepKind::ApplyChange if super::runner_change::of_runner(operation.journal()) => {
            super::runner_change::apply_step(operation, n, loaded)
        }
        StepKind::ApplyChange => super::instance_change::apply_step(operation, n, loaded, notes),
        // #503 INST-KEEP: the end of an update that succeeded.
        StepKind::Prune => super::keep::step(operation, n),
        _ => Err(state_invalid(
            operation.journal().kind.location(),
            operation.paths().journal(operation.id()),
            None,
        )),
    }
}

fn pause(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let step = operation.journal().steps[n - 1].clone();
    let paths = operation.paths().clone();
    let intent = PauseIntent::of(&step.intent)
        .ok_or_else(|| state_invalid(command, paths.journal(operation.id()), None))?;
    let s0_pauses = operation
        .journal()
        .s0
        .as_ref()
        .and_then(|s0| s0.pauses.as_ref())
        .map(hold::pause_reasons_of)
        .unwrap_or_default();
    let deferred = step
        .evidence
        .as_ref()
        .and_then(|evidence| evidence.get("deferred"))
        .cloned();
    let mut drained = hold::drained_of(step.evidence.as_ref());
    // Workflow #434 LAB-3 fix 1: the rescue module keeps a global pause and records the pauses it
    // set (`own_pauses`), the only ones its release hands back.
    let rescue = super::Face::of(operation.journal()).rescue();
    // Workflow #421 INST-5b: and with an intent that asks for it (`instance add`), one global
    // pause of the hold's own after the instance pauses, before the close.
    let global = rescue && hold::global_of(&step.intent);
    let host = operation.host();
    let mut answered = None;
    let paused =
        if instance_change::hot_only_move(operation.journal()) && !intent.instances.is_empty() {
            // The only pause we can take is the one absent at S0. Even the same reason appearing
            // since then is another party's. Once started, this request is never issued again.
            let [alias] = intent.instances.as_slice() else {
                return Err(state_invalid(command, paths.journal(operation.id()), None));
            };
            if step.state == StepState::Started {
                return Err(instance_change::unfinished_device_request(
                    operation.journal(),
                ));
            }
            let runtime = host.runtime();
            let before = runtime.status(&loaded.state_root)?.ok_or_else(|| {
                super::refusal(command, InstallRefusal::RuntimeNotRunning).path(&loaded.state_root)
            })?;
            let epoch = operation
                .journal()
                .s0
                .as_ref()
                .and_then(|s0| s0.epoch.as_deref());
            let not_owned = || hold::not_owned(command, &intent.reason, vec![alias.clone()]);
            if let Some(refusal) =
                hold::held_until_deadline(&before, [alias.as_str()], &intent.reason, command)
            {
                return Ok(StepEnd::Ends(refusal, Map::new()));
            }
            if epoch != Some(before.owner_epoch.as_str())
                || before
                    .instance(alias)
                    .is_none_or(|instance| instance.pause.is_some())
            {
                return Ok(StepEnd::Ends(not_owned(), Map::new()));
            }
            operation.start(n)?;
            let receipt = match runtime.pause_receipt(
                &loaded.state_root,
                alias,
                &intent.reason,
                intent.drain_timeout_ms,
            ) {
                Ok(receipt) => receipt,
                Err(PauseFailed::Failed(cause)) => {
                    let refusal = super::refusal(command, InstallRefusal::RuntimeStopFailed)
                        .alias(alias.clone())
                        .joined(CauseRelation::CausedBy, cause);
                    return Ok(StepEnd::Ends(refusal, Map::new()));
                }
                Err(PauseFailed::Unanswered(cause) | PauseFailed::Stands(cause)) => {
                    return Err(instance_change::record_device_error(operation, n, cause));
                }
            };
            let own = hold::OwnPauses::answered(alias, &intent.reason, &receipt);
            drained.insert(alias.clone(), receipt.drained);
            let checked = hold::checked_pauses(
                runtime,
                &loaded.state_root,
                command,
                &intent,
                &s0_pauses,
                true,
            );
            if let Ok(seen) = &checked
                && (before.owner_epoch != own.owner_epoch || !own.matches(seen, alias))
            {
                let evidence = json!({
                    "deferred": deferred,
                    "drained": hold::drained_value(&drained),
                    "answered": own.value(),
                });
                operation.progress(n, evidence)?;
                return Ok(StepEnd::Ends(not_owned(), Map::new()));
            }
            answered = Some(own);
            match checked {
                Ok(seen) => Ok((drained, Some(seen))),
                Err(refusal) => Err(hold::PauseRefused { refusal, drained }),
            }
        } else {
            operation.start(n)?;
            hold::run_pause(
                host,
                &loaded.state_root,
                command,
                &intent,
                &s0_pauses,
                drained,
                loaded.settings.stop_busy_wait_ms,
                rescue,
            )
        };
    let paused = paused.and_then(|(drained, seen)| {
        if !global {
            return Ok((drained, seen, None));
        }
        match hold::global_pause(
            host.runtime(),
            &loaded.state_root,
            command,
            &intent,
            seen.as_ref(),
        ) {
            Ok(revision) => Ok((drained, seen, revision)),
            Err(refusal) => Err(hold::PauseRefused { refusal, drained }),
        }
    });
    match paused {
        Ok((drained, seen, revision)) => {
            let mut evidence = json!({
                "deferred": deferred,
                "drained": hold::drained_value(&drained),
                "held": intent.instances,
                "known": intent.known,
            });
            if let Some(own) = &answered {
                evidence[hold::OWN_PAUSES] = own.value();
            } else if rescue && let Some(seen) = &seen {
                evidence[hold::OWN_PAUSES] =
                    hold::OwnPauses::seen(seen, &intent.reason, &intent.instances)
                        .with_global(revision)
                        .value();
            }
            // Workflow #479 INST-H fix round 1: `instance add` and `instance device`, after the
            // pause and before the close: the running Runtime's instructions restored over the
            // candidate as a start restores them; one it would not restore as it was ends the
            // operation refused with the hold handed back, before any file changes. Workflow #515
            // CONFIG-PREFLIGHT: `config replace` and `config restore` too, refused when a start of
            // the file over them could not record its configuration.
            if rescue {
                let refused = match super::config_swap::instructions_refusal(operation, loaded) {
                    Ok(refused) => refused,
                    Err(failure) => Some(failure),
                };
                // Workflow #513 B1-3b (the coordinator's ruling 90): `instance remove`, its target
                // held, refuses a live file another hand changed since its candidate was composed,
                // its pause handed back with nothing swapped.
                let refused = if refused.is_some() {
                    refused
                } else {
                    super::config_swap::base_moved(operation)
                };
                if let Some(refusal) = refused {
                    operation.progress(n, evidence)?;
                    return Ok(StepEnd::Ends(
                        refusal,
                        hand_back_own(operation, loaded, notes, false)?,
                    ));
                }
            }
            Ok(StepEnd::Done(Some(evidence)))
        }
        Err(hold::PauseRefused { refusal, drained }) => {
            // How the drains before the refusal ended is journalled (re-review S2 N3). HOLD-WAIT:
            // they stopped no run, so none is reported as cut.
            let mut evidence = json!({
                "deferred": deferred,
                "drained": hold::drained_value(&drained),
                "held": intent.instances,
                "known": intent.known,
            });
            // Workflow #434 LAB-3 fix 1: the pauses this step set before it was refused are the
            // rescue module's own, which it hands back at once. Workflow #421 INST-5b: so is a
            // global pause with the hold's reason when the intent asked for one (an earlier run
            // of the step set it).
            if let Some(own) = &answered {
                evidence[hold::OWN_PAUSES] = own.value();
            } else if rescue && let Ok(Some(seen)) = host.runtime().status(&loaded.state_root) {
                let revision = seen
                    .global_pause
                    .as_ref()
                    .filter(|pause| global && pause.reason == intent.reason)
                    .map(|pause| pause.revision);
                evidence[hold::OWN_PAUSES] =
                    hold::OwnPauses::seen(&seen, &intent.reason, &intent.instances)
                        .with_global(revision)
                        .value();
            }
            operation.progress(n, evidence)?;
            if rescue {
                return Ok(StepEnd::Ends(
                    refusal,
                    hand_back_own(operation, loaded, notes, false)?,
                ));
            }
            // Nothing changed yet (review S2 M4): the instances this hold paused are released
            // again, and the command still ends refused. A release that fails keeps the hold.
            match hold::release(host.runtime(), &loaded.state_root, command, &intent.reason) {
                Ok(released) => {
                    let mut members = Map::new();
                    members.insert(
                        "hold".to_owned(),
                        HoldReport {
                            reason: &intent.reason,
                            kept: false,
                            release: Some(&json!({"resumed": released.resumed})),
                        }
                        .value(),
                    );
                    Ok(StepEnd::Ends(refusal, members))
                }
                Err(failed) => {
                    let members = release_kept(&paths, &intent.reason, false, &failed);
                    notes.push(failed.refusal);
                    Ok(StepEnd::Ends(refusal, members))
                }
            }
        }
    }
}

/// The instructions and the other parties' pauses as the close reads them before
/// `request-shutdown` (review S2 L5): S0 again, without the hold's own pauses. Workflow #454
/// (register §1.348): and, from the same two reads, whether the Runtime about to close is in its
/// root's first epoch: the members of the close step's evidence it answers
/// ([`first_epoch_evidence`]; a read that fails names its code in `first_epoch_unread`).
fn reread_s0(
    operation: &mut Operation<'_>,
    loaded: &Loaded,
) -> Result<Map<String, Value>, Outcome> {
    let runtime = operation.host().runtime();
    let mut seen = match runtime.status(&loaded.state_root) {
        Ok(Some(seen)) => seen,
        Ok(None) => return Ok(first_epoch_unread(NO_RUNTIME)),
        Err(cause) => return Ok(first_epoch_unread(cause.code().as_str())),
    };
    let config = match runtime.config(&loaded.state_root, &operation.paths().root) {
        Ok(config) => config,
        Err(cause) => return Ok(first_epoch_unread(cause.code().as_str())),
    };
    let first_epoch = first_epoch_evidence(operation, config.start.as_ref());
    if let Some(intent) = pause_intent(operation.journal()) {
        for instance in &mut seen.instances {
            if intent.instances.contains(&instance.alias)
                && instance
                    .pause
                    .as_ref()
                    .is_some_and(|pause| pause.reason == intent.reason)
            {
                instance.pause = None;
            }
        }
    }
    operation.record_s0_reads(
        hold::pauses_value(&seen),
        hold::instructions_value(&config.instructions),
    )?;
    Ok(first_epoch)
}

/// Workflow #454: `first_epoch_unread` when no Runtime answered the close's status read, the word
/// of the refusal this installer gives where it needs a Runtime and none answers.
const NO_RUNTIME: &str = InstallRefusal::RuntimeNotRunning.as_str();
/// Workflow #454: `first_epoch_unread` when the Runtime records no `config.start` (a build before
/// 0.12.59).
const FACT_ABSENT: &str = "fact_absent";

/// Workflow #454 (register §1.348): the close step's evidence when the close could not read
/// whether the Runtime it stops is in its root's first epoch: `first_epoch` false, and why in
/// `first_epoch_unread` (the failed read's code, [`NO_RUNTIME`] or [`FACT_ABSENT`]). The next
/// start's `no_seeding` then requires `load`, as before.
fn first_epoch_unread(why: &str) -> Map<String, Value> {
    let mut members = Map::new();
    members.insert("first_epoch".to_owned(), Value::Bool(false));
    members.insert(
        "first_epoch_unread".to_owned(),
        Value::String(why.to_owned()),
    );
    members
}

/// Workflow #454 (register §1.348): the close step's evidence that says whether the Runtime the
/// close stops is in its root's first epoch, from its `config.start` fact (`start`): `first_epoch`
/// true when the fact is of S0's owner epoch and says `first_start` with `tagged_state` `seed`
/// ([`postcheck::first_epoch_of`]) and the second guard ([`other_epoch`]) finds no S0 of another
/// owner epoch among the root's own journals, which `first_epoch_guard` names otherwise. Without
/// the fact, [`first_epoch_unread`] with [`FACT_ABSENT`].
fn first_epoch_evidence(operation: &Operation<'_>, start: Option<&Value>) -> Map<String, Value> {
    let Some(start) = start else {
        return first_epoch_unread(FACT_ABSENT);
    };
    let epoch = operation
        .journal()
        .s0
        .as_ref()
        .and_then(|s0| s0.epoch.as_deref());
    let first = postcheck::first_epoch_of(start, epoch);
    let guard = if first {
        other_epoch(operation, epoch)
    } else {
        None
    };
    let mut members = Map::new();
    members.insert(
        "first_epoch".to_owned(),
        Value::Bool(first && guard.is_none()),
    );
    if let Some(guard) = guard {
        members.insert("first_epoch_guard".to_owned(), guard);
    }
    members
}

/// Workflow #454 (register §1.348), the second guard: the first journal of the root's own
/// operations, other than `operation`'s, whose S0 names an owner epoch other than `epoch`
/// (`{operation_id, owner_epoch}`): a Runtime of another epoch ran on this root and an operation
/// stopped it, so the one about to close is not in its root's first epoch, whatever its fact says.
/// A journal that cannot be read (`{operation_id, journal_unread}`), or journals that cannot be
/// listed (`{journals_unlisted}`), count as such: the guard fails closed; as in
/// `first_epoch_unread`, the member names what could not be read and holds the failed read's code.
/// A Runtime that ran and stopped with no operation of this installer around it leaves no S0, and
/// the guard cannot see it.
fn other_epoch(operation: &Operation<'_>, epoch: Option<&str>) -> Option<Value> {
    let paths = operation.paths();
    let ids = match journal::operation_ids(paths) {
        Ok(ids) => ids,
        Err(cause) => return Some(json!({"journals_unlisted": cause.code().as_str()})),
    };
    for id in ids.iter().filter(|id| id.as_str() != operation.id()) {
        let command = operation.journal().kind.location();
        match Operation::load(operation.host(), paths, id, command) {
            Ok(other) => {
                if let Some(theirs) = other
                    .journal()
                    .s0
                    .as_ref()
                    .and_then(|s0| s0.epoch.as_deref())
                    && Some(theirs) != epoch
                {
                    return Some(json!({"operation_id": id, "owner_epoch": theirs}));
                }
            }
            Err(cause) => {
                return Some(json!({"operation_id": id, "journal_unread": cause.code().as_str()}));
            }
        }
    }
    None
}

/// Workflow #454 (register §1.348): whether a close step's evidence records that the Runtime it
/// stopped was in its root's first epoch.
fn recorded_first_epoch(evidence: Option<&Value>) -> bool {
    evidence
        .and_then(|evidence| evidence.get("first_epoch"))
        .and_then(Value::as_bool)
        == Some(true)
}

/// Workflow #454 (register §1.348): whether the Runtime whose close preceded step `n` was in its
/// root's first epoch, as that close recorded it: the newest close step before `n` that is not an
/// automatic rollback's. An operation without one (`install start`) reads what [`last_stop`]
/// carried into its inputs (`first_epoch`) from the close of the operation that stopped the
/// Runtime.
fn closed_first_epoch(journal: &journal::Journal, n: usize) -> bool {
    match journal.steps[..n - 1]
        .iter()
        .rev()
        .find(|step| step.kind == StepKind::Close && !of_rollback(&step.intent))
    {
        Some(close) => recorded_first_epoch(close.evidence.as_ref()),
        None => journal.inputs.get("first_epoch").and_then(Value::as_bool) == Some(true),
    }
}

fn close(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let paths = operation.paths().clone();
    let reason = hold_of(operation.journal());
    let intent = operation.journal().steps[n - 1].intent.clone();
    let wait_ms = intent
        .get("shutdown_wait_ms")
        .and_then(Value::as_u64)
        .unwrap_or(loaded.settings.stop_shutdown_wait_ms);
    let rollback = of_rollback(&intent);
    // LAB-DECOUPLE fix 1: a close that recorded the return of the Runtime it closed and stopped before
    // that return stood in the journal goes on with it, whatever runs now.
    if !rollback
        && let Some(evidence) = operation.journal().steps[n - 1].evidence.clone()
        && began_return(&evidence)
    {
        return plan_return(operation, n, evidence);
    }
    // Workflow #515 START-ROLLBACK fix round 2: the close of a `config_replace` operation's return,
    // which runs on the new files with the hold kept.
    let config_return = rollback && operation.journal().kind == OperationKind::ConfigReplace;
    // The rollback gate before the new Runtime closes (Workflow #421 6441776975, P12): a gate
    // that fails ends the command before anything is closed, and the new Runtime keeps running,
    // held. A close resumed past the gate's pass does not evaluate it again. Workflow #515
    // START-ROLLBACK: a `config_replace` operation's return keeps its build, so no gate is judged.
    if rollback
        && operation.journal().kind != OperationKind::ConfigReplace
        && let Some(reverse) = reversal_after(operation.journal(), n)
        && !gate_passed(operation.journal(), reverse)
        && let Some(end) = rollback_gate(operation, reverse, loaded, notes, false)?
    {
        return Ok(end);
    }
    operation.start(n)?;
    // Workflow #454 (register §1.348): what the close read of whether the Runtime it stops is in
    // its root's first epoch, for its evidence; a rollback's close records nothing of it.
    let first_epoch = if rollback {
        Map::new()
    } else {
        reread_s0(operation, loaded)?
    };
    let host = operation.host();
    // Workflow #503 SD-1: the close step asks again on a settling answer, within `wait_ms`.
    let answered = hold::run_close(host, &paths.root, &loaded.state_root, command, wait_ms);
    let (mut evidence, caveat) = match answered {
        Ok(closed) => closed,
        // Workflow #515 START-ROLLBACK fix round 2: of a `config_replace` operation's return, both
        // files are still the new ones and the hold stays: ended here, the next start would take
        // the new files again. The operation stays unfinished (`install_operation_interrupted`,
        // the close `stopped_at`), for `op resume` once the cause is gone.
        Err(refusal) if config_return => return Err(refusal),
        Err(refusal) if rollback => {
            // The new Runtime does not stop: nothing is killed; the rollback ends here.
            let failed = rollback_failed(operation.journal());
            let refusal = super::refusal(command, InstallRefusal::PostCheckFailed)
                .count(failed.len())
                .joined(CauseRelation::CausedBy, refusal);
            let mut members = hold_kept(&paths, reason.as_ref(), false);
            members.insert("failed_checks".to_owned(), json!(failed));
            return Ok(StepEnd::Ends(refusal, members));
        }
        Err(refusal) => {
            // `request-shutdown` sent and its wait passed: the Runtime may still go down, so
            // `next` names `install start` too, which refuses a Runtime still running (re-review
            // S2 N1). Workflow #434 LAB-3 fix 1: nothing changed on disk yet, so the rescue module
            // hands its own pauses back while the Runtime still answers.
            let members = if super::Face::of(operation.journal()).rescue() {
                hand_back_own(operation, loaded, notes, true)?
            } else {
                hold_kept(&paths, reason.as_ref(), true)
            };
            return Ok(StepEnd::Ends(refusal, members));
        }
    };
    notes.extend(caveat);
    // LAB-DECOUPLE fix 1: the process the close ended, by its id; any other actingd under the root is
    // not that Runtime and is waited for.
    let closed = evidence
        .get(hold::CLOSED_PID)
        .and_then(Value::as_u64)
        .and_then(|pid| u32::try_from(pid).ok());
    let wait_ms = beside_wait_ms(operation.journal(), loaded);
    let others =
        || launch::others_ended(host, &paths, &loaded.state_root, command, closed, wait_ms);
    if rollback {
        // The rollback's close of the new Runtime: S0 stays the operation's own.
        return match others() {
            Ok(None) => Ok(StepEnd::Done(Some(evidence))),
            // Workflow #515 START-ROLLBACK fix round 2: an actingd still under the root, the owner
            // lock held or processes that cannot be read leave a `config_replace` operation's
            // return unfinished, as `reverse_config`'s own check does.
            Ok(Some(beside)) if config_return => Err(beside.refusal(command)),
            Err(refusal) if config_return => Err(refusal),
            // LAB-DECOUPLE fix 1: the new Runtime is closed, so the rollback goes on to the reversal,
            // which judges what stayed, and never ends here with no Runtime.
            Ok(Some(beside)) => {
                evidence[launch::BESIDE] = beside.value();
                Ok(StepEnd::Done(Some(evidence)))
            }
            Err(refusal) => Ok(StepEnd::Ends(
                refusal,
                hold_kept(&paths, reason.as_ref(), false),
            )),
        };
    }
    // S0's ledger head, read with the live build's reader now that the Runtime stopped.
    let head = match programs::ledger_head(
        host,
        &paths.root.join(Half::Tools.dir()),
        &loaded.state_root,
        Deadline::ledger_read(&loaded.settings),
    ) {
        Ok(head) => head,
        Err(failure) => {
            let refusal = failure.onto(
                super::refusal(command, InstallRefusal::LedgerHeadUnreadable)
                    .path(&loaded.state_root),
            );
            return Ok(StepEnd::Ends(
                refusal,
                hold_kept(&paths, reason.as_ref(), true),
            ));
        }
    };
    operation.record_s0_head(head)?;
    evidence["head"] = json!(head);
    for (member, value) in first_epoch {
        evidence[member.as_str()] = value;
    }
    // Nothing of the Runtime may still run before a file changes. LAB-DECOUPLE fix 1: and no other
    // actingd either; an update or a rollback that would start a Runtime again starts the one it
    // closed when one stays.
    let refusal = match others() {
        Ok(None) => return Ok(StepEnd::Done(Some(evidence))),
        Ok(Some(beside)) if starts_again(operation.journal(), n) => {
            return begin_return(operation, n, &beside, evidence);
        }
        Ok(Some(beside)) => beside.refusal(command),
        Err(refusal) => refusal,
    };
    Ok(StepEnd::Ends(
        refusal,
        hold_kept(&paths, reason.as_ref(), true),
    ))
}

/// LAB-DECOUPLE fix 1: how long a step of the operation `journal` waits for an actingd that is not
/// the Runtime it closed: `install.stop.shutdown_wait_ms`, the close's own wait for the Runtime to be
/// gone, once per operation. After a step waited it out ([`launch::BESIDE`] in its evidence) a later
/// one looks once, so no Runtime stays closed for the same process again.
fn beside_wait_ms(journal: &journal::Journal, loaded: &Loaded) -> u64 {
    let waited = journal.steps.iter().any(|step| {
        step.evidence
            .as_ref()
            .is_some_and(|evidence| evidence.get(launch::BESIDE).is_some())
    });
    if waited {
        0
    } else {
        loaded.settings.stop_shutdown_wait_ms
    }
}

/// LAB-DECOUPLE fix 1: whether the operation `journal`, its close (step `n`) just made, is an update
/// or a rollback that would start the Runtime again (`--start`) from a build it recorded as live
/// before it: one whose refusal here must bring back the Runtime it closed. A `stop`, and an update
/// without `--start`, were asked to leave it closed; a `config_replace` ends as before.
fn starts_again(journal: &journal::Journal, n: usize) -> bool {
    matches!(
        journal.kind,
        OperationKind::Update | OperationKind::Rollback
    ) && journal.previous.live.is_some()
        && journal.steps[n..]
            .iter()
            .any(|step| step.kind == StepKind::Start && step.state == StepState::Planned)
}

/// LAB-DECOUPLE fix 1: whether a close's evidence records that the operation starts the Runtime it
/// closed again ([`begin_return`]).
fn began_return(evidence: &Value) -> bool {
    evidence.get("rollback").is_some()
}

/// LAB-DECOUPLE fix 1: the evidence of the operation's own close when it began a return
/// ([`began_return`]); `None` for every other operation.
fn return_evidence(journal: &journal::Journal) -> Option<&Value> {
    journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::Close && !of_rollback(&step.intent))
        .and_then(|step| step.evidence.as_ref())
        .filter(|evidence| began_return(evidence))
}

/// LAB-DECOUPLE fix 1: the refusal of an operation that started the Runtime it closed again because of
/// `beside` ([`launch::Beside::value`], as its close recorded it): `running_image_blocks` naming the
/// first actingd that stayed (`path`, `pid`), as the plan refuses the same process, or
/// `processes_unreadable` caused by the probe's failure.
fn return_refusal(command: InstallLocation, beside: &Value) -> Outcome {
    if let Some(cause) = recorded_failure(beside) {
        return super::refusal(command, InstallRefusal::ProcessesUnreadable).caused_by(cause);
    }
    let refusal = super::refusal(command, InstallRefusal::RunningImageBlocks);
    let refusal = match beside[0]["path"].as_str() {
        Some(path) => refusal.path(path),
        None => refusal,
    };
    match beside[0]["pid"].as_u64() {
        Some(pid) => refusal.pid(pid),
        None => refusal,
    }
}

/// LAB-DECOUPLE fix 1 (`contracts/install-cli.md`, "An actingd that is not the Runtime"): the update or
/// rollback `operation` closed the Runtime (step `n`, `evidence`) and `beside` still runs under the
/// root: it changes no file and starts the build it closed again. The close's evidence records what
/// stayed and the return first, then the return is planned ([`plan_return`]), so a crash between the
/// two goes on with it.
fn begin_return(
    operation: &mut Operation<'_>,
    n: usize,
    beside: &launch::Beside,
    evidence: Value,
) -> Result<StepEnd, Outcome> {
    let mut evidence = evidence;
    evidence[launch::BESIDE] = beside.value();
    evidence["rollback"] = json!({"to": operation.journal().previous.live});
    operation.progress(n, evidence.clone())?;
    plan_return(operation, n, evidence)
}

/// LAB-DECOUPLE fix 1: plans the return [`begin_return`] recorded, as an automatic rollback's steps
/// after its reversal: the start of the build that was live, its checks and the release of the hold,
/// each `rollback: true`. Nothing is closed and nothing is reversed, since no file changed, and no
/// rollback gate is judged, since the build is the one that ran; the rollback record says the files
/// stand as before (`reversed_at_unix_ms`). The planned steps not begun are done `{"skipped":
/// "rollback"}`. Planned once: a close run again after a crash finds the steps journalled.
fn plan_return(
    operation: &mut Operation<'_>,
    n: usize,
    evidence: Value,
) -> Result<StepEnd, Outcome> {
    let journal = operation.journal().clone();
    if journal.steps[n..]
        .iter()
        .any(|step| of_rollback(&step.intent))
    {
        return Ok(StepEnd::Done(Some(evidence)));
    }
    let command = journal.kind.location();
    let to = journal.previous.live.clone().ok_or_else(|| {
        state_invalid(
            command,
            operation.paths().journal(&journal.operation_id),
            None,
        )
    })?;
    let failed = return_refusal(command, &evidence[launch::BESIDE])
        .value("install_refusal")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .into_iter()
        .collect();
    let now = operation.host().now_unix_ms();
    operation.record_rollback(RollbackRecord {
        started_at_unix_ms: now,
        to: to.clone(),
        failed,
        reversed_at_unix_ms: Some(now),
    })?;
    operation.skip_planned(n + 1, "rollback")?;
    let again = json!({"commit": to, "rollback": true});
    let mut steps: Vec<PlannedStep> = vec![
        (StepKind::Start, "runtime".to_owned(), again.clone()),
        (StepKind::PostCheck, "runtime".to_owned(), again),
    ];
    if let Some(reason) = hold_of(&journal) {
        steps.push((
            StepKind::ReleaseHold,
            "runtime".to_owned(),
            ReleaseIntent::value(&reason, true),
        ));
    }
    operation.append_steps(steps)?;
    Ok(StepEnd::Done(Some(evidence)))
}

fn start(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let paths = operation.paths().clone();
    let step = operation.journal().steps[n - 1].clone();
    let reason = hold_of(operation.journal());
    let commit = step
        .intent
        .get("commit")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| state_invalid(command, paths.journal(operation.id()), None))?;
    let host = operation.host();
    // A start under way when the installer stopped: a Runtime that answers and started since the
    // spawn is that start's.
    if step.state == StepState::Started
        && let Some(evidence) = &step.evidence
        && let Some(at) = evidence.get("at_unix_ms").and_then(Value::as_u64)
        && at > 0
        && let Some(owner) = host.runtime().answering_owner(&loaded.state_root)
        && owner.started_at_unix_ms >= at.saturating_sub(CLOCK_SLACK_MS)
    {
        let mut evidence = evidence.clone();
        evidence["ready"] = json!({
            "pid": owner.pid,
            "owner_epoch": owner.owner_epoch,
            "started_at_unix_ms": owner.started_at_unix_ms,
        });
        if evidence.get("ready_ms").is_none_or(Value::is_null) {
            evidence["ready_ms"] = json!(owner.started_at_unix_ms.saturating_sub(at));
        }
        return Ok(StepEnd::Done(Some(evidence)));
    }
    operation.start(n)?;
    // `--ack-guard memory` of a stop or composite acknowledges the row before the stop only;
    // the start's own guard is acknowledged only by `install start --ack-guard memory` (review
    // S2 M2).
    let held = operation
        .journal()
        .steps
        .iter()
        .any(|step| step.kind == StepKind::Pause);
    let acks = acks_of(operation.journal())
        .into_iter()
        .filter(|ack| !held || ack != InstallGuard::Memory.as_str())
        .collect::<Vec<_>>();
    // Workflow #434 LAB-3 (contracts/lab-two-entries.md §6, open point 4): in the rescue module
    // the start still waits for memory, then goes on and reports the row.
    let report = super::Face::of(operation.journal()).rescue();
    // LAB-DECOUPLE fix 1: the start of an update or a rollback, an automatic rollback's or a return's
    // among them, follows a close of its own: an actingd that is not a Runtime (the owner lock free)
    // is waited for and then does not keep the Runtime down. Any other start refuses one, as before.
    let beside_wait_ms = matches!(
        operation.journal().kind,
        OperationKind::Update | OperationKind::Rollback
    )
    .then(|| beside_wait_ms(operation.journal(), loaded));
    let launched = {
        let mut progress = |value: &Value| operation.progress(n, value.clone());
        launch::start(
            host,
            &paths,
            loaded,
            command,
            &commit,
            &launch::Guarding {
                acked: &acks,
                report,
                beside_wait_ms,
            },
            &mut progress,
        )
    };
    if let Ok(launched) = &launched
        && let Some(memory) = &launched.memory_noted
    {
        operation.add_guard(memory.clone())?;
    }
    let launched = match launched {
        Ok(launched) => launched,
        Err(refusal) => {
            return Ok(StepEnd::Ends(
                refusal,
                hold_kept(&paths, reason.as_ref(), true),
            ));
        }
    };
    if launched.stalled {
        notes.push(super::caveat(command, InstallCaveat::StartStalled).path(&launched.log));
    }
    let evidence = launched.evidence(&commit);
    if launched.ready.is_some() {
        return Ok(StepEnd::Done(Some(evidence)));
    }
    let failure = launched.failure.clone().unwrap_or_else(|| {
        Outcome::new(crate::codes::ActingctlCode::ExitedDuringStartup).log(&launched.log)
    });
    operation.progress(n, evidence.clone())?;
    // A start left running at its deadline is the stall rule's: no rollback, nothing killed.
    if !launched.left_running && composite_update(operation.journal()) && !of_rollback(&step.intent)
    {
        return begin_rollback(operation, n, loaded, vec!["ready".to_owned()], evidence);
    }
    // Workflow #515 START-ROLLBACK: a `config_replace` operation with a hold returns to the file it
    // replaced, once: a start that is the return's own never begins another (its failure ends the
    // operation below, the hold kept; `end` adds `rollback`).
    if !launched.left_running && config_with_hold(operation.journal()) && !of_rollback(&step.intent)
    {
        return begin_config_rollback(operation, n, loaded, evidence);
    }
    let refusal = super::refusal(command, InstallRefusal::RuntimeStartFailed)
        .path(launched.log.as_path())
        .joined(CauseRelation::CausedBy, failure);
    let mut members = hold_kept(&paths, reason.as_ref(), !launched.left_running);
    members.insert("start".to_owned(), evidence);
    Ok(StepEnd::Ends(refusal, members))
}

/// The evidence of the newest start step before step `n`.
fn start_before(operation: &Operation<'_>, n: usize) -> Option<Value> {
    operation.journal().steps[..n - 1]
        .iter()
        .rev()
        .find(|step| step.kind == StepKind::Start)
        .and_then(|step| step.evidence.clone())
}

/// Since 0.12.200: the log of the start the operation closed before its step `n`, as the newest close
/// step before `n` that is not an automatic rollback's recorded it (`log`); `None` when that close
/// found no Runtime or no log of it.
fn closed_start_log(journal: &journal::Journal, n: usize) -> Option<std::path::PathBuf> {
    journal.steps[..n - 1]
        .iter()
        .rev()
        .find(|step| step.kind == StepKind::Close && !of_rollback(&step.intent))
        .and_then(|step| step.evidence.as_ref()?.get("log")?.as_str())
        .map(std::path::PathBuf::from)
}

/// Since 0.12.200 (`contracts/install-cli.md`, "An instance the start left without an emulator"): what
/// the answer of the operation `journal` says of the instances its last start that was checked left
/// without an emulator, whether that failed a check or not: the caveat `emulators_unresolved`
/// (`count`, `names` their aliases) in `notes`, and the aliases among the answer's `members`; nothing
/// when there are none. Read from the step's evidence, so that a resumed operation says it too.
fn say_unresolved(
    journal: &journal::Journal,
    members: &mut Map<String, Value>,
    notes: &mut Vec<Outcome>,
) {
    let unresolved = journal
        .steps
        .iter()
        .rev()
        .filter(|step| step.kind == StepKind::PostCheck)
        .filter_map(|step| step.evidence.as_ref())
        .find(|evidence| evidence.get("checks").is_some())
        .map(postcheck::emulators_unresolved)
        .unwrap_or_default();
    if unresolved.is_empty() {
        return;
    }
    members.insert(
        postcheck::EMULATORS_UNRESOLVED.to_owned(),
        json!(unresolved),
    );
    notes.push(
        super::caveat(journal.kind.location(), InstallCaveat::EmulatorsUnresolved)
            .count(unresolved.len())
            .names(unresolved),
    );
}

/// Since 0.12.205 (`contracts/install-cli.md`, "A handset without a phone"): what the answer of
/// `operation` says of the handsets the private binding file binds no device to, which check-config
/// passes and the Runtime schedules nothing on: their aliases among the answer's `members`
/// ([`UNBOUND_HANDSETS`]) and the caveat `handsets_unbound` in `notes`; nothing when there are none. Of a
/// start, an update, a rollback and a whole file put in place ([`names_unbound`]). Read from the live
/// files as they are now, so that a resumed operation says it too and a phone bound meanwhile is not
/// named; files that cannot be read are noted, never taken for none.
fn say_unbound(
    operation: &Operation<'_>,
    members: &mut Map<String, Value>,
    notes: &mut Vec<Outcome>,
) {
    let journal = operation.journal();
    if !names_unbound(journal) {
        return;
    }
    match devices::unbound_handsets(&operation.paths().config(), None) {
        Ok(unbound) if unbound.is_empty() => {}
        Ok(unbound) => {
            members.insert(UNBOUND_HANDSETS.to_owned(), json!(unbound));
            notes.push(unbound_caveat(journal.kind.location(), &unbound));
        }
        Err(unread) => notes.push(unread),
    }
}

/// Since 0.12.205: whether the answer of the operation `journal` names the handsets without a phone: a
/// start's, an update's, a rollback's, and a `config_replace`'s whose file the caller gave whole (`config
/// replace`, `config restore`). One that changes a single instance or an external runner says what it
/// changed alone.
fn names_unbound(journal: &journal::Journal) -> bool {
    use super::config_swap::{ADDED_INPUT, DEVICE_INPUT, REMOVED_INPUT, RUNNER_INPUT};
    match journal.kind {
        OperationKind::Start | OperationKind::Update | OperationKind::Rollback => true,
        OperationKind::ConfigReplace => [ADDED_INPUT, DEVICE_INPUT, REMOVED_INPUT, RUNNER_INPUT]
            .iter()
            .all(|input| journal.inputs.get(*input).is_none()),
        _ => false,
    }
}

/// Since 0.12.205: the caveat `handsets_unbound` of the command `operation`, naming `aliases`.
pub(crate) fn unbound_caveat(operation: InstallLocation, aliases: &[String]) -> Outcome {
    super::caveat(operation, InstallCaveat::HandsetsUnbound)
        .count(aliases.len())
        .names(aliases.to_vec())
}

fn post_check(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let paths = operation.paths().clone();
    let step = operation.journal().steps[n - 1].clone();
    // Workflow #434 LAB-3: the checks after a placement, not after a start.
    if super::place::is_place_check(&step.intent) {
        return super::place::check_step(operation, n, loaded, notes);
    }
    // Workflow #453 S9: the check after a `vision place`.
    if super::vision::is_vision_check(&step.intent) {
        return super::vision::check_step(operation, n);
    }
    let rollback = of_rollback(&step.intent);
    let journal = operation.journal().clone();
    let started = start_before(operation, n).unwrap_or(Value::Null);
    let log = started
        .get("log")
        .and_then(Value::as_str)
        .map(std::path::PathBuf::from)
        .unwrap_or_default();
    let ready = started.get("ready_ms").and_then(Value::as_u64);
    let started_epoch = started["ready"]["owner_epoch"].as_str();
    let hold = pause_intent(&journal);
    let state = state::load_state_or_default(&paths)?;
    let config_sha256 = postcheck::config_sha256(&paths.config());
    // Workflow #454 (review of #1679): the configuration the restarted Runtime was given, the
    // root's file as the checks read it; `loaded` was read when the command began, before the swap
    // of `config replace`, `config restore` and `instance add`.
    let given_config = postcheck::given_config(&paths.config(), &loaded.config);
    let added = if rollback {
        Vec::new()
    } else {
        postcheck::added_keys(journal.plan.as_ref())
    };
    // Workflow #454 (register §1.348): the close's first epoch speaks of the Runtime S0 closed,
    // whose next start is the operation's own; an automatic rollback's start follows the new
    // build's Runtime instead, so its checks judge without it. Workflow #515 START-ROLLBACK: a
    // `config_replace` operation's return follows the Runtime S0 closed (the new file's start never
    // came ready), so its checks read that close's first epoch, and judge `config` against the file
    // it put back (`replaced_sha256`), not the new one. LAB-DECOUPLE fix 1: the return of an update or
    // a rollback that changed nothing ([`begin_return`]) follows the Runtime S0 closed too.
    let config_rollback = rollback && journal.kind == OperationKind::ConfigReplace;
    let returned = return_evidence(&journal).is_some();
    let first_epoch = (!rollback || config_rollback || returned) && closed_first_epoch(&journal, n);
    let begun_input = if config_rollback {
        REPLACED_SHA256
    } else {
        "config_sha256"
    };
    // Since 0.12.200 (the coordinator's rulings of 12-28): an instance the start left without an
    // emulator is the operation's own fault only of the start of a file it put in place, and only
    // when the start it closed had not left it so already or the operation changed what its entry says of
    // where the emulator is.
    let closed_log = closed_start_log(&journal, n);
    let emulators = if config_with_hold(&journal) && !rollback {
        postcheck::EmulatorsBefore::ClosedStart {
            log: closed_log.as_deref(),
            paths: &paths,
            journal: &journal,
        }
    } else {
        postcheck::EmulatorsBefore::NotJudged
    };
    operation.start(n)?;
    let rows = postcheck::evaluate(
        operation.host(),
        &loaded.state_root,
        &postcheck::CheckInputs {
            ready,
            started_epoch,
            log: &log,
            root: &paths.root,
            s0: journal.s0.as_ref(),
            first_epoch,
            hold: hold.as_ref(),
            config: &given_config,
            config_sha256: &config_sha256,
            begun_config_sha256: journal.inputs.get(begun_input).and_then(Value::as_str),
            state: &state,
            added_keys: &added,
            emulators,
        },
    );
    let failed = postcheck::failed(&rows);
    let mismatched = postcheck::mismatched(&rows);
    let evidence = json!({
        "commit": step.intent.get("commit"),
        "checks": postcheck::values(&rows),
        "failed": failed,
    });
    if mismatched > 0 && (failed.is_empty() || rollback || journal.kind == OperationKind::Start) {
        notes.push(super::caveat(command, InstallCaveat::PostCheckMismatch).count(mismatched));
    }
    if failed.is_empty() || rollback || journal.kind == OperationKind::Start {
        return Ok(StepEnd::Done(Some(evidence)));
    }
    if composite_update(&journal) {
        return begin_rollback(operation, n, loaded, failed, evidence);
    }
    // Workflow #454: the step is closed with what it read, the evidence a passed check records,
    // in the write that ends the operation (before, it stayed `started` with no evidence and its
    // rows were only in the answer).
    operation.close_with_end(n, evidence);
    let refusal = super::refusal(command, InstallRefusal::PostCheckFailed).count(failed.len());
    let mut members = hold_kept(&paths, hold_of(&journal).as_ref(), false);
    members.insert("post_check".to_owned(), json!(postcheck::values(&rows)));
    members.insert("failed_checks".to_owned(), json!(failed));
    Ok(StepEnd::Ends(refusal, members))
}

/// The automatic rollback of a composite update, between the new start and the resume
/// (decision 74 A). Its steps are journalled here, before anything acts (review S2 H2: a crash
/// from now on resumes the rollback and never judges the new build again): the new Runtime's
/// close (nothing is killed), the reversal, the previous build's start and checks, and the
/// release of the hold. The close evaluates the rollback gate toward the previous build, with
/// this operation's S0, before it closes anything (P12); a gate that fails ends the command
/// `rollback_gate_failed` with the new build, its Runtime and the hold kept, a forward fix only.
/// The current step is done with `evidence`.
fn begin_rollback(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    failed: Vec<String>,
    evidence: Value,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let paths = operation.paths().clone();
    let journal = operation.journal().clone();
    let reason = hold_of(&journal);
    let Some(previous) = journal.previous.live.clone() else {
        let refusal = super::refusal(command, InstallRefusal::PostCheckFailed).count(failed.len());
        let mut members = hold_kept(&paths, reason.as_ref(), false);
        members.insert("failed_checks".to_owned(), json!(failed));
        members.insert("post_check".to_owned(), evidence);
        return Ok(StepEnd::Ends(refusal, members));
    };
    let mut steps: Vec<PlannedStep> = vec![
        (
            StepKind::Close,
            "runtime".to_owned(),
            json!({"rollback": true, "shutdown_wait_ms": loaded.settings.stop_shutdown_wait_ms}),
        ),
        (
            StepKind::ReverseFiles,
            "runtime".to_owned(),
            json!({"to": previous, "failed": failed}),
        ),
        (
            StepKind::Start,
            "runtime".to_owned(),
            json!({"commit": previous, "rollback": true}),
        ),
        (
            StepKind::PostCheck,
            "runtime".to_owned(),
            json!({"commit": previous, "rollback": true}),
        ),
    ];
    if let Some(reason) = &reason {
        steps.push((
            StepKind::ReleaseHold,
            "runtime".to_owned(),
            ReleaseIntent::value(reason, true),
        ));
    }
    // The planned steps not begun (the new build's checks, the release) are replaced.
    operation.skip_planned(n + 1, "rollback")?;
    operation.append_steps(steps)?;
    let mut evidence = evidence;
    evidence["rollback"] = json!({"to": previous, "failed": failed});
    Ok(StepEnd::Done(Some(evidence)))
}

/// Workflow #515 START-ROLLBACK (`contracts/install-cli.md`, "The return to the replaced
/// configuration"): the automatic return of a `config_replace` operation with a hold whose new
/// start (step `n`) ended without readiness, to the file it replaced. The same build runs, so no
/// rollback gate is judged. The rollback record (`to` the replaced file's SHA-256, `failed`
/// `["ready"]`) and the return's steps are journalled before anything acts, the planned steps not
/// begun (the new file's checks) done `{"skipped": "rollback"}`: the close (`rollback: true`;
/// nothing to close when no Runtime runs), `reverse_files` ([`reverse_config`]), the start on the
/// replaced file and its checks (`rollback: true`), and the release of the hold (when its checks
/// pass). Planned once: this step run again after a crash finds them journalled. The current step
/// is done with `evidence`. Fix round 2: the record is written before the steps, so a crash between
/// the writes leaves a record whose return never ran; [`config_returned`] judges an end by the
/// files put back (`reversed_at_unix_ms`), not by the record.
fn begin_config_rollback(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    evidence: Value,
) -> Result<StepEnd, Outcome> {
    let journal = operation.journal().clone();
    let to = journal
        .inputs
        .get(REPLACED_SHA256)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let failed = vec!["ready".to_owned()];
    let mut evidence = evidence;
    evidence["rollback"] = json!({"to": to, "failed": failed});
    if journal.steps[n..]
        .iter()
        .any(|step| of_rollback(&step.intent))
    {
        return Ok(StepEnd::Done(Some(evidence)));
    }
    let commit = journal.steps[n - 1]
        .intent
        .get("commit")
        .cloned()
        .unwrap_or(Value::Null);
    let mut steps: Vec<PlannedStep> = vec![
        (
            StepKind::Close,
            "runtime".to_owned(),
            json!({"rollback": true, "shutdown_wait_ms": loaded.settings.stop_shutdown_wait_ms}),
        ),
        (
            StepKind::ReverseFiles,
            "runtime".to_owned(),
            json!({"rollback": true, "to": to, "failed": failed}),
        ),
        (
            StepKind::Start,
            "runtime".to_owned(),
            json!({"commit": commit, "rollback": true}),
        ),
        (
            StepKind::PostCheck,
            "runtime".to_owned(),
            json!({"commit": commit, "rollback": true}),
        ),
    ];
    if let Some(reason) = hold_of(&journal) {
        steps.push((
            StepKind::ReleaseHold,
            "runtime".to_owned(),
            ReleaseIntent::value(&reason, true),
        ));
    }
    let started_at_unix_ms = operation.host().now_unix_ms();
    operation.record_rollback(RollbackRecord {
        started_at_unix_ms,
        to,
        failed,
        reversed_at_unix_ms: None,
    })?;
    operation.skip_planned(n + 1, "rollback")?;
    operation.append_steps(steps)?;
    Ok(StepEnd::Done(Some(evidence)))
}

/// Workflow #515 START-ROLLBACK fix round 2: whether the `config_replace` operation `journal`
/// returned to the file it replaced: its return's `reverse_files` put every swap back
/// (`reversed_at_unix_ms` recorded). A rollback record alone does not say so: it is written before
/// the return's steps, and a crash between the two writes leaves it with nothing returned, so that
/// `op resume` starts the new files again.
fn config_returned(journal: &journal::Journal) -> bool {
    journal
        .rollback
        .as_ref()
        .is_some_and(|rollback| rollback.reversed_at_unix_ms.is_some())
}

/// Workflow #515 START-ROLLBACK: whether a Runtime of `state_root` answers now (a status that
/// cannot be read counts as none).
fn answers(host: &dyn Host, state_root: &Path) -> bool {
    matches!(host.runtime().status(state_root), Ok(Some(_)))
}

/// Workflow #515 START-ROLLBACK: the evidence of the operation's own start (not a return's), `null`
/// when none recorded any.
fn candidate_start(journal: &journal::Journal) -> Value {
    journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::Start && !of_rollback(&step.intent))
        .and_then(|step| step.evidence.clone())
        .unwrap_or(Value::Null)
}

/// Workflow #515 START-ROLLBACK: the start path's own code a start step's evidence `started`
/// recorded (its `failure`, a warning's envelope), as an outcome; `None` when it recorded none.
fn recorded_failure(started: &Value) -> Option<Outcome> {
    serde_json::from_value::<OutcomeEnvelope>(started.get("failure")?.get("outcome")?.clone())
        .ok()
        .map(OutcomeEnvelope::into_outcome)
}

/// Workflow #515 START-ROLLBACK: the refusal of a `config_replace` operation whose new file did not
/// start: `runtime_start_failed` of `command`, `path` that start's log and the start path's own
/// code (`exited_during_startup` with its `exit_code` and `log`) as its cause, as the journal's
/// start step recorded them. Fix round 1 (the coordinator's ruling of 12-16): the cause of
/// `config_rolled_back`, the answer of a return whose every step ran ([`finish`]).
fn config_start_failed(command: InstallLocation, journal: &journal::Journal) -> Outcome {
    let started = candidate_start(journal);
    let refusal = super::refusal(command, InstallRefusal::RuntimeStartFailed);
    let refusal = match started.get("log").and_then(Value::as_str) {
        Some(log) => refusal.path(log),
        None => refusal,
    };
    match recorded_failure(&started) {
        Some(failure) => refusal.joined(CauseRelation::CausedBy, failure),
        None => refusal,
    }
}

/// Workflow #515 START-ROLLBACK (`contracts/install-cli.md`, "The return to the replaced
/// configuration"): the answer's `rollback` of a `config_replace` operation that began its return
/// to the file it replaced: `to` (that file's SHA-256); `candidate`, the new file's start that did
/// not come ready (`config_sha256` the new file's, `failure` the start path's own code, `terminal`
/// the code its start log ended with, `log`); `config_restored` (the swapped files are put back);
/// `runtime_running` (a Runtime answers now); the return's `start` and `post_check` once they ran;
/// `released` (its release handed the hold back).
fn config_rollback_value(journal: &journal::Journal, runtime_running: bool) -> Value {
    let started = candidate_start(journal);
    let terminal = started["attempts"]
        .as_array()
        .and_then(|attempts| attempts.last())
        .map_or(Value::Null, |attempt| attempt["terminal"].clone());
    let released = evidence_of(journal, StepKind::ReleaseHold, true)
        .iter()
        .any(|release| release.get("resumed").is_some());
    json!({
        "to": journal.rollback.as_ref().map(|rollback| rollback.to.clone()),
        "candidate": {
            "config_sha256": journal.inputs.get("config_sha256"),
            "failure": started["failure"],
            "terminal": terminal,
            "log": started["log"],
        },
        "config_restored": journal
            .rollback
            .as_ref()
            .is_some_and(|rollback| rollback.reversed_at_unix_ms.is_some()),
        "runtime_running": runtime_running,
        "start": evidence_of(journal, StepKind::Start, true).first(),
        "post_check": evidence_of(journal, StepKind::PostCheck, true).first(),
        "released": released,
    })
}

/// Workflow #515 START-ROLLBACK: of the `config_replace` operation `operation_id` whose return to
/// the file it replaced stopped before its end (the journal unfinished: a swap that could not be
/// put back; fix round 2: a close refused, or a Runtime found running before the files moved; a
/// crash), the members of the rescue module's answer: `operation_id`; `rollback`
/// ([`config_rollback_value`], with `stopped_at`, the first of the return's steps not done, `{n,
/// kind}`); `hold` kept; and `next` naming `op resume` of the operation alone (once the cause is
/// gone it closes, puts back what is left, starts, checks and releases). Fix round 2: never `undo`:
/// of a swap whose kept copy is gone it would set the new file aside and leave its path empty, and
/// with an actingd running it would move files under it. `None` for any other operation and for a
/// journal that cannot be read.
pub(crate) fn config_rollback_stopped(
    host: &dyn Host,
    paths: &Paths,
    state_root: &Path,
    operation_id: &str,
) -> Option<Map<String, Value>> {
    let operation =
        Operation::load(host, paths, operation_id, InstallLocation::ConfigReplace).ok()?;
    let journal = operation.journal();
    if journal.finished()
        || journal.kind != OperationKind::ConfigReplace
        || journal.rollback.is_none()
    {
        return None;
    }
    let mut rollback = config_rollback_value(journal, answers(host, state_root));
    if let Some(step) = journal
        .steps
        .iter()
        .find(|step| of_rollback(&step.intent) && step.state != StepState::Done)
    {
        rollback["stopped_at"] = json!({"n": step.n, "kind": step.kind});
    }
    let mut members = Map::new();
    members.insert("operation_id".to_owned(), json!(operation_id));
    members.insert("rollback".to_owned(), rollback);
    if let Some(reason) = hold_of(journal) {
        members.insert(
            "hold".to_owned(),
            HoldReport {
                reason: &reason,
                kept: true,
                release: None,
            }
            .value(),
        );
    }
    members.insert(
        "next".to_owned(),
        json!({"resume": ["op", "resume", operation_id]}),
    );
    Some(members)
}

/// Why the automatic rollback began: its reversal step's `failed`.
fn rollback_failed(journal: &journal::Journal) -> Vec<String> {
    journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::ReverseFiles)
        .and_then(|step| step.intent.get("failed"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The automatic rollback's reversal step after step `n` (the rollback's close).
fn reversal_after(journal: &journal::Journal, n: usize) -> Option<usize> {
    journal.steps[n..]
        .iter()
        .find(|step| step.kind == StepKind::ReverseFiles)
        .map(|step| step.n)
}

/// Whether the reversal step `reverse` journals the rollback gate's pass.
fn gate_passed(journal: &journal::Journal, reverse: usize) -> bool {
    journal.steps[reverse - 1]
        .evidence
        .as_ref()
        .and_then(|evidence| evidence.get("gate_passed"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The rollback gate toward the build the update replaced (the reversal step `reverse`'s `to`),
/// with this operation's S0. Workflow #421 6441776975 (P12): the rollback's close evaluates it
/// before the new Runtime closes (`runtime_closed` false), so its plan is a preview: the running
/// Runtime and its owner lock, which the close then ends, do not refuse it, and a running image
/// that would change and may not be renamed refuses as the plan after a close would. A gate that
/// passes journals the rollback and the pass in the reversal step's evidence and answers `None`;
/// one that fails answers [`StepEnd::Ends`] with the command's refusal `rollback_gate_failed` and
/// what stays: the new build and the hold (`next` names `release-hold`, and `install start` only
/// when no Runtime runs under the root, as after a new start that exited), the failed checks and
/// the gate's rows. A reversal that finds no pass journalled evaluates it after the close
/// (`runtime_closed`).
fn rollback_gate(
    operation: &mut Operation<'_>,
    reverse: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
    runtime_closed: bool,
) -> Result<Option<StepEnd>, Outcome> {
    let command = operation.journal().kind.location();
    let paths = operation.paths().clone();
    let to = operation.journal().steps[reverse - 1]
        .intent
        .get("to")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| state_invalid(command, paths.journal(operation.id()), None))?;
    let journal = operation.journal().clone();
    let failed = rollback_failed(&journal);
    let host = operation.host();
    let runtime_down =
        runtime_closed || launch::refuse_running(host, &paths, &loaded.state_root, command).is_ok();
    let mut members = hold_kept(&paths, hold_of(&journal).as_ref(), runtime_down);
    members.insert("failed_checks".to_owned(), json!(failed));
    if let Some(checked) = journal
        .steps
        .iter()
        .rev()
        .find(|step| {
            step.kind == StepKind::PostCheck
                && !of_rollback(&step.intent)
                && step
                    .evidence
                    .as_ref()
                    .is_some_and(|e| e.get("skipped").is_none())
        })
        .and_then(|step| step.evidence.clone())
    {
        members.insert("post_check".to_owned(), checked);
    }
    let refused_by = |cause: Outcome| {
        super::refusal(command, InstallRefusal::RollbackGateFailed)
            .rollback_gate_parts([RollbackGatePart::InterfaceEdges])
            .commit_sha(to.clone())
            .joined(CauseRelation::CausedBy, cause)
    };
    let planned = match plan::plan(
        host,
        &paths,
        PlanInputs {
            kind: PlanKind::Rollback,
            commit: to.clone(),
            accept_ledger_one_way: false,
            preview: !runtime_closed,
            operation: command,
        },
    ) {
        Ok(planned) => planned,
        Err(refused) => {
            return Ok(Some(StepEnd::Ends(
                refused_by(refused.into_answer().outcome),
                members,
            )));
        }
    };
    // LAB-DECOUPLE fix 1: an actingd that is not the new Runtime fails no gate: the close after it
    // waits for one, and what stays never keeps a build that failed its checks running.
    if !runtime_closed
        && let Some(found) = planned
            .running
            .blocked
            .iter()
            .find(|found| !found.image.is_daemon())
    {
        let blocked = super::refusal(command, InstallRefusal::RunningImageBlocks)
            .path(&found.image.path)
            .pid(found.image.pid);
        return Ok(Some(StepEnd::Ends(refused_by(blocked), members)));
    }
    let gate = update::gate(host, &paths, &planned);
    members.insert("gate".to_owned(), json!(gate.rows));
    if let Some(refusal) = gate.refusal(&planned) {
        return Ok(Some(StepEnd::Ends(refusal, members)));
    }
    notes.extend(
        gate.with_notes(super::done(command))
            .causes()
            .iter()
            .map(|link| link.outcome().clone()),
    );
    operation.record_rollback(RollbackRecord {
        started_at_unix_ms: host.now_unix_ms(),
        to,
        failed,
        reversed_at_unix_ms: None,
    })?;
    operation.progress(
        reverse,
        json!({"gate_passed": true, "rollback_gate": gate.rows}),
    )?;
    Ok(None)
}

/// The reversal: the rollback gate's pass, which the rollback's close journalled before it closed
/// the new Runtime (a reversal without one evaluates the gate now, once), then no actingd running
/// under the root (checked every time), then the operation's file steps reversed as `install
/// undo` reverses them (each displaced file kept), then the previous build verified in place.
fn reverse_files(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
) -> Result<StepEnd, Outcome> {
    // Workflow #515 START-ROLLBACK: a `config_replace` operation's return, its own branch.
    if operation.journal().kind == OperationKind::ConfigReplace {
        return reverse_config(operation, n, loaded);
    }
    let command = operation.journal().kind.location();
    let paths = operation.paths().clone();
    let step = operation.journal().steps[n - 1].clone();
    let to = step
        .intent
        .get("to")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| state_invalid(command, paths.journal(operation.id()), None))?;
    operation.start(n)?;
    if !gate_passed(operation.journal(), n)
        && let Some(end) = rollback_gate(operation, n, loaded, notes, true)?
    {
        return Ok(end);
    }
    // No program file is reversed under a running actingd, as `install undo` checks (re-review
    // S2 N4): also a rollback resumed past its gate. One found running leaves the operation
    // unfinished, its gate's pass journalled, for `install resume` once it is gone. LAB-DECOUPLE fix
    // 1: waited for first (unless the close waited it out); a child of a running Lab program is no
    // Runtime, so the files are reversed beside it, its image renamed aside as every other one is.
    let beside = launch::others_ended(
        operation.host(),
        &paths,
        &loaded.state_root,
        command,
        None,
        beside_wait_ms(operation.journal(), loaded),
    )?;
    if let Some(beside) = &beside
        && !beside.only_lab_children()
    {
        return Err(beside.refusal(command));
    }
    let ms2 = operation.host().now_unix_ms();
    let steps = operation.journal().steps.clone();
    let previous = operation.journal().previous.clone();
    let mut kept = Vec::new();
    for step in steps.iter().rev() {
        if !matches!(
            step.kind,
            StepKind::StageFile | StepKind::SwapFile | StepKind::RecordState
        ) || !matches!(step.state, StepState::Started | StepState::Done)
        {
            continue;
        }
        let evidence = super::undo::reverse_step(operation, step, &previous, ms2)?;
        kept.extend(evidence.iter().cloned());
        operation.undone(step.n, Some(json!({ "kept": evidence })))?;
    }
    // DEPLOY-READ (the coordinator's ruling of 12-20): the files of the previous build verified in
    // place, journalled for the operation's answer (`verified`).
    let verified = super::adopt::verify_live_as(command, &paths, &to)?.listed_files();
    if let Some(mut rollback) = operation.journal().rollback.clone() {
        rollback.reversed_at_unix_ms = Some(operation.host().now_unix_ms());
        operation.record_rollback(rollback)?;
    }
    let gate = operation.journal().steps[n - 1]
        .evidence
        .as_ref()
        .and_then(|evidence| evidence.get("rollback_gate"))
        .cloned();
    let mut evidence = json!({"to": to, "kept": kept, "gate_passed": true, "rollback_gate": gate});
    evidence[FILES_VERIFIED] = json!(verified);
    if let Some(beside) = &beside {
        evidence[launch::BESIDE] = beside.value();
    }
    Ok(StepEnd::Done(Some(evidence)))
}

/// Workflow #515 START-ROLLBACK (`contracts/install-cli.md`, "The return to the replaced
/// configuration"): the reversal of a `config_replace` operation's return. No owner lock held and no
/// actingd running under the root, checked every time (otherwise the operation stays unfinished,
/// as an update's reversal does); then each swap the operation made is put back as it was before
/// the operation ([`super::config_swap::put_back`]: a copy of the new file kept as its part, the
/// replaced file renamed over it in one replacing rename, both checked by their SHA-256, so no path
/// goes without a file), in the reverse of the order they were swapped in, the last one first, as
/// `install undo` puts them back ([`super::config_swap::put_back_order`]: a return stopped between
/// two of them leaves the state the forward order passes through, a handset the binding file does
/// not bind), each recorded undone once it is back; then each part set aside as `install undo` sets
/// it aside (`.abandoned-<ms2>`, kept), and the rollback record's `reversed_at_unix_ms`. A swap
/// that cannot be put back fails the step there (`swap_not_reversed` with `files`, the cause of
/// `install_operation_interrupted`): nothing more is put back or started, the hold stays, and `op
/// resume` goes on from that swap. Workflow #513 hot slice 1 fix round 1: a file from before that
/// another hand put back already ([`super::config_swap::back_already`], as a person does whose Runtime
/// does not come up) is the put-back, its swap recorded undone [`super::config_swap::BY_HAND`], and the
/// return goes on to its start; before, the operation's own version, gone with the file that hand
/// replaced, failed the step at every `op resume`, no Runtime running.
fn reverse_config(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let paths = operation.paths().clone();
    let to = operation.journal().steps[n - 1]
        .intent
        .get("to")
        .cloned()
        .unwrap_or(Value::Null);
    operation.start(n)?;
    launch::refuse_running(operation.host(), &paths, &loaded.state_root, command)?;
    let steps = operation.journal().steps.clone();
    let mut put_back = Vec::new();
    for swap in super::config_swap::put_back_order(&steps) {
        let mut record = json!({"kept": [], "put_back": true});
        if super::config_swap::back_already(operation, swap)? {
            record[super::config_swap::BY_HAND] = Value::Bool(true);
        } else {
            super::config_swap::put_back(operation, swap)?;
        }
        operation.undone(swap, Some(record))?;
        put_back.push(steps[swap - 1].target.clone());
    }
    let ms2 = operation.host().now_unix_ms();
    let previous = operation.journal().previous.clone();
    let mut kept = Vec::new();
    for step in steps.iter().rev().filter(|step| {
        step.kind == StepKind::StageFile
            && matches!(step.state, StepState::Started | StepState::Done)
    }) {
        let evidence = super::undo::reverse_step(operation, step, &previous, ms2)?;
        kept.extend(evidence.iter().cloned());
        operation.undone(step.n, Some(json!({ "kept": evidence })))?;
    }
    if let Some(mut rollback) = operation.journal().rollback.clone() {
        rollback.reversed_at_unix_ms = Some(operation.host().now_unix_ms());
        operation.record_rollback(rollback)?;
    }
    Ok(StepEnd::Done(Some(
        json!({"to": to, "put_back": put_back, "kept": kept}),
    )))
}

/// The deferred work a hold of `reason` recorded: the pause step of this operation, else of the
/// newest journalled operation whose hold has that reason (HOLD-WAIT: how its drains ended is no
/// longer read here, since no drain of a hold stops a run). `None` when none recorded it.
fn deferred_for(operation: &Operation<'_>, reason: &SchedulingPauseReason) -> Option<Value> {
    let of = |journal: &journal::Journal| {
        journal
            .steps
            .iter()
            .find(|step| {
                step.kind == StepKind::Pause
                    && PauseIntent::of(&step.intent).is_some_and(|intent| &intent.reason == reason)
            })
            .map(|step| {
                step.evidence
                    .as_ref()
                    .and_then(|evidence| evidence.get("deferred"))
                    .cloned()
            })
    };
    if let Some(found) = of(operation.journal()) {
        return found;
    }
    let paths = operation.paths();
    for id in journal::operation_ids(paths)
        .unwrap_or_default()
        .iter()
        .rev()
    {
        if let Ok(other) =
            Operation::load(operation.host(), paths, id, InstallLocation::ReleaseHold)
            && let Some(found) = of(other.journal())
        {
            return found;
        }
    }
    None
}

/// Workflow #513 hot slice 4 fix round 1: the journal of the change whose hold `reason` a release step
/// hands back: the operation's own, or, of a `release-hold`, the newest journalled operation whose pause
/// step took that reason (a `config_replace` that ended before its own release keeps its hold for it);
/// its own again when there is none. A journal that cannot be read counts for nothing, as for
/// [`owned_hold`].
fn change_released(
    operation: &Operation<'_>,
    reason: &SchedulingPauseReason,
) -> Result<journal::Journal, Outcome> {
    let own = operation.journal();
    if own.kind != OperationKind::ReleaseHold {
        return Ok(own.clone());
    }
    let paths = operation.paths();
    Ok(journal::operation_ids(paths)?
        .iter()
        .rev()
        .filter_map(|id| {
            Operation::load(operation.host(), paths, id, InstallLocation::ReleaseHold).ok()
        })
        .find(|other| {
            other.journal().steps.iter().any(|step| {
                step.kind == StepKind::Pause
                    && PauseIntent::of(&step.intent).is_some_and(|intent| &intent.reason == reason)
            })
        })
        .map_or_else(|| own.clone(), |other| other.journal().clone()))
}

/// Workflow #434 LAB-3 fix 1 and 2 (contracts/lab-two-entries.md §5: the rescue module hands back
/// only its own hold): the hold `reason` as the rescue module's journals in the root record it
/// (those with `initiator`; `current`, when given, stands for its journal on disk): `None` unless
/// the pause step of such a journal took that reason; else the instances those pause steps paused
/// (the pauses the Runtime accepted, `drained`, and the instances their `own_pauses` record shows
/// paused with the reason, each one of the step's intent) and the instances they were to pause.
/// No owner epoch and no revision is read (fix 2: the Runtime's restore numbers the pauses anew).
/// A journal that cannot be read counts for nothing, as for every reader that goes through the
/// journals; the operations folder that cannot be listed is the OS's failure. Since 0.12.201: nor does
/// an `instance device`'s without a restart but `current`: its pause waits for a person's resume of its
/// one instance, and several instances may wait so under the one reason, so another change that takes no
/// effect hands back its own alone, and `release-hold` of that reason stays `hold_not_owned`.
pub(crate) fn owned_hold(
    host: &dyn Host,
    paths: &Paths,
    reason: &SchedulingPauseReason,
    current: Option<&journal::Journal>,
) -> Result<Option<hold::OwnedHold>, Outcome> {
    let mut journals = Vec::new();
    for id in journal::operation_ids(paths)? {
        match current {
            Some(current) if current.operation_id == id => journals.push(current.clone()),
            _ => {
                if let Ok(other) = Operation::load(host, paths, &id, InstallLocation::ReleaseHold) {
                    journals.push(other.journal().clone());
                }
            }
        }
    }
    if let Some(current) = current
        && !journals
            .iter()
            .any(|journal| journal.operation_id == current.operation_id)
    {
        journals.push(current.clone());
    }
    let mut owned = None::<hold::OwnedHold>;
    let own = |journal: &journal::Journal| {
        current.is_some_and(|current| current.operation_id == journal.operation_id)
    };
    let moving = current.is_some_and(super::instance_change::moves_device);
    for journal in journals
        .iter()
        .filter(|journal| journal.initiator.is_some())
        .filter(|journal| {
            own(journal) || (!moving && !super::instance_change::moves_device(journal))
        })
    {
        for step in journal
            .steps
            .iter()
            .filter(|step| step.kind == StepKind::Pause)
        {
            let Some(intent) =
                PauseIntent::of(&step.intent).filter(|intent| &intent.reason == reason)
            else {
                continue;
            };
            let record = hold::OwnPauses::of(step.evidence.as_ref())
                .filter(|record| &record.reason == reason);
            // Workflow #421 INST-5b: the global pause the step recorded as its own, with the owner
            // epoch and the revision it recorded.
            let global = record.as_ref().and_then(hold::OwnPauses::recorded_global);
            let recorded = record
                .map(|record| record.revisions.into_keys().collect::<Vec<_>>())
                .unwrap_or_default();
            let paused = hold::drained_of(step.evidence.as_ref())
                .into_keys()
                .chain(recorded)
                .filter(|alias| intent.instances.contains(alias));
            let found = owned.get_or_insert_with(hold::OwnedHold::default);
            found.paused.extend(paused);
            found.intended.extend(intent.instances);
            if moving {
                // A pause with the same reason from a previous move is still there, not ours.
                // Let release_own report it as left, never as a pause this move set.
                found
                    .intended
                    .extend(super::instance_change::held_target(journal));
            }
            if global.is_some() {
                found.global = global;
            }
            // Workflow #513 B1-3b (the coordinator's ruling 103): and the target an `instance
            // remove`'s `op resume` held again with the reason, which its step `apply_change`
            // records (`super::instance_change::repaused_target`).
            if let Some(target) = super::instance_change::repaused_target(journal) {
                found.intended.insert(target.clone());
                found.paused.insert(target);
            }
        }
    }
    Ok(owned)
}

/// Workflow #434 LAB-3 fix 1 and 3 (contracts/lab-two-entries.md §5, §6): a rescue operation
/// refused after it paused instances and before anything changed on disk leaves no hold behind:
/// it hands its own pauses back at once ([`hold::release_own`]) and says so (`hold` `kept: false`
/// with the release's `resumed` and `left`; an instance left, which shows the hold's reason though
/// the pause step did not pause it, adds the note `hold_not_owned`). A hand-back that fails keeps
/// the hold (`kept: true`): the failure is a note and `next` names the operation's own
/// `release-hold` (the rescue module adds the other ways out). `runtime_down` adds `install
/// start` to `next` (the close was asked for).
pub(crate) fn hand_back_own(
    operation: &Operation<'_>,
    loaded: &Loaded,
    notes: &mut Vec<Outcome>,
    runtime_down: bool,
) -> Result<Map<String, Value>, Outcome> {
    hand_back_own_at(operation, &loaded.state_root, notes, runtime_down)
}

/// [`hand_back_own`] to the Runtime of `state_root` (Workflow #513 B1-3b: `instance remove`'s
/// refused apply and its undo, which hold no loaded root of their own there).
pub(crate) fn hand_back_own_at(
    operation: &Operation<'_>,
    state_root: &Path,
    notes: &mut Vec<Outcome>,
    runtime_down: bool,
) -> Result<Map<String, Value>, Outcome> {
    super::config_swap::fixed_bindings(operation.journal(), state_root)?;
    let command = operation.journal().kind.location();
    let paths = operation.paths().clone();
    let Some(reason) = hold_of(operation.journal()) else {
        return Ok(hold_kept(&paths, None, runtime_down));
    };
    let owned = owned_hold(operation.host(), &paths, &reason, Some(operation.journal()))?
        .unwrap_or_default();
    match hold::release_own(
        operation.host().runtime(),
        state_root,
        command,
        &reason,
        &owned,
        super::instance_change::moves_device(operation.journal()).then_some(operation.journal()),
    ) {
        Ok(released) => {
            if !released.left.is_empty() {
                notes.push(hold::not_owned(command, &reason, released.left.clone()));
            }
            let mut members = hold_kept(&paths, None, runtime_down);
            let kept = !released.left.is_empty()
                && super::instance_change::moves_device(operation.journal());
            if kept {
                super::instance_change::resume_for_release(operation.journal(), &mut members);
            }
            let release = json!(released);
            members.insert(
                "hold".to_owned(),
                HoldReport {
                    reason: &reason,
                    kept,
                    release: Some(&release),
                }
                .value(),
            );
            Ok(members)
        }
        Err(failed) => {
            let mut members = release_kept(&paths, &reason, runtime_down, &failed);
            super::instance_change::resume_for_release(operation.journal(), &mut members);
            notes.push(failed.refusal);
            Ok(members)
        }
    }
}

/// Workflow #513 B1-3b (the coordinator's ruling 100): whether the answer's members a hand-back gave
/// ([`hand_back_own_at`]) say the hold was handed back (`hold.kept` false); a hand-back the Runtime
/// did not take keeps it.
pub(crate) fn handed_back(members: &Map<String, Value>) -> bool {
    members
        .get("hold")
        .and_then(|hold| hold.get("kept"))
        .and_then(Value::as_bool)
        == Some(false)
}

fn release_hold(
    operation: &mut Operation<'_>,
    n: usize,
    loaded: &Loaded,
) -> Result<StepEnd, Outcome> {
    let command = operation.journal().kind.location();
    let paths = operation.paths().clone();
    let intent: ReleaseIntent = operation.intent(n)?;
    let reason = intent.reason;
    // A rollback whose previous build's checks failed keeps the hold.
    if intent.rollback {
        let checks_failed = operation.journal().steps[..n - 1]
            .iter()
            .rev()
            .find(|earlier| earlier.kind == StepKind::PostCheck)
            .and_then(|earlier| earlier.evidence.as_ref())
            .and_then(|evidence| evidence.get("failed"))
            .and_then(Value::as_array)
            .is_some_and(|failed| !failed.is_empty());
        if checks_failed {
            return Ok(StepEnd::Done(Some(
                ReleaseEvidence {
                    reason: &reason,
                    skipped: Some("post_check_failed"),
                    resumed: None,
                    global_resumed: false,
                    held_again: None,
                    handed_back: None,
                    backends: None,
                    selfchecks_failed: None,
                }
                .value(),
            )));
        }
    }
    // Since 0.12.200 (the coordinator's ruling of 12-28 on an emulator renumbered): the pause the
    // operation set stays for a person to look when the emulator under the new number is not known to
    // have the name the one before had. Another party's pause, which stays anyway, is none of it.
    let device = super::instance_change::DeviceSaid::of(operation.journal());
    if let Some(said) = device.as_ref().filter(|said| said.kept)
        && owned_hold(operation.host(), &paths, &reason, Some(operation.journal()))?
            .is_some_and(|owned| !owned.paused.is_empty())
    {
        // `op resume` took the change for made with no Runtime running. With none now either, the step
        // ends refused as the release of any hold does then, the answer saying what to look at before
        // the pause ends; one started since keeps the pause, which its start restored.
        if !said.checked {
            operation.start(n)?;
            let runtime = operation.host().runtime();
            if let Err(failed) = hold::release_status(runtime, &loaded.state_root, command) {
                let mut members = release_kept(&paths, &reason, false, &failed);
                members.insert(super::instance_change::DEVICE.to_owned(), said.answer(true));
                return Ok(StepEnd::Ends(failed.refusal, members));
            }
        }
        return Ok(StepEnd::Done(Some(
            ReleaseEvidence {
                reason: &reason,
                skipped: Some(super::instance_change::DEVICE_TO_CHECK),
                resumed: None,
                global_resumed: false,
                held_again: None,
                handed_back: None,
                backends: None,
                selfchecks_failed: None,
            }
            .value(),
        )));
    }
    // Workflow #513 hot slice 4 fix round 1: read before anything is asked of the Runtime.
    let change = change_released(operation, &reason)?;
    operation.start(n)?;
    let host = operation.host();
    let runtime = host.runtime();
    // Workflow #434 LAB-3 fix 1 and 2: the rescue module hands back only its own hold: the
    // instances its pause step paused, each while its pause shows the hold's reason, in whatever
    // owner epoch the Runtime runs now. Workflow #421 INST-5b: and first the global pause its
    // pause step set (`global_resumed`). Workflow #453 S3: an instance the Runtime held again
    // instead is recorded as such (`held_again`), not as resumed.
    let released = if super::Face::of(operation.journal()).rescue() {
        let Some(owned) = owned_hold(host, &paths, &reason, Some(operation.journal()))? else {
            return Ok(StepEnd::Ends(
                hold::not_owned(command, &reason, Vec::new()),
                Map::new(),
            ));
        };
        // C3 (the coordinator's ruling of 12-08 on the Lab's gaps): a placement's release, its
        // items placed and checked, waits for its busy instances within `install.hot.idle_wait_ms`;
        // one still owed then fails the step, which stays started for `op resume`
        // (`super::place::release_waiting`).
        if operation.journal().kind == OperationKind::PackPlace {
            super::place::release_waiting(operation, n, loaded, &reason, &owned)?
                .map_err(hold::ReleaseFailed::before_any)
        } else {
            hold::release_own(runtime, &loaded.state_root, command, &reason, &owned, None)
        }
    } else {
        hold::release(runtime, &loaded.state_root, command, &reason)
    };
    let released = match released {
        Ok(released) if released.left.is_empty() => released,
        // An instance that shows the hold's reason though its pause step did not pause it is not
        // the module's pause: left as it is, and the release says so. Every pause of the module's
        // own is handed back by then, so nothing of its own stays paused (`kept: false`) and no
        // `next` is owed.
        Ok(released) => {
            let refusal = hold::not_owned(command, &reason, released.left.clone());
            let release = json!(released);
            let mut members = Map::new();
            members.insert(
                "hold".to_owned(),
                HoldReport {
                    reason: &reason,
                    kept: false,
                    release: Some(&release),
                }
                .value(),
            );
            return Ok(StepEnd::Ends(refusal, members));
        }
        // INSTALL-BUSY (HR1): every pause was asked; what was handed back and what was not is the
        // kept hold's `release`.
        Err(failed) => {
            let mut members = release_kept(&paths, &reason, false, &failed);
            // Since 0.12.200: the instance's pause is another party's, and before it ends somebody has to
            // look at the changed emulator all the same.
            if let Some(said) = device.as_ref().filter(|said| said.kept) {
                members.insert(
                    super::instance_change::DEVICE.to_owned(),
                    said.answer(false),
                );
            }
            return Ok(StepEnd::Ends(failed.refusal, members));
        }
    };
    let released_at = host.now_unix_ms();
    let deferred = deferred_for(operation, &reason);
    let plan_after = runtime.plan(&loaded.state_root);
    let handed_back = hold::hand_back(
        deferred.as_ref(),
        &released.resumed,
        plan_after.as_ref(),
        released_at,
    );
    // Workflow #513 hot slice 4 (`contracts/install-cli.md`, "Replacing the configuration without a
    // restart"): the resume opened the backends a changed entry names for the first time. Ones that do
    // not open end the operation refused, its hold handed back and the file in place: never done. Fix
    // round 1: a `release-hold` too, of the change that kept this hold; it also names every other
    // instance whose reconnect failed.
    let backends = super::instance_change::BackendsSaid::of(&change, &released);
    // Since 0.12.200: and of a changed emulator, which that reconnect opened for the first time.
    let selfchecks_failed = (operation.journal().kind == OperationKind::ReleaseHold
        || device.is_some())
    .then(|| super::instance_change::selfchecks_failed(&released))
    .flatten();
    let evidence = ReleaseEvidence {
        reason: &reason,
        skipped: None,
        resumed: Some(&released.resumed),
        global_resumed: released.global,
        held_again: (!released.held_again.is_empty()).then_some(released.held_again.as_slice()),
        handed_back: Some(&handed_back),
        backends: backends.as_ref().map(|said| &said.value),
        selfchecks_failed,
    }
    .value();
    let Some((alias, failed)) = backends.and_then(|said| Some((said.alias, said.failed?))) else {
        return Ok(StepEnd::Done(Some(evidence)));
    };
    let mut members = Map::new();
    members.insert(
        "hold".to_owned(),
        HoldReport {
            reason: &reason,
            kept: false,
            release: Some(&evidence),
        }
        .value(),
    );
    super::instance_change::say_backends(&change, Some(&evidence), &mut members);
    members.insert(
        "failed_checks".to_owned(),
        json!([super::instance_change::SELF_CHECK]),
    );
    operation.close_with_end(n, evidence);
    let refusal = super::refusal(command, InstallRefusal::PostCheckFailed)
        .alias(alias)
        .count(1_u32)
        .caused_by(failed);
    Ok(StepEnd::Ends(refusal, members))
}

/// Whether `notes` already carry the caveat `caveat`.
fn has(notes: &[Outcome], caveat: InstallCaveat) -> bool {
    notes
        .iter()
        .any(|note| note.value("install_caveat").and_then(Value::as_str) == Some(caveat.as_str()))
}

/// The caveat of a hold that an answer must carry (review S2 M6, decision 75's gap): the held
/// instances whose owed idle wakes could not be read and are derived again by the Runtime
/// (`idle_wakes_rederived`). Those of this operation's own pause step, else (a release of the
/// hold) of the newest pause step with the released reason. Added once. HOLD-WAIT: the other gap,
/// runs a drain stopped at a checkpoint (`runs_not_continued`), has no source any more: a tool's
/// hold stops no run.
fn hold_caveats(operation: &Operation<'_>, config: &Value, notes: &mut Vec<Outcome>) {
    let journal = operation.journal();
    let command = journal.kind.location();
    let own = journal
        .steps
        .iter()
        .find(|step| step.kind == StepKind::Pause && step.state == StepState::Done)
        .map(|step| {
            (
                step.evidence
                    .as_ref()
                    .and_then(|evidence| evidence.get("deferred"))
                    .cloned(),
                PauseIntent::of(&step.intent).map(|intent| intent.instances),
            )
        });
    let (deferred, held) = match own {
        Some(found) => found,
        None if journal.kind == OperationKind::ReleaseHold => {
            let Some(reason) = hold_of(journal) else {
                return;
            };
            let deferred = deferred_for(operation, &reason);
            let held = deferred
                .as_ref()
                .and_then(|deferred| deferred.get("instances"))
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(|row| Some(row.get("alias")?.as_str()?.to_owned()))
                        .collect()
                });
            (deferred, held)
        }
        None => return,
    };
    let waking = hold::idle_waking(config, &held.unwrap_or_default());
    if waking > 0
        && hold::idle_wakes_unread(deferred.as_ref())
        && !has(notes.as_slice(), InstallCaveat::IdleWakesRederived)
    {
        notes.push(super::caveat(command, InstallCaveat::IdleWakesRederived).count(waking));
    }
}

/// Workflow #434 LAB-3 (contracts/lab-two-entries.md §6): the caveat `guard_failed` of an
/// operation the rescue module began, for every journalled guard row that did not pass (an
/// informational one aside), added once; nothing for `actingctl install`, whose guards refused.
pub(crate) fn guard_caveats(operation: &Operation<'_>, notes: &mut Vec<Outcome>) {
    let journal = operation.journal();
    if !super::Face::of(journal).rescue() || has(notes.as_slice(), InstallCaveat::GuardFailed) {
        return;
    }
    notes.extend(guards::noted(
        journal.kind.location(),
        guards::failed_in(&journal.guards),
    ));
}

/// Ends `operation` refused: its result recorded and `current.json` retired; the answer carries
/// `members` (what stays: the hold, the build) and the hold's caveats.
pub(crate) fn end(
    operation: Operation<'_>,
    refusal: Outcome,
    mut members: Map<String, Value>,
    mut notes: Vec<Outcome>,
    loaded: &Loaded,
) -> Result<Answer, Outcome> {
    // Workflow #515 START-ROLLBACK: a `config_replace` operation that returned to the file it
    // replaced says where it stands in every refused end (its return's start or release refused):
    // `rollback`, whether a Runtime answers now read here. Fix round 2: once its files are back
    // ([`config_returned`]); a refused close of the return no longer ends the operation.
    if operation.journal().kind == OperationKind::ConfigReplace
        && config_returned(operation.journal())
        && !members.contains_key("rollback")
    {
        let running = answers(operation.host(), &loaded.state_root);
        members.insert(
            "rollback".to_owned(),
            config_rollback_value(operation.journal(), running),
        );
    }
    // LAB-DECOUPLE fix 1: a return that ends before its last step (its start, its release) still says
    // what the operation was refused for.
    let blocked = return_evidence(operation.journal()).map(|evidence| {
        let beside = evidence[launch::BESIDE].clone();
        let refusal = return_refusal(operation.journal().kind.location(), &beside);
        (beside, refusal)
    });
    let refusal = match blocked {
        Some((beside, blocked)) => {
            members.insert(BLOCKED_BY.to_owned(), beside);
            refusal.joined(CauseRelation::Related, blocked)
        }
        None => refusal,
    };
    hold_caveats(&operation, &loaded.config, &mut notes);
    guard_caveats(&operation, &mut notes);
    say_unresolved(operation.journal(), &mut members, &mut notes);
    // Since 0.12.205: of an operation refused before it started a Runtime nothing runs on the file yet.
    let started = operation
        .journal()
        .steps
        .iter()
        .any(|step| step.kind == StepKind::Start && step.state == StepState::Done);
    if started {
        say_unbound(&operation, &mut members, &mut notes);
    }
    // The operation's id on the family's own refusal; a fatal cause that tops it (the
    // fatal-link rule) keeps its own values.
    let refusal = if refusal.is(crate::codes::ActingctlCode::InstallCommandRefused) {
        refusal.install_operation_id(operation.id().to_owned())
    } else {
        refusal
    };
    let refusal = plan::with_notes(refusal, &notes);
    operation.finish(&refusal)?;
    Ok(Answer {
        members,
        outcome: refusal,
        text: None,
    })
}

/// The counts of an update's file steps, for its answer.
pub(crate) struct FileCounts {
    pub(crate) replaced: usize,
    pub(crate) added: usize,
}

/// DEPLOY-READ (since 0.12.182, the coordinator's ruling of 12-20): the member of the evidence of
/// an update's or rollback's `verify_tree` step, and of an automatic rollback's `reverse_files`,
/// that counts the files the step verified in the live tree (both manifests' entries), which the
/// operation's answer gives as `verified`.
pub(crate) const FILES_VERIFIED: &str = "files_verified";

/// The evidence of a `verify_tree` step that verified `count` files ([`FILES_VERIFIED`]).
pub(crate) fn files_verified(count: usize) -> Value {
    let mut evidence = json!({});
    evidence[FILES_VERIFIED] = json!(count);
    evidence
}

/// DEPLOY-READ (the coordinator's ruling of 12-20): the `verified` of an update or rollback: the
/// files the last verification of the live tree in `journal` verified, as its step journalled them
/// ([`FILES_VERIFIED`]): an automatic rollback's `reverse_files` (the previous build verified in
/// place) when one ran, else `verify_tree`; the tree is not hashed again for it. A step that
/// journalled no count (an operation a build before 0.12.182 began, finished by this one) counts
/// the entries of the live `runtime\` and `tools\` manifests, hashing no file. A manifest that
/// cannot be read is the refusal `live_build_invalid` of `command` naming it, its read's failure as
/// the cause, which the answer notes beside `verified` 0: never a silent 0.
fn verified_count(
    journal: &journal::Journal,
    paths: &Paths,
    command: InstallLocation,
) -> Result<usize, Outcome> {
    let recorded = journal
        .steps
        .iter()
        .rev()
        .find(|step| {
            matches!(step.kind, StepKind::VerifyTree | StepKind::ReverseFiles)
                && step.state == StepState::Done
        })
        .and_then(|step| step.evidence.as_ref())
        .and_then(|evidence| evidence.get(FILES_VERIFIED))
        .and_then(Value::as_u64)
        .and_then(|count| usize::try_from(count).ok());
    if let Some(count) = recorded {
        return Ok(count);
    }
    let mut count = 0;
    for half in [Half::Runtime, Half::Tools] {
        let dir = paths.root.join(half.dir());
        let listed = manifest::read_manifest(&dir).map_err(|cause| {
            super::refusal(command, InstallRefusal::LiveBuildInvalid)
                .path(dir.join(manifest::MANIFEST_FILE))
                .caused_by(cause)
        })?;
        count += listed.files.len();
    }
    Ok(count)
}

/// The evidence of every step of `kind` that ran, in order: the operation's own steps, or with
/// `rollback` an automatic rollback's.
fn evidence_of(journal: &journal::Journal, kind: StepKind, rollback: bool) -> Vec<Value> {
    journal
        .steps
        .iter()
        .filter(|step| step.kind == kind && of_rollback(&step.intent) == rollback)
        .filter_map(|step| step.evidence.clone())
        .filter(|evidence| evidence.get("skipped").is_none())
        .collect()
}

/// The end of an operation whose steps all ran: its outcome by kind (an update or rollback
/// done, or refused `deploy_rolled_back` after an automatic rollback; a stop, start or release
/// done; Workflow #515 START-ROLLBACK, a `config_replace` that returned to the file it replaced
/// refused `config_rolled_back`) with the operation's members, its caveats as `note` links.
pub(crate) fn finish(
    operation: Operation<'_>,
    mut notes: Vec<Outcome>,
    counts: FileCounts,
    loaded: &Loaded,
) -> Result<Answer, Outcome> {
    hold_caveats(&operation, &loaded.config, &mut notes);
    guard_caveats(&operation, &mut notes);
    // #503 INST-KEEP: what an update's `prune` left or dropped, read from its evidence.
    notes.extend(super::keep::notes(operation.journal()));
    let journal = operation.journal().clone();
    let paths = operation.paths().clone();
    let command = journal.kind.location();
    let operation_id = operation.id().to_owned();
    let target = journal
        .inputs
        .get("commit")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let starts = evidence_of(&journal, StepKind::Start, false);
    let checks = evidence_of(&journal, StepKind::PostCheck, false);
    let mut releases = evidence_of(&journal, StepKind::ReleaseHold, false);
    releases.extend(evidence_of(&journal, StepKind::ReleaseHold, true));
    let released = releases
        .iter()
        .any(|release| release.get("resumed").is_some());
    let reason = hold_of(&journal);
    let mut members = Map::new();
    let mut insert = |name: &str, value: Value| {
        members.insert(name.to_owned(), value);
    };
    insert("operation_id", json!(operation_id));
    let outcome = match journal.kind {
        OperationKind::Update | OperationKind::Rollback => {
            // DEPLOY-READ (the coordinator's ruling of 12-20): the count its verification
            // journalled ([`verified_count`]); one that cannot be read is 0 and noted.
            let verified = match verified_count(&journal, &paths, command) {
                Ok(count) => count,
                Err(unread) => {
                    notes.push(unread);
                    0
                }
            };
            insert("from_commit", json!(journal.previous.live));
            insert("to_commit", json!(target));
            insert("replaced", json!(counts.replaced));
            insert("added", json!(counts.added));
            insert("verified", json!(verified));
            if !starts.is_empty() {
                insert("start", starts[0].clone());
            }
            if !checks.is_empty() {
                insert("post_check", checks[0].clone());
            }
            match &journal.rollback {
                Some(rollback) => {
                    insert(
                        "rollback",
                        json!({
                            "to": rollback.to,
                            "start": evidence_of(&journal, StepKind::Start, true).first(),
                            "post_check": evidence_of(&journal, StepKind::PostCheck, true).first(),
                            "released": released,
                        }),
                    );
                    match return_evidence(&journal) {
                        // LAB-DECOUPLE fix 1: no file changed and no build was judged, so this is the
                        // plan's own refusal of the process that stayed, never `deploy_rolled_back`;
                        // the files its plan counts were not touched.
                        Some(evidence) => {
                            let beside = &evidence[launch::BESIDE];
                            insert(BLOCKED_BY, beside.clone());
                            for untouched in ["replaced", "added", "verified"] {
                                insert(untouched, json!(0));
                            }
                            return_refusal(command, beside)
                                .install_operation_id(operation_id.clone())
                        }
                        None => {
                            insert("failed_checks", json!(rollback.failed));
                            super::refusal(command, InstallRefusal::DeployRolledBack)
                                .commit_sha(rollback.to.clone())
                                .count(rollback.failed.len())
                                .install_operation_id(operation_id.clone())
                        }
                    }
                }
                None => {
                    // Register §1.242: never a command certain to be refused.
                    if !super::undo::edges_refuse_undo(operation.host(), &paths, loaded, &journal) {
                        insert(
                            "next",
                            json!({"undo": ["install", "undo", "--root", paths.plain, "--operation", operation_id]}),
                        );
                    }
                    super::done(command)
                        .install_operation_id(operation_id.clone())
                        .commit_sha(target.clone().unwrap_or_default())
                        .installation_changed(true)
                }
            }
        }
        OperationKind::Stop => {
            insert("s0", json!(journal.s0));
            insert(
                "held",
                evidence_of(&journal, StepKind::Pause, false)
                    .first()
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            super::done(command)
                .install_operation_id(operation_id.clone())
                .installation_changed(false)
        }
        OperationKind::Start => {
            let started = starts.first().cloned().unwrap_or(Value::Null);
            if !checks.is_empty() {
                insert("post_check", checks[0].clone());
            }
            let ready = &started["ready"];
            let mut done = super::done(command)
                .install_operation_id(operation_id.clone())
                .installation_changed(false);
            if let Some(pid) = ready["pid"].as_u64() {
                done = done.pid(pid);
            }
            if let Some(epoch) = ready["owner_epoch"].as_str() {
                done = done.owner_epoch(epoch);
            }
            if let Some(log) = started["log"].as_str() {
                done = done.log(log);
            }
            insert("start", started);
            done
        }
        OperationKind::ReleaseHold => {
            let resumed = releases
                .first()
                .and_then(|release| release.get("resumed"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            insert("release", releases.first().cloned().unwrap_or(Value::Null));
            super::done(command)
                .install_operation_id(operation_id.clone())
                .count(resumed)
        }
        // Workflow #434 LAB-3: the rescue module's `config replace` (and `config restore`): the
        // configuration kept aside, the start and its checks.
        OperationKind::ConfigReplace => {
            insert(
                "backup",
                journal.inputs.get("backup").cloned().unwrap_or(Value::Null),
            );
            insert(
                "config_sha256",
                journal
                    .inputs
                    .get("config_sha256")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            if !starts.is_empty() {
                insert("start", starts[0].clone());
            }
            if !checks.is_empty() {
                insert("post_check", checks[0].clone());
            }
            // Workflow #513 B1-2 fix round 1 (the coordinator's ruling 35): `instance add` applied
            // without a restart: what its apply recorded as its checks, and, done with no Runtime
            // to check it, the start and the undo.
            if let Some((record, next)) =
                super::instance_change::finished(&journal, &paths, &operation_id)
            {
                insert("post_check", record);
                if let Some(next) = next {
                    insert("next", next);
                }
            }
            // Workflow #515 START-ROLLBACK: the new file did not start and the operation returned
            // to the file it replaced by itself: never a success. Fix round 1 (the coordinator's
            // ruling of 12-16; one code, one end): every step of the return ran, so the refusal is
            // `config_rolled_back`, caused by the new start's `runtime_start_failed` (its log, its
            // start path's code as its own cause); `rollback` says the file is back and whether a
            // Runtime answers now. Fix round 2: judged by the files put back ([`config_returned`]),
            // not by the record: one a crash left before the return's steps, its new files started
            // by `op resume`, is the operation's own end.
            if config_returned(&journal) {
                let running = answers(operation.host(), &loaded.state_root);
                insert("rollback", config_rollback_value(&journal, running));
                super::refusal(command, InstallRefusal::ConfigRolledBack)
                    .install_operation_id(operation_id.clone())
                    .joined(
                        CauseRelation::CausedBy,
                        config_start_failed(command, &journal),
                    )
            } else {
                super::done(command)
                    .install_operation_id(operation_id.clone())
                    .installation_changed(true)
            }
        }
        // Workflow #434 LAB-3: the rescue module's `place`: the game, each item placed and the
        // checks after the placement.
        OperationKind::PackPlace => {
            insert(
                "game",
                journal.inputs.get("game").cloned().unwrap_or(Value::Null),
            );
            insert(
                "placed",
                json!(evidence_of(&journal, StepKind::PackItem, false)),
            );
            if !checks.is_empty() {
                insert("checks", checks[0].clone());
            }
            super::done(command)
                .install_operation_id(operation_id.clone())
                .installation_changed(true)
        }
        // Workflow #453 S9: the rescue module's `vision place`: each file placed, the check after
        // them and its `undo`.
        OperationKind::VisionPlace => {
            let finished = super::vision::finished(&journal, &paths);
            for (name, value) in finished.members {
                insert(name.as_str(), value);
            }
            finished.outcome
        }
        // Workflow #453 S4: the rescue module's `new` ends by its own code (`super::new`). External
        // runners L3: so does its `external-runner host place` (`super::runner_host`).
        OperationKind::ReleaseStage
        | OperationKind::Adopt
        | OperationKind::New
        | OperationKind::RunnerHostPlace => {
            return Err(operation.interrupted(state_invalid(
                command,
                paths.journal(&operation_id),
                None,
            )));
        }
    };
    // Workflow #513 B1-3b (the coordinator's ruling 93): the hold of `instance remove` went with the
    // instance its apply removed (or that the next start of its file does not hold): none stays.
    let hold_gone = super::instance_change::removes(&journal);
    // Since 0.12.201: that of `instance device` without a restart is said by its own end, below.
    let hold_said = super::instance_change::moves_device(&journal);
    if let Some(reason) = &reason
        && !released
        && !hold_gone
        && !hold_said
        && matches!(
            journal.kind,
            OperationKind::Update
                | OperationKind::Rollback
                | OperationKind::Stop
                | OperationKind::ConfigReplace
                | OperationKind::PackPlace
        )
    {
        members.extend(hold_kept(&paths, Some(reason), false));
    } else if let (Some(reason), Some(release)) = (&reason, releases.last()) {
        members.insert(
            "hold".to_owned(),
            HoldReport {
                reason,
                kept: false,
                release: Some(release),
            }
            .value(),
        );
    }
    super::instance_change::say_backends(&journal, releases.last(), &mut members);
    if let Some(said) = super::instance_change::DeviceSaid::of(&journal) {
        let hold_kept = !handed_back(&members);
        members.insert(
            super::instance_change::DEVICE.to_owned(),
            said.answer(hold_kept),
        );
    }
    super::instance_change::say_moved(&journal, &mut members);
    say_unresolved(&journal, &mut members, &mut notes);
    say_unbound(&operation, &mut members, &mut notes);
    let outcome = plan::with_notes(outcome, &notes);
    operation.finish(&outcome)?;
    Ok(Answer {
        members,
        outcome,
        text: None,
    })
}

/// The steps of a composite update: the hold and the close, the update's own steps, then with
/// `--start` the start and the post-start checks, and the release unless
/// `install.hold_after_start` keeps the hold.
fn composite_steps(
    planned: &Planned,
    ms: u64,
    hold: &HoldInputs,
    held: &[String],
    start: bool,
    loaded: &Loaded,
) -> Vec<PlannedStep> {
    let settings = &loaded.settings;
    let mut steps = vec![
        (
            StepKind::Pause,
            "runtime".to_owned(),
            hold::pause_intent(hold, held, settings.stop_drain_timeout_ms),
        ),
        (
            StepKind::Close,
            "runtime".to_owned(),
            json!({"shutdown_wait_ms": settings.stop_shutdown_wait_ms}),
        ),
    ];
    steps.extend(update::update_steps(planned, ms));
    if start {
        let commit = json!({"commit": planned.target.commit});
        steps.push((StepKind::Start, "runtime".to_owned(), commit.clone()));
        steps.push((StepKind::PostCheck, "runtime".to_owned(), commit));
        if !settings.hold_after_start {
            steps.push((
                StepKind::ReleaseHold,
                "runtime".to_owned(),
                ReleaseIntent::value(&hold.reason, false),
            ));
        }
    }
    steps
}

/// The hold's S0, the guards and the deferred record, read from the running Runtime before
/// anything changes; the guards' refusal as an answer with their rows. Workflow #434 LAB-3: the
/// hold's inputs as the operation takes them (in the rescue module every pause found on an
/// instance is a known pause), and the guards' caveat when the rescue module went on past a row.
pub(crate) struct HoldStart {
    pub(crate) seen: super::runtime::RuntimeSeen,
    pub(crate) config: super::runtime::ConfigSeen,
    pub(crate) held: Vec<String>,
    pub(crate) rows: Vec<guards::GuardRow>,
    pub(crate) deferred: Value,
    pub(crate) hold: HoldInputs,
}

/// Workflow #434 LAB-3 (contracts/lab-two-entries.md §5): the rescue module's hold: every pause
/// `seen` shows on an instance, other than the hold's own, is a known pause, kept and listed.
pub(crate) fn known_from(seen: &super::runtime::RuntimeSeen, hold: &HoldInputs) -> HoldInputs {
    HoldInputs {
        reason: hold.reason.clone(),
        known: pauses_seen(seen, Some(&hold.reason)),
        only: hold.only.clone(),
        global: hold.global,
    }
}

/// Every pause `seen` shows on an instance, by alias, but those with the reason `except`.
fn pauses_seen(
    seen: &super::runtime::RuntimeSeen,
    except: Option<&SchedulingPauseReason>,
) -> BTreeMap<String, String> {
    seen.instances
        .iter()
        .filter_map(|instance| {
            let pause = instance.pause.as_ref()?;
            (Some(&pause.reason) != except)
                .then(|| (instance.alias.clone(), pause.reason.as_str().to_owned()))
        })
        .collect()
}

/// The hold's reads and guards from the running Runtime, before anything is paused or recorded.
/// PAUSE-EXPIRY fix round 2: `deadlines` says what the hold does with another party's pause that
/// has a deadline on an instance it takes ([`hold::DeadlinePauses`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn hold_start(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    operation: InstallLocation,
    hold: &HoldInputs,
    with_memory: bool,
    acks: &[String],
    face: super::Face,
    deadlines: hold::DeadlinePauses,
) -> Result<Result<HoldStart, Answer>, Outcome> {
    let runtime = host.runtime();
    let seen = match runtime.status(&loaded.state_root) {
        Ok(Some(seen)) => seen,
        Ok(None) => {
            return Err(super::refusal(operation, InstallRefusal::RuntimeNotRunning)
                .path(&loaded.state_root));
        }
        Err(cause) => {
            return Err(
                super::refusal(operation, InstallRefusal::ProcessesUnreadable)
                    .joined(CauseRelation::CausedBy, cause),
            );
        }
    };
    // Since 0.12.201: `instance device` without a restart holds its one instance with the reason an
    // earlier change of this or another instance shows while it waits for a person's resume. Such a
    // pause refuses nothing: it is another command's, listed as a known one and never taken.
    let shared = hold.only.is_some()
        && hold.reason.as_str() == super::instance_device::DEVICE_CHANGED_PAUSE_REASON;
    // Workflow #434 LAB-3 fix 1: the rescue module's hold never takes a pause it did not set: a
    // reason an instance shows already (`down --reason`) refuses before anything is paused.
    if face.rescue() && !shared {
        let showing = seen
            .instances
            .iter()
            .filter(|instance| {
                instance
                    .pause
                    .as_ref()
                    .is_some_and(|pause| pause.reason == hold.reason)
            })
            .map(|instance| instance.alias.clone())
            .collect::<Vec<_>>();
        if !showing.is_empty() {
            return Err(hold::not_owned(operation, &hold.reason, showing));
        }
    }
    let config = runtime
        .config(&loaded.state_root, &paths.root)
        .map_err(|cause| hold::stop_failed(operation, cause))?;
    let plan_seen = runtime.plan(&loaded.state_root);
    let mut hold = if face.rescue() {
        known_from(&seen, hold)
    } else {
        hold.clone()
    };
    if shared {
        hold.known = pauses_seen(&seen, None);
    }
    // PAUSE-EXPIRY fix round 1 (`contracts/scheduling-pause.md`, "Persistence and expiry"): a
    // pause with a deadline ends by itself. Fix round 2 (the coordinator's rule): a hold that
    // stops or restarts the Runtime anyway borrows it as another party's pause without a deadline
    // (`Borrow`: listed as a known pause, never released by the hold); every other one is refused
    // here, `scheduling_pause_held_until_deadline` its causes, one per such instance, before
    // anything is recorded or paused. Only the instances the hold takes count (`only`).
    if deadlines == hold::DeadlinePauses::Refuse
        && let Some(refusal) = hold::held_until_deadline(
            &seen,
            seen.instances
                .iter()
                .filter(|instance| {
                    hold.only
                        .as_ref()
                        .is_none_or(|only| only.contains(&instance.alias))
                })
                .map(|instance| instance.alias.as_str()),
            &hold.reason,
            operation,
        )
    {
        return Err(refusal);
    }
    let mut held = hold::held_instances(&seen, &hold.reason);
    if let Some(only) = &hold.only {
        held.retain(|alias| only.contains(alias));
    }
    if shared {
        held.retain(|alias| !hold.known.contains_key(alias));
    }
    let now = host.now_unix_ms();
    let mut rows = vec![
        guards::foreign_pauses(&seen, Some(&hold.reason), &hold.known),
        guards::schedule_near(plan_seen.as_ref(), now, &held, &loaded.settings),
        guards::adb(host, paths, &loaded.config, &loaded.settings),
    ];
    if with_memory {
        // Before the stop the running Runtime's working set counts: the stop releases it (review
        // S2 M2).
        rows.push(guards::memory_before_stop(host, paths, &loaded.settings));
    }
    if let Err(refusal) = guards::judge(face, operation, &rows, acks) {
        return Ok(Err(
            Answer::new(refusal).with("guards", guards::values(&rows))?
        ));
    }
    let deferred = hold::deferred_of(now, &seen, plan_seen.as_ref(), &held);
    Ok(Ok(HoldStart {
        seen,
        config,
        held,
        rows,
        deferred,
        hold,
    }))
}

/// Opens a composite update or rollback (`update apply … --stop --hold …`): the hold's reads and
/// guards from the running Runtime, then the operation with S0, the guards, the
/// acknowledgments, the configuration file's SHA-256 (what `config` is judged against) and the
/// deferred record journalled. A running image that would change and may not be renamed refuses
/// before anything else.
#[allow(clippy::too_many_arguments)]
pub(crate) fn open_composite<'h>(
    host: &'h dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    planned: &Planned,
    hold: &HoldInputs,
    start: bool,
    acks: &[String],
    face: super::Face,
) -> Result<Result<Operation<'h>, Answer>, Outcome> {
    let operation = planned.inputs.operation;
    if let Some(blocked) = planned.running.blocked.first() {
        let refusal = super::refusal(operation, InstallRefusal::RunningImageBlocks)
            .path(&blocked.image.path)
            .pid(blocked.image.pid);
        return Ok(Err(planned.answer(refusal)?));
    }
    // PAUSE-EXPIRY fix round 2: a pause with a deadline is borrowed only when the build installed
    // reads deadlines (its `runtime-client`); else it would come back without one at the start.
    let deadlines = hold::deadlines_for_install(planned.target.speaks().as_ref());
    let begun = match hold_start(
        host, paths, loaded, operation, hold, start, acks, face, deadlines,
    )? {
        Ok(begun) => begun,
        Err(answer) => return Ok(Err(answer)),
    };
    let hold = &begun.hold;
    // Workflow #434 LAB-3: the rescue module takes no acknowledgment (§5); a one-way edge it
    // passed is journalled `one_way`.
    let mut acknowledged = if planned.inputs.accept_ledger_one_way && !face.rescue() {
        vec!["accept_ledger_one_way".to_owned()]
    } else {
        Vec::new()
    };
    acknowledged.extend(acks.iter().map(|ack| format!("guard:{ack}")));
    let opening = Opening {
        kind: match planned.inputs.kind {
            PlanKind::Update => OperationKind::Update,
            PlanKind::Rollback => OperationKind::Rollback,
        },
        initiator: face.initiator(),
        one_way: face.rescue() && planned.one_way(),
        inputs: json!({
            "commit": planned.target.commit,
            "accept_ledger_one_way": planned.inputs.accept_ledger_one_way,
            "stop": true,
            "hold": hold.reason,
            "known_pauses": hold.known,
            "start": start,
            "config_sha256": loaded.config_sha256,
        }),
        plan_id: Some(planned.id.clone()),
        plan: Some(planned.document.clone()),
        acknowledged,
        s0: Some(hold::s0_of(&begun.seen, &begun.config)),
        previous: Previous {
            live: Some(planned.live.commit.clone()),
            state: Some(planned.state.clone()),
        },
    };
    let mut opened = Operation::open(host, paths, opening, |ms| {
        composite_steps(planned, ms, hold, &begun.held, start, loaded)
    })?;
    opened
        .record_guards(guards::values(&begun.rows), acks)
        .map_err(|cause| opened.interrupted(cause))?;
    opened
        .progress(1, json!({"deferred": begun.deferred}))
        .map_err(|cause| opened.interrupted(cause))?;
    Ok(Ok(opened))
}

/// The flags `install stop` takes (Workflow #434 LAB-5B1c).
pub(crate) static STOP_FLAGS: FlagLists = FlagLists {
    with_value: &["--root", "--hold"],
    lists: &["--known-pause", "--ack-guard"],
    switches: &[],
};

/// `install stop --root <root> --hold <reason> [--known-pause ALIAS=REASON]... [--ack-guard
/// <id>]...`. Workflow #434 LAB-3: the rescue module's `down` runs it with its face.
pub(crate) fn stop_command(
    words: &[&str],
    host: &dyn Host,
    face: super::Face,
) -> Result<Answer, Outcome> {
    const STOP: InstallLocation = InstallLocation::Stop;
    let flags = Flags::parse_by(words, &STOP_FLAGS)?;
    let paths = super::resolve_root(&flags)?;
    let hold = match hold::parse_hold(&flags)? {
        Some(hold) => hold,
        None => {
            return Err(flags
                .required("--hold")
                .err()
                .unwrap_or_else(|| super::unusable("--hold")));
        }
    };
    let acks = guards::parse_acks(&flags.list("--ack-guard"))?;
    journal::refuse_unfinished(STOP, &paths)?;
    let loaded = plan::load(&paths, STOP)?;
    let begun = match hold_start(
        host,
        &paths,
        &loaded,
        STOP,
        &hold,
        false,
        &acks,
        face,
        hold::DeadlinePauses::Borrow,
    )? {
        Ok(begun) => begun,
        Err(answer) => return Ok(answer),
    };
    let hold = begun.hold.clone();
    let opening = Opening {
        kind: OperationKind::Stop,
        initiator: face.initiator(),
        one_way: false,
        inputs: json!({
            "hold": hold.reason,
            "known_pauses": hold.known,
            "config_sha256": loaded.config_sha256,
        }),
        plan_id: None,
        plan: None,
        acknowledged: acks.iter().map(|ack| format!("guard:{ack}")).collect(),
        s0: Some(hold::s0_of(&begun.seen, &begun.config)),
        previous: Previous {
            live: loaded.state.live.as_ref().map(|live| live.commit.clone()),
            state: None,
        },
    };
    let settings = &loaded.settings;
    let mut operation = Operation::open(host, &paths, opening, |_| {
        vec![
            (
                StepKind::Pause,
                "runtime".to_owned(),
                hold::pause_intent(&hold, &begun.held, settings.stop_drain_timeout_ms),
            ),
            (
                StepKind::Close,
                "runtime".to_owned(),
                json!({"shutdown_wait_ms": settings.stop_shutdown_wait_ms}),
            ),
        ]
    })?;
    operation
        .record_guards(guards::values(&begun.rows), &acks)
        .map_err(|cause| operation.interrupted(cause))?;
    operation
        .progress(1, json!({"deferred": begun.deferred}))
        .map_err(|cause| operation.interrupted(cause))?;
    update::run(operation, &loaded, update::Entered::Continued)
}

/// Whether a start log (`actingd-<ms>.log`) newer than `since_unix_ms` lies in a log folder of
/// `root`: a Runtime started since then (the watchdog, a reboot, another start).
fn started_since(host: &dyn Host, root: &std::path::Path, since_unix_ms: u64) -> bool {
    host.log_dirs(root).iter().any(|directory| {
        std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.strip_prefix("actingd-")?.strip_suffix(".log"))
                    .and_then(|ms| ms.parse::<u64>().ok())
                    .is_some_and(|ms| ms > since_unix_ms)
            })
    })
}

/// The S0 and the hold of the newest journalled operation that stopped the Runtime: what a
/// standalone start's post-start checks judge against; none when a Runtime started after that
/// operation ended (review S2 L4: its S0 is no longer what this start restores). Workflow #454
/// (register §1.348): and whether its close recorded the Runtime it stopped in its root's first
/// epoch, only when that operation began no start of its own after the close (a start it made
/// is the one that followed S0's Runtime, and it may have written the seeding marker).
fn last_stop(host: &dyn Host, paths: &Paths) -> Option<(String, journal::S0, Option<Value>, bool)> {
    for id in journal::operation_ids(paths)
        .unwrap_or_default()
        .iter()
        .rev()
    {
        let Ok(loaded) = Operation::load(host, paths, id, InstallLocation::Start) else {
            continue;
        };
        let journal = loaded.journal();
        if let Some(s0) = &journal.s0
            && s0.epoch.is_some()
        {
            if journal
                .finished_at_unix_ms
                .is_none_or(|finished| started_since(host, &paths.root, finished))
            {
                return None;
            }
            let hold = journal
                .steps
                .iter()
                .find(|step| step.kind == StepKind::Pause)
                .map(|step| step.intent.clone());
            let first_epoch = !journal
                .steps
                .iter()
                .any(|step| step.kind == StepKind::Start && step.state != StepState::Planned)
                && closed_first_epoch(journal, journal.steps.len() + 1);
            return Some((id.clone(), s0.clone(), hold, first_epoch));
        }
    }
    None
}

/// The flags `install start` takes (Workflow #434 LAB-5B1c).
pub(crate) static START_FLAGS: FlagLists = FlagLists {
    with_value: &["--root"],
    lists: &["--ack-guard"],
    switches: &[],
};

/// The answer's member of a start with the change it ended first ([`super::settle_answered`]).
const SETTLED_OPERATION: &str = "settled_operation";

/// `install start --root <root> [--ack-guard <id>]...`. Workflow #434 LAB-3: the rescue module's
/// `up` runs it with its face. Since 0.12.205 an unfinished change whose success is recorded is ended
/// first and named in the answer, started or refused.
pub(crate) fn start_command(
    words: &[&str],
    host: &dyn Host,
    face: super::Face,
) -> Result<Answer, Outcome> {
    let flags = Flags::parse_by(words, &START_FLAGS)?;
    let paths = super::resolve_root(&flags)?;
    let acks = guards::parse_acks(&flags.list("--ack-guard"))?;
    let Some(settled) = super::settle_answered(host, &paths, InstallLocation::Start)? else {
        return start_root(host, &paths, &acks, face);
    };
    start_root(host, &paths, &acks, face)
        .unwrap_or_else(Answer::new)
        .with(SETTLED_OPERATION, settled)
}

/// The start of `paths`'s Runtime with the acknowledged guards `acks`.
fn start_root(
    host: &dyn Host,
    paths: &Paths,
    acks: &[String],
    face: super::Face,
) -> Result<Answer, Outcome> {
    const START: InstallLocation = InstallLocation::Start;
    journal::refuse_unfinished(START, paths)?;
    let loaded = plan::load(paths, START)?;
    let _lock = WriterLock::take(paths, loaded.settings.lock_wait_ms, START)?;
    journal::refuse_unfinished(START, paths)?;
    let live = super::adopt::verify_live(START, paths)?;
    launch::refuse_running(host, paths, &loaded.state_root, START)?;
    // The configuration passes the check-config of the build in `runtime\`.
    let checked = programs::check_config(
        host,
        &paths.root.join(Half::Runtime.dir()),
        &paths.config(),
        None,
        Deadline::check_config(&loaded.settings),
    )
    .map_err(|failure| {
        failure.onto(
            super::refusal(START, InstallRefusal::CheckConfigUnanswered)
                .commit_sha(live.commit.clone()),
        )
    })?;
    if !checked.passed() {
        return Err(super::refusal(START, InstallRefusal::ConfigRefusedByTarget)
            .commit_sha(live.commit.clone())
            .joined(CauseRelation::CausedBy, checked.received));
    }
    let rows = vec![guards::adb(host, paths, &loaded.config, &loaded.settings)];
    if let Err(refusal) = guards::judge(face, START, &rows, acks) {
        return Answer::new(refusal).with("guards", guards::values(&rows));
    }
    let stopped = last_stop(host, paths);
    let mut inputs = json!({
        "commit": live.commit,
        "s0_from": stopped.as_ref().map(|(id, _, _, _)| id),
        "hold_intent": stopped.as_ref().and_then(|(_, _, hold, _)| hold.clone()),
        "config_sha256": loaded.config_sha256,
    });
    // Workflow #454 (register §1.348): the stopping operation's close recorded its Runtime in its
    // root's first epoch; this start's checks read it here (absent otherwise).
    if stopped
        .as_ref()
        .is_some_and(|(_, _, _, first_epoch)| *first_epoch)
    {
        inputs["first_epoch"] = json!(true);
    }
    let opening = Opening {
        kind: OperationKind::Start,
        initiator: face.initiator(),
        one_way: false,
        inputs,
        plan_id: None,
        plan: None,
        acknowledged: acks.iter().map(|ack| format!("guard:{ack}")).collect(),
        s0: stopped.map(|(_, s0, _, _)| s0),
        previous: Previous {
            live: Some(live.commit.clone()),
            state: None,
        },
    };
    let commit = live.commit.clone();
    let mut operation = Operation::open(host, paths, opening, |_| {
        vec![
            (
                StepKind::Start,
                "runtime".to_owned(),
                json!({"commit": commit}),
            ),
            (
                StepKind::PostCheck,
                "runtime".to_owned(),
                json!({"commit": commit}),
            ),
        ]
    })?;
    operation
        .record_guards(guards::values(&rows), acks)
        .map_err(|cause| operation.interrupted(cause))?;
    update::run(operation, &loaded, update::Entered::Continued)
}

/// The flags `install release-hold` takes (Workflow #434 LAB-5B1c).
pub(crate) static RELEASE_HOLD_FLAGS: FlagLists = FlagLists {
    with_value: &["--root", "--reason"],
    lists: &[],
    switches: &[],
};

/// `install release-hold --root <root> --reason <reason>`. Workflow #434 LAB-3: the rescue
/// module's `release-hold` runs it with its face.
pub(crate) fn release_hold_command(
    words: &[&str],
    host: &dyn Host,
    face: super::Face,
) -> Result<Answer, Outcome> {
    const RELEASE: InstallLocation = InstallLocation::ReleaseHold;
    let flags = Flags::parse_by(words, &RELEASE_HOLD_FLAGS)?;
    let paths = super::resolve_root(&flags)?;
    let reason = SchedulingPauseReason::new(flags.required("--reason")?)
        .map_err(|_| super::unusable("--reason"))?;
    journal::refuse_unfinished(RELEASE, &paths)?;
    let loaded = plan::load(&paths, RELEASE)?;
    // Workflow #434 LAB-3 fix 1: the rescue module hands back only a hold one of its journals
    // recorded in its pause step; any other reason, another party's above all, refuses before
    // anything is asked of the Runtime.
    if face.rescue() && owned_hold(host, &paths, &reason, None)?.is_none() {
        return Err(hold::not_owned(RELEASE, &reason, Vec::new()));
    }
    let not_running = match host.runtime().status(&loaded.state_root) {
        Ok(Some(_)) => None,
        Ok(None) => Some((
            super::refusal(RELEASE, InstallRefusal::RuntimeNotRunning)
                .path(loaded.state_root.as_path()),
            true,
        )),
        Err(cause) => Some((
            super::refusal(RELEASE, InstallRefusal::RuntimeNotRunning)
                .joined(CauseRelation::CausedBy, cause),
            false,
        )),
    };
    if let Some((refusal, runtime_down)) = not_running {
        // Workflow #434 LAB-3 fix 2: the module's own hold stays paused: its answer says so
        // (`kept: true`) and `next` names the ways out (`up` when no Runtime runs).
        if face.rescue() {
            return Ok(Answer {
                members: hold_kept(&paths, Some(&reason), runtime_down),
                outcome: refusal,
                text: None,
            });
        }
        return Err(refusal);
    }
    let opening = Opening {
        kind: OperationKind::ReleaseHold,
        initiator: face.initiator(),
        one_way: false,
        inputs: json!({"hold": reason}),
        plan_id: None,
        plan: None,
        acknowledged: Vec::new(),
        s0: None,
        previous: Previous {
            live: loaded.state.live.as_ref().map(|live| live.commit.clone()),
            state: None,
        },
    };
    let operation = Operation::open(host, &paths, opening, |_| {
        vec![(
            StepKind::ReleaseHold,
            "runtime".to_owned(),
            ReleaseIntent::value(&reason, false),
        )]
    })?;
    update::run(operation, &loaded, update::Entered::Continued)
}

/// The flags `install guards` takes (Workflow #434 LAB-5B1c).
pub(crate) static GUARDS_FLAGS: FlagLists = FlagLists {
    with_value: &["--root", "--for", "--hold"],
    lists: &["--known-pause"],
    switches: &[],
};

/// `install guards --root <root> --for stop|start [--hold <reason>] [--known-pause
/// ALIAS=REASON]...`: the guards the command would evaluate now; nothing changes. A hot
/// placement's guards come with INST-4. `count` is how many guards would refuse. Workflow #434
/// LAB-3: in the rescue module's `guards` every pause found on an instance is known, and `count`
/// is how many rows the operation would note (none refuses).
pub(crate) fn guards_command(
    words: &[&str],
    host: &dyn Host,
    face: super::Face,
) -> Result<Answer, Outcome> {
    const GUARDS: InstallLocation = InstallLocation::GuardsReport;
    let flags = Flags::parse_by(words, &GUARDS_FLAGS)?;
    let paths = super::resolve_root(&flags)?;
    let loaded = plan::load(&paths, GUARDS)?;
    let runtime = host.runtime();
    let rows = match flags.required("--for")? {
        "stop" => {
            let hold = hold::parse_hold(&flags)?;
            let known = hold
                .as_ref()
                .map(|hold| hold.known.clone())
                .unwrap_or_default();
            let mut rows = Vec::new();
            match runtime.status(&loaded.state_root) {
                Ok(Some(seen)) => {
                    let held = match &hold {
                        Some(hold) => hold::held_instances(&seen, &hold.reason),
                        None => seen
                            .instances
                            .iter()
                            .filter(|instance| instance.pause.is_none())
                            .map(|instance| instance.alias.clone())
                            .collect(),
                    };
                    let plan = runtime.plan(&loaded.state_root);
                    let known = if face.rescue() {
                        pauses_seen(&seen, hold.as_ref().map(|hold| &hold.reason))
                    } else {
                        known
                    };
                    rows.push(guards::foreign_pauses(
                        &seen,
                        hold.as_ref().map(|hold| &hold.reason),
                        &known,
                    ));
                    rows.push(guards::schedule_near(
                        plan.as_ref(),
                        host.now_unix_ms(),
                        &held,
                        &loaded.settings,
                    ));
                }
                Ok(None) => {
                    for guard in [InstallGuard::ForeignPauses, InstallGuard::ScheduleNear] {
                        rows.push(guards::GuardRow {
                            id: guard.as_str(),
                            guard,
                            result: guards::GuardResult::NotEvaluated,
                            values: json!({"runtime": "not_running"}),
                            ackable: true,
                            informational: guard == InstallGuard::ScheduleNear,
                        });
                    }
                }
                Err(failure) => {
                    return Err(super::refusal(GUARDS, InstallRefusal::ProcessesUnreadable)
                        .joined(CauseRelation::CausedBy, failure));
                }
            }
            rows.push(guards::adb(host, &paths, &loaded.config, &loaded.settings));
            rows
        }
        "start" => vec![
            guards::memory(host, &loaded.settings),
            guards::adb(host, &paths, &loaded.config, &loaded.settings),
        ],
        _ => return Err(super::unusable("--for")),
    };
    let failing = rows.iter().filter(|row| row.refuses()).count();
    let done = plan::with_notes(
        super::done(GUARDS).count(failing),
        &plan::retired_caveats(GUARDS, &loaded.settings),
    );
    Answer::new(done).with("guards", guards::values(&rows))
}

/// `--detach`: the same command run again without it, through the watchdog's manual-run method,
/// its output appended to `install\detached-<ms>.log`; the answer is at once, with the process
/// id and the log, and `install status` follows the operation.
pub(crate) fn detach(
    host: &dyn Host,
    paths: &Paths,
    words: &[&str],
    operation: InstallLocation,
) -> Result<Answer, Outcome> {
    let verb = match operation {
        InstallLocation::RollbackApply => "rollback",
        _ => "update",
    };
    let mut arguments = vec!["install".to_owned(), verb.to_owned(), "apply".to_owned()];
    let mut index = 0;
    while index < words.len() {
        let word = words[index];
        if word == "--detach" {
            index += 1;
            continue;
        }
        if word == "--root" {
            arguments.push(word.to_owned());
            arguments.push(paths.plain.clone());
            index += 2;
            continue;
        }
        arguments.push(word.to_owned());
        index += 1;
    }
    super::files::create_dir_all(&paths.install())?;
    let log = paths
        .install()
        .join(format!("detached-{}.log", host.now_unix_ms()));
    let pid = host.detach(&arguments, &paths.root, &log)?;
    Answer::new(
        super::done(operation)
            .installation_changed(false)
            .pid(pid)
            .log(&log),
    )
    .with("detached", true)?
    .with("log", super::files::plain(&log))?
    .with(
        "next",
        json!({"status": ["install", "status", "--root", paths.plain]}),
    )
}
