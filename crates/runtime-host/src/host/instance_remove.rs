// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-3a (the coordinator's rulings of 12-05 on removing an instance while the
//! Runtime runs): the apply of an `ApplyInstanceChange` (`dry_run` false) whose file removes one
//! emulator or fixture instance that is in no device group. The instance leaves the running
//! Runtime without a restart, without a global pause and without touching another instance; the
//! standard is a start of the applied file: what the Runtime holds of the instance afterwards is
//! what such a start would hold of it, nothing.
//!
//! - **The command** is the add's (`instance_add.rs`): the client's command record and
//!   `command.received` first, a refusal `command.rejected` alone, a completed apply ended by
//!   `command.validated`. The file is read by the add's own read; a removal goes on here.
//! - **Everything that may refuse, before anything is written or closed.** A handset, a member of
//!   a device group and an instance the Runtime does not hold are `unsupported_change` naming it
//!   (`HostShared::removal_refusal`, a dry run's check too), so they take the restart path; a
//!   removal names no added registration. The dry run's checks (`check_over_candidate`, the
//!   removed instance the target, so its instruction values are dropped as a start drops them and
//!   another's dropped or superseded refuses). Then, under the instance's admission guard, taken
//!   without waiting, the instance must be quiet (`instance_not_quiet` otherwise, nothing waited
//!   for): paused at stage `released`, no client's reset owed, no lease of its device, no queued
//!   entry, no ladder, no contained run, no policy run registered (held by its worker or left for
//!   the reconciliation), and, when a session is
//!   open, its device out of the takeover cool-down (the session's close lease would be refused
//!   then). Under the configuration's gate, held to the end, the dry run's checks once more, and
//!   every configuration fact the apply records built and checked as the ledger takes it
//!   (`candidate_invalid`, the record's refusal its cause); the pause rows it records are those
//!   recorded before less the instance's.
//! - **Then nothing turns back.** The instance's session is closed, under its admission guard,
//!   through the fenced close every dedicated close takes (a resource-close lease, its record and,
//!   unconfirmed, its fence, as the current rules say); a close that fails is recorded so and the
//!   instance goes all the same. Then the records: `host.scheduling_pause` without the instance's
//!   pause (a restart drops it too), then the configuration facts of the file (`config.subsystems`,
//!   `config.selection`, a `config_override_dropped` note of each of its instruction values,
//!   `host.config_overrides` when its rows changed, each `config.parameters.<section>` that
//!   changed). `host.start_pause_applied` is not recorded again: a start of the file keeps the row
//!   of an id it does not configure until the fact's next record, which drops it (`start_pause.rs`),
//!   so the apply leaves it as such a start does. No record kind is new.
//! - **Memory.** The monitor registry's alias first (a probe read due before finds it gone,
//!   `monitor_control.rs`); then, under the policy's lock, which every evaluation reads its inputs
//!   under, so an evaluation sees all of the instance or none of it: the configuration over the
//!   file in effect, the backend table's entry, the registration, the instance table's record (the
//!   places of the others numbered again by the file's order) and the policy inputs replaced, the
//!   remedy table and its variable table marked to be built again. Then, each by its own lock: the
//!   pause table's and the first-start rule's memory of it, the idle planner's (`host.idle_state`
//!   recorded when what it keeps changed), the recognition binding, the worker (its sender dropped,
//!   its thread joined at the shutdown), the scheduler's state of its device, and every map of the
//!   host that holds it by id or alias (a person's wait, a fence, an unavailability, an entry block,
//!   the failure pairs, the ladder windows and their counter, the emulator watch's counts, the
//!   observe marks, the touch history, a stopped run, the routine summary, the fact refresh
//!   recorder, the performance measurement, its admission guard and queue-order lock), and the
//!   process images handed over again. What a restart does not touch is not touched: the fact
//!   store, the ledger's history, the decision memory and the goal pages. The emulator is not
//!   stopped. From the session's close on, a failure is the Runtime's own (fatal); the next start
//!   of the file reaches the state the apply would have left.
//! - **Lock order**: `instance_change_gate` -> the instance's admission guard -> the
//!   configuration's gate -> (the close's own locks; the pause persist gate -> the pause table;
//!   the monitor registry; `policy` -> `policy_inputs` -> `registered_instances` -> the instance
//!   table and the backend table's map; then each leaf alone). No path takes the instance's guard
//!   under the policy's lock blocking: an evaluation dispatches only an instance that is not
//!   paused and asks a guard without waiting.

use super::instance_change::{CheckedCandidate, instance_change};
use super::resource_close::RetainedClose;
use super::runtime_config::AppliedConfigFacts;
use super::*;
use crate::codes::InstanceChangeProblem;
use actingcommand_contract::InstancePauseStage;
use actingcommand_runtime_config::RestoreNote;

/// What a removal took before it closed anything (module documentation).
struct RemovePlan {
    candidate: ReassembledCandidate,
    host: RuntimeHostConfig,
    alias: String,
    instance_id: InstanceId,
    registry: Arc<dyn crate::InstanceRegistry>,
}

/// The refusal or the plan of a removal; the outer error is the Runtime's own failure.
type RemovePlanned = Result<Result<RemovePlan, InstanceChangeRefusal>, RequestFailure>;

/// `instance_not_quiet` naming `alias`.
fn not_quiet(alias: &str) -> InstanceChangeRefusal {
    InstanceChangeRefusal::new(InstanceChangeProblem::InstanceNotQuiet).with_alias(alias)
}

impl HostShared {
    /// Workflow #513 B1-3a (module documentation): the removal a dry run answers and an apply
    /// makes only of an emulator or fixture instance the Runtime holds, in no device group:
    /// `unsupported_change` naming `alias` for an instance the Runtime does not hold as `alias`,
    /// a handset (bound or not, of either system), or a member of a device group (with its
    /// entry's `device_group` as the key); `None` for a removal it makes.
    pub(super) fn removal_refusal(
        &self,
        alias: &str,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<InstanceChangeRefusal>> {
        let unsupported = || {
            InstanceChangeRefusal::new(InstanceChangeProblem::UnsupportedChange).with_alias(alias)
        };
        let handset = {
            let registered = lock(
                &self.registered_instances,
                HostLocation::ApplyInstanceChange,
            )?;
            match registered.get(&instance_id) {
                Some(instance) if instance.instance_alias == alias => instance
                    .bound_adb_endpoint()
                    .and_then(ResolvedAdbEndpoint::handset)
                    .is_some(),
                _ => return Ok(Some(unsupported())),
            }
        };
        if handset {
            return Ok(Some(unsupported()));
        }
        if self.in_device_group(instance_id)? {
            return Ok(Some(
                unsupported().with_keys([format!("instances[{alias}].device_group")]),
            ));
        }
        Ok(None)
    }

    /// Workflow #513 B1-3a (module documentation): the apply of a removal, on the file the apply
    /// read (`applied`) and the backend table that takes the change (`registry`), under the
    /// command's `links` and the instance change gate the caller holds. A refusal is Denied
    /// `instance_change_refused` with its `command.rejected` and changes and closes nothing; a
    /// completed apply answers the change (`dry_run` false) with `command.validated` as its
    /// terminal.
    pub(super) fn apply_removed_instance(
        &self,
        links: EventLinksDraft,
        applied: AppliedConfiguration,
        registry: Arc<dyn crate::InstanceRegistry>,
        config_sha256: &str,
    ) -> Result<OperationSuccess, RequestFailure> {
        let plan = match self.plan_removed_instance(applied, registry)? {
            Ok(plan) => plan,
            Err(refused) => return Err(self.refuse_instance_change(links, refused)),
        };
        // The coordinator's ruling: quiet under the instance's admission guard, never waited for.
        let instance_guard = self.instance_guard(plan.instance_id)?;
        let admission = match instance_guard.try_lock() {
            Ok(admission) => admission,
            Err(std::sync::TryLockError::WouldBlock) => {
                return Err(self.refuse_instance_change(links, not_quiet(&plan.alias)));
            }
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err(RequestFailure::poison_without_terminal(lock_poison_error(
                    HostLocation::LockInstanceAdmission,
                )));
            }
        };
        if !self.removed_instance_quiet(&plan.alias, plan.instance_id)? {
            drop(admission);
            return Err(self.refuse_instance_change(links, not_quiet(&plan.alias)));
        }
        // Held to the end: no instruction commits between the checks and the configuration in
        // effect over the file.
        let config_gate = lock(
            &self.config_override_gate,
            HostLocation::ApplyInstanceChange,
        )?;
        let target = crate::failure_identity::identifier_text(&plan.instance_id);
        let checked = match self.check_over_candidate(&plan.candidate, Some(target.as_str()))? {
            Ok(checked) => checked,
            Err(refused) => {
                drop(config_gate);
                drop(admission);
                return Err(self.refuse_instance_change(links, refused));
            }
        };
        let facts = Self::applied_config_facts(
            &plan.candidate.manifest,
            plan.host.config_selection.as_ref(),
            &checked.current,
            &checked.over,
        );
        if let Some(refused) = refused_removal_record(&plan.alias, &facts) {
            drop(config_gate);
            drop(admission);
            return Err(self.refuse_instance_change(links, refused));
        }
        // From the session's close on nothing turns back: every failure is the Runtime's own.
        let fatal = RuntimeHostError::into_fatal;
        self.close_removed_session(plan.instance_id, links.clone(), &admission)
            .map_err(fatal)?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Closed)?;
        self.record_removed_instance(&plan, facts, &checked.notes)
            .map_err(fatal)?;
        let change = instance_change(plan.candidate.clone(), false);
        self.retire_removed_instance(plan, checked).map_err(fatal)?;
        let adopted = self
            .instance_reassembler
            .as_ref()
            .is_some_and(|reassembler| reassembler.adopt(config_sha256));
        if !adopted {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::RuntimeComponentNotPrepared,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        drop(config_gate);
        drop(admission);
        let event = self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::validated(
                EventAction::RuntimeAction,
                EffectDisposition::Performed,
                AuditInput::new(),
            ),
        )?;
        // The instance set changed: the policy driver evaluates again.
        self.policy_wakes
            .raise_change(event.event_type(), PolicyTrigger::FactsChanged);
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: RuntimeResult::InstanceChangeApplied { change },
            failure_outcome: None,
        })
    }

    /// The refusals of a removal that need no guard (module documentation): its instance, a
    /// registration added (none is), the removal this Runtime makes, and the dry run's checks.
    /// Nothing is written.
    fn plan_removed_instance(
        &self,
        applied: AppliedConfiguration,
        registry: Arc<dyn crate::InstanceRegistry>,
    ) -> RemovePlanned {
        let AppliedConfiguration {
            candidate,
            host,
            added,
        } = applied;
        let Some((alias, instance_id)) = candidate.instance.clone() else {
            return Ok(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::UnsupportedChange,
            )));
        };
        if added.is_some() {
            return Ok(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::UnsupportedChange,
            )
            .with_alias(&alias)));
        }
        if let Some(refused) = self.removal_refusal(&alias, instance_id)? {
            return Ok(Err(refused));
        }
        // The dry run's checks; they are made again under the configuration's gate.
        let target = crate::failure_identity::identifier_text(&instance_id);
        if let Err(refused) = self.check_over_candidate(&candidate, Some(target.as_str()))? {
            return Ok(Err(refused));
        }
        Ok(Ok(RemovePlan {
            candidate,
            host,
            alias,
            instance_id,
            registry,
        }))
    }

    /// Whether `instance_id` (`alias`) is quiet for its removal (module documentation), read under
    /// its admission guard, which the caller holds.
    fn removed_instance_quiet(
        &self,
        alias: &str,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<bool> {
        let at = HostLocation::ApplyInstanceChange;
        {
            let pauses = lock(&self.scheduling_pause, at)?;
            let released = pauses
                .instance_state(alias)
                .is_some_and(|pause| pause.stage == InstancePauseStage::Released);
            if !released || pauses.awaits_client_reset(alias) {
                return Ok(false);
            }
        }
        let session = self
            .execution()?
            .has_owned_resources(instance_id)
            .map_err(|error| {
                RuntimeHostError::execution(HostLocation::InspectRetainedSession, &error)
            })?;
        let now_monotonic_ms = self.monotonic_ms()?;
        {
            let scheduler = lock(&self.scheduler, at)?;
            if scheduler.active_lease(instance_id).is_some()
                || scheduler.queued_count(instance_id) > 0
                || scheduler.ladder_active(instance_id)
                || (session && scheduler.cooldown_active(instance_id, now_monotonic_ms))
            {
                return Ok(false);
            }
        }
        if lock(&self.contained_runs, at)?
            .values()
            .any(|control| control.instance_id == instance_id)
        {
            return Ok(false);
        }
        Ok(!self.policy_run_registered(instance_id)?)
    }

    /// The instance's session closed through the fenced close a dedicated close lease takes,
    /// under its admission guard (`admission`); nothing when it has none. A close that failed is
    /// recorded as the close path records it (an unconfirmed one fences the instance, which its
    /// removal then forgets); the removal goes on. A close lease refused is the Runtime's own
    /// failure: the instance was found quiet.
    fn close_removed_session(
        &self,
        instance_id: InstanceId,
        links: EventLinksDraft,
        admission: &MutexGuard<'_, ()>,
    ) -> RuntimeHostResult<()> {
        match self.close_retained_instance_with(
            instance_id,
            links,
            false,
            LeaseReleaseReason::InstancePaused,
            false,
            admission,
        )? {
            RetainedClose::Ran(Ok(())) => Ok(()),
            RetainedClose::Ran(Err(close_error)) => self
                .settle_retained_close_failure(
                    HostLocation::ApplyInstanceChange,
                    instance_id,
                    &close_error,
                )
                .map(|_| ()),
            RetainedClose::LeaseRefused(error) => Err(error),
        }
    }

    /// The records of a removal (module documentation); every failure is the Runtime's own.
    fn record_removed_instance(
        &self,
        plan: &RemovePlan,
        facts: AppliedConfigFacts,
        notes: &[RestoreNote],
    ) -> RuntimeHostResult<()> {
        {
            let _persist = lock(
                &self.scheduling_pause_persist_gate,
                HostLocation::ApplyInstanceChange,
            )?;
            let mut prospective =
                lock(&self.scheduling_pause, HostLocation::ApplyInstanceChange)?.clone();
            prospective.forget_instance(&plan.alias);
            self.record_scheduling_pauses(&prospective)?;
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Paused)?;
        self.record_applied_config(facts, notes)?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Configured)?;
        Ok(())
    }

    /// The memory of a removal (module documentation); every failure is the Runtime's own.
    fn retire_removed_instance(
        &self,
        plan: RemovePlan,
        checked: CheckedCandidate,
    ) -> RuntimeHostResult<()> {
        let RemovePlan {
            host,
            alias,
            instance_id,
            registry,
            ..
        } = plan;
        lock(self.monitor_registry()?, HostLocation::ApplyInstanceChange)?.retire_alias(&alias);
        {
            // The coordinator's ruling: an evaluation sees all of the instance or none of it.
            let mut policy = lock(self.policy()?, HostLocation::ApplyInstanceChange)?;
            self.take_applied_config(checked.over, &alias)?;
            self.retire_instance_live(
                &mut policy,
                instance_id,
                registry.as_ref(),
                (
                    host.instance_order.as_slice(),
                    host.emulator_autostart.as_slice(),
                ),
                host.policy_inputs.clone(),
            )?;
        }
        self.forget_removed_instance(instance_id, &alias)?;
        self.hand_over_owned_images_of_registered()?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Retired)?;
        Ok(())
    }

    /// Every other memory of `instance_id` (`alias`) once it left the registered set (module
    /// documentation), each by its own lock (the pause table under its persist gate, the idle
    /// planner while its record is written).
    fn forget_removed_instance(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        {
            let _persist = lock(&self.scheduling_pause_persist_gate, at)?;
            lock(&self.scheduling_pause, at)?.forget_instance(alias);
        }
        lock(&self.start_pause_unapplied, at)?.remove(&instance_id);
        {
            let mut planner = lock(&self.idle, at)?;
            if planner.forget(alias) {
                self.keep_idle_state(&mut planner)?;
            }
        }
        self.remove_fact_refresh_binding(alias)?;
        super::host_claims::retire_instance_worker(self, instance_id, alias)?;
        lock(&self.scheduler, at)?.forget_idle_device(instance_id);
        lock(&self.person_waits, at)?.remove(&instance_id);
        lock(&self.resource_fences, at)?.remove(&instance_id);
        lock(&self.unavailable_instances, at)?.remove(&instance_id);
        lock(&self.entry_blocks, at)?.forget_instance(instance_id);
        lock(&self.failure_pairs, at)?.forget_instance(instance_id);
        lock(&self.recovery_ladders, at)?.remove(&instance_id);
        lock(&self.ladder_busy_holds, at)?.remove(&instance_id);
        lock(&self.stability_counter, at)?.forget_instance(instance_id);
        lock(&self.session_deaths, at)?.remove(&instance_id);
        lock(&self.switch_cooldowns, at)?.remove(&instance_id);
        lock(&self.device_fronts, at)?.remove(&instance_id);
        lock(&self.start_preparations_held, at)?.remove(&instance_id);
        lock(&self.expired_lease_closes, at)?.retain(|_, owed| {
            owed.remove(&instance_id);
            !owed.is_empty()
        });
        lock(&self.emulator_watch, at)?.forget_instance(instance_id);
        lock(&self.observe_marks, at)?.forget_instance(instance_id);
        lock(&self.touch_history, at)?.forget_instance(alias);
        self.stopped_runs.forget_instance(instance_id)?;
        self.routine_summary.forget_instance(alias)?;
        lock(&self.fact_refresh_recorder, at)?.forget_instance(alias);
        lock(&self.performance, at)?.forget_instance(alias);
        self.execution()?
            .forget_unconfirmed_instance_close(instance_id)
            .map_err(|error| RuntimeHostError::execution(at, &error))?;
        lock(&self.admission_guards, at)?.remove(&instance_id);
        lock(&self.queue_order_locks, at)?.remove(&instance_id);
        Ok(())
    }
}

/// The refusal of a removal whose configuration facts the ledger would not take
/// (`candidate_invalid` naming `alias`, the record's refusal its cause); `None` when it takes
/// every one. The pause rows the removal records are those recorded before less the instance's.
fn refused_removal_record(
    alias: &str,
    facts: &AppliedConfigFacts,
) -> Option<InstanceChangeRefusal> {
    facts.records().find_map(|record| {
        record.validate().err().map(|error| {
            InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid)
                .with_alias(alias)
                .caused_by(Outcome::new(error.code()))
        })
    })
}

/// Workflow #513 B1-3a, tests only.
#[cfg(test)]
impl RuntimeHost {
    /// What of the instance `instance_id` (`alias`) the host's stores keep, by store name: its
    /// pause, its monitor alias, its recognition binding, its worker, a person's wait, a fence, an
    /// unavailability, a ladder window or busy hold, a session death, the first-start rule's
    /// memory, its admission guard and queue-order lock. Empty once a removal forgot it.
    pub(crate) fn instance_leftovers_for_test(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<Vec<&'static str>> {
        let at = HostLocation::ApplyInstanceChange;
        let shared = self.shared_ref(at)?;
        let mut kept = Vec::new();
        let mut note = |held: bool, store: &'static str| {
            if held {
                kept.push(store);
            }
        };
        note(
            lock(&shared.scheduling_pause, at)?.holds_instance(alias),
            "scheduling_pause",
        );
        note(
            lock(shared.monitor_registry()?, at)?.allows(alias),
            "monitor_registry",
        );
        note(
            shared.fact_refresh_bindings(at)?.contains_key(alias),
            "fact_refresh_bindings",
        );
        note(
            lock(&shared.instance_workers, at)?.has_sender_for_test(instance_id),
            "instance_workers",
        );
        note(
            lock(&shared.person_waits, at)?.contains_key(&instance_id),
            "person_waits",
        );
        note(
            lock(&shared.resource_fences, at)?.contains_key(&instance_id),
            "resource_fences",
        );
        note(
            lock(&shared.unavailable_instances, at)?.contains_key(&instance_id),
            "unavailable_instances",
        );
        note(
            lock(&shared.recovery_ladders, at)?.contains_key(&instance_id),
            "recovery_ladders",
        );
        note(
            lock(&shared.ladder_busy_holds, at)?.contains_key(&instance_id),
            "ladder_busy_holds",
        );
        note(
            lock(&shared.session_deaths, at)?.contains(&instance_id),
            "session_deaths",
        );
        note(
            lock(&shared.start_pause_unapplied, at)?.contains(&instance_id),
            "start_pause_unapplied",
        );
        note(
            lock(&shared.admission_guards, at)?.contains_key(&instance_id),
            "admission_guards",
        );
        note(
            lock(&shared.queue_order_locks, at)?.contains_key(&instance_id),
            "queue_order_locks",
        );
        Ok(kept)
    }
}
