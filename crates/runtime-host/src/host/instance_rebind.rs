// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 hot slice 6 (since 0.12.200; `contracts/runtime-interface.md`, "A handset bound anew"):
//! the apply of an `ApplyInstanceChange` (`dry_run` false) whose configuration file is the one in use
//! and beside which one handset's row of the private binding file alone differs: bound to another phone,
//! bound where it was to none, or to none any more. The handset stays registered, under its id, in its
//! group and with its pause; no other instance is paused, stopped or touched. The standard is a start of
//! the two files: what the Runtime holds of the handset afterwards is what such a start would hold.
//!
//! - **The command** is the add's (`instance_add.rs`): the client's command record and
//!   `command.received` first, a refusal `command.rejected` alone, a completed apply ended by
//!   `command.validated`. The daemon's reader names the change [`DEVICE_BINDING_MEMBER`] and hands over
//!   the handset's registration as a start of the two files registers it.
//! - **What only a restart takes** (`HostShared::rebind_refusal`, a dry run's check too), each
//!   `unsupported_change` naming the instance: one the Runtime does not hold as a handset under that
//!   alias, and a binding of the other device system.
//! - **Nobody has the phone** (`HostShared::phone_in_the_way`), the last refusals, judged under the
//!   phone's admission guard, waited for [`EDIT_ADMISSION_WAIT`] at most and kept to the end:
//!   `instance_not_quiet` while an application of the phone is held until a deadline (a takeover of
//!   either mode, a battle that runs out after one; its `hold_reason` and `due_at_unix_ms`), has a run or
//!   a lease, or waits for its close to be confirmed (`instance_resources_fenced` the cause); and while a
//!   person's or a client's request waits for the handset, or a client owes it a reset. Any other fence of
//!   the handset refuses too, but one whose cause is that its own backends did not open, which another
//!   phone may mend as other backends may (`HostShared::fence_kept_from_other_backends`); a handset bound
//!   to no phone had nothing open that could be left. Nothing is waited for and nothing changed. The
//!   handset need not be paused, and a pause it is under without a deadline stays as it is.
//! - **A window's separate Android stream** must be closed before the binding can change. Keep
//!   the display hold across replacement so neither an opening nor a retry can switch phones.
//! - **The session** it keeps is closed under the guard, on a dedicated lease, as a changed application's
//!   is (`HostShared::close_before_application`). A close lease refused, and a close that leaves its
//!   resources unconfirmed, which fences the handset as the current rules say, refuse the change. Since
//!   0.12.205 what waits for the phone is looked at once more after the close, and the registration of the
//!   phone before sealed with that look (`HostShared::seal_registrations`): a request that joined the queue
//!   meanwhile refuses the change and is served on the phone before, its session opened again; one that
//!   comes later on the word of the registration before is denied and never reaches the phone it has now.
//! - **The records**: its `runtime.instance_bound`, then the configuration facts, as a start of the files
//!   writes them. No record kind is new. From the first record on a failure is the Runtime's own (fatal):
//!   it stops, and its next start reads the same two files, which were in place before the apply was
//!   asked.
//! - **Memory.** The handset leaves the device-link watch's machine and the device-state machine, so
//!   nothing the phone before still says is read for it. What the Runtime keeps in memory alone of that
//!   phone's troubles goes, as a restart keeps none: a fence, an entry block, every recovery still to
//!   come, the waits of its tasks whose runs kept failing and their being set aside, an unavailability,
//!   the failures counted in a window, a switch's cooldown. A startup package
//!   that waits stays, as a start queues it again. Then, under the policy's lock, so that no evaluation
//!   sees one half: the backend table's entry replaced whole, its registration, and its availability
//!   withheld (`device_link:unbound` for one bound to no phone). Its self-check's facts and the phone's
//!   (its link, its screen, its battery, what was in front) are dropped.
//! - **Then the phone it has now**, with every gate let go but for the device-state machine: an Android
//!   handset bound to one joins the two machines as one added does (`device_state::add_handset`,
//!   `device_link::add_handset`: a watch that lists it is started and the one that ran stopped), and its
//!   link's restore prepares it once its first list has it at `device`; an iOS one, which no watch sees,
//!   is owed the start's preparation (`HostShared::owe_start_preparation`) and has its two facts recorded
//!   again. So it is available once its self-check passes on the phone it has now, with no resume to be
//!   asked for; under a pause, once that pause ends. The last Android handset bound to none ends the watch.
//! - **Lock order**: the edit's (`instance_edit.rs`), with the policy's lock after the configuration's
//!   gate, as an add takes it (`instance_add.rs`).

mod group;
mod guarded;

use super::device_membership::LastLook;
use super::display_stream::DisplayHold;
use super::instance_change::{CheckedCandidate, instance_change};
use super::instance_edit::EDIT_ADMISSION_WAIT;
use super::instance_remove::not_quiet;
use super::runtime_config::AppliedConfigFacts;
use super::*;
use crate::codes::InstanceChangeProblem;
use actingcommand_contract::{
    APPLICATION_FOREGROUND_FACT_KEY, DEVICE_BINDING_MEMBER, DEVICE_LINK_FACT_KEY, DeviceSystem,
    EmulatorInstanceAction, HandsetBindingExpectation, InstanceChangeKind,
};
use actingcommand_execution_kernel::ExecutionKernelCode;

/// Module documentation ("Memory"): the facts of a handset that say what its phone was like.
const PHONE_FACTS: [&str; 9] = [
    DEVICE_LINK_FACT_KEY,
    super::emulator_instance::DEVICE_CONNECTED_FACT_KEY,
    super::device_state::DEVICE_SCREEN_FACT_KEY,
    super::device_state::DEVICE_KEYGUARD_FACT_KEY,
    super::device_state::DEVICE_BATTERY_FACT_KEY,
    super::device_state::DEVICE_THERMAL_FACT_KEY,
    super::device_state::DEVICE_SCREEN_OFF_TIMEOUT_FACT_KEY,
    APPLICATION_FOREGROUND_FACT_KEY,
    super::runtime_facts::TASK_PAGE_FACT_KEY,
];

/// What an apply took before it closed or recorded anything (module documentation).
struct RebindPlan {
    candidate: ReassembledCandidate,
    host: RuntimeHostConfig,
    alias: String,
    instance_id: InstanceId,
    system: DeviceSystem,
    /// Whether it is bound to a phone now, and whether it is once the change is made.
    was_bound: bool,
    is_bound: bool,
    registry: Arc<dyn crate::InstanceRegistry>,
    staged: crate::StagedInstance,
    registered: RegisteredInstance,
}

/// The refusal or the plan of a change; the outer error is the Runtime's own failure.
type RebindPlanned = Result<Result<RebindPlan, InstanceChangeRefusal>, RequestFailure>;

/// What the checks under the configuration's gate found, or the refusal; the outer error is the
/// Runtime's own failure.
type RebindChecked = Result<
    Result<(CheckedCandidate, AppliedConfigFacts, Option<DisplayHold>), InstanceChangeRefusal>,
    RequestFailure,
>;

/// The handset behind the registration of `instance`: its device system and whether it is bound to a
/// phone; `None` for an emulator and a fixture.
pub(super) fn handset_of(instance: &RegisteredInstance) -> Option<(DeviceSystem, bool)> {
    instance
        .bound_adb_endpoint()
        .and_then(ResolvedAdbEndpoint::handset)
        .map(|handset| (handset.system(), handset.is_bound()))
}

fn unsupported(alias: &str) -> InstanceChangeRefusal {
    InstanceChangeRefusal::new(InstanceChangeProblem::UnsupportedChange).with_alias(alias)
}

impl HostShared {
    /// Module documentation ("What only a restart takes"): the refusal of a handset bound anew that is not
    /// one the Runtime holds as `alias`; `None` when it is.
    pub(super) fn rebind_refusal(
        &self,
        alias: &str,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<InstanceChangeRefusal>> {
        Ok(self
            .bound_now(alias, instance_id)?
            .is_none()
            .then(|| unsupported(alias)))
    }

    /// The device system of the handset the Runtime holds as `alias` under `instance_id`, and whether it
    /// is bound to a phone; `None` when it holds no such handset.
    fn bound_now(
        &self,
        alias: &str,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<(DeviceSystem, bool)>> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ApplyInstanceChange,
        )?
        .get(&instance_id)
        .filter(|instance| instance.instance_alias == alias)
        .and_then(handset_of))
    }

    /// The apply of a handset bound anew (module documentation), on the files the apply read (`applied`)
    /// and the backend table that takes the change (`registry`), under the command's `links` and the
    /// instance change gate the caller holds. A refusal is Denied `instance_change_refused` with its
    /// `command.rejected`; a completed apply answers the change (`dry_run` false) with
    /// `command.validated` as its terminal.
    pub(super) fn apply_rebound_handset(
        &self,
        links: EventLinksDraft,
        applied: AppliedConfiguration,
        registry: Arc<dyn crate::InstanceRegistry>,
        config_sha256: &str,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.rebind_handset(Some(links), applied, registry, config_sha256, None)
    }

    /// The old apply and the guarded preview/apply share registration, admission, close and
    /// publication. Only the guarded preview has no command links and stops before the close.
    fn rebind_handset(
        &self,
        links: Option<EventLinksDraft>,
        applied: AppliedConfiguration,
        registry: Arc<dyn crate::InstanceRegistry>,
        config_sha256: &str,
        expected: Option<&HandsetBindingExpectation>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let refuse = |refused: InstanceChangeRefusal| match &links {
            Some(links) => self.refuse_instance_change(links.clone(), refused),
            None => refused.denied(),
        };
        let plan = match self.plan_rebound_handset(applied, registry)? {
            Ok(plan) => plan,
            Err(refused) => return Err(refuse(refused)),
        };
        let instance_guard = self.instance_guard(plan.instance_id)?;
        let until = if expected.is_some() {
            Instant::now()
        } else {
            Instant::now() + EDIT_ADMISSION_WAIT
        };
        let Some(admission) = self.admission_within(&instance_guard, until, None)? else {
            let others = self.others_on_device(plan.instance_id)?;
            let refused =
                not_quiet(&plan.alias).with_aliases(others.into_iter().map(|(_, other)| other));
            return Err(refuse(refused));
        };
        // Held to the end: no instruction commits between the checks and the configuration in
        // effect over the file.
        let config_gate = lock(
            &self.config_override_gate,
            HostLocation::ApplyInstanceChange,
        )?;
        let (checked, facts, display) =
            match self.check_rebound_handset(&plan, &admission, links.as_ref(), expected)? {
                Ok(passed) => passed,
                Err(refused) => {
                    drop(config_gate);
                    drop(admission);
                    return Err(refuse(refused));
                }
            };
        // The last look: what does not refuse here has the registration of the phone before sealed.
        let waiting = match expected {
            Some(expected) => {
                self.finish_binding_checks(&plan, expected, links.is_none(), &admission)?
            }
            None => self.seal_registrations(
                self.device_key(plan.instance_id),
                &plan.alias,
                &[plan.instance_id],
                LastLook::Registration,
                false,
            )?,
        };
        if let Some(refused) = waiting {
            drop(config_gate);
            drop(admission);
            return Err(refuse(refused));
        }
        let Some(links) = links else {
            return Ok(OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: None,
                result: RuntimeResult::InstanceChangeApplied {
                    change: instance_change(plan.candidate, true),
                },
                failure_outcome: None,
            });
        };
        // From here on every failure is the Runtime's own.
        super::lifecycle::append_instance_binding_event(
            &self.ledger,
            &self.events,
            &plan.registered,
        )?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Bound)?;
        self.record_applied_config(facts, &checked.notes)?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Configured)?;
        let change = instance_change(plan.candidate.clone(), false);
        let (alias, instance_id) = (plan.alias.clone(), plan.instance_id);
        let (system, is_bound) = (plan.system, plan.is_bound);
        let shared = self.own_host()?;
        self.rebind_memory(&shared, plan, checked, expected.is_some())?;
        if let Some(display) = display {
            display.registration_changed();
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::InEffect)?;
        let adopted =
            self.instance_reassembler
                .as_ref()
                .is_some_and(|reassembler| match expected {
                    Some(expected) => reassembler.adopt_binding(config_sha256, expected),
                    None => reassembler.adopt(config_sha256),
                });
        if !adopted {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::RuntimeComponentNotPrepared,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Adopted)?;
        drop(config_gate);
        drop(admission);
        // The watch's reader may have waited for either gate.
        match (system, is_bound) {
            (DeviceSystem::Android, true) => {
                super::device_link::add_handset(&shared, instance_id, &alias)?;
            }
            (DeviceSystem::Android, false) => super::device_link::end_watch_without_handsets(self)?,
            (DeviceSystem::Ios, _) => super::device_link::record_ios_handsets(self)?,
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Joined)?;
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
        // The handset's availability changed with its phone: the policy driver evaluates again.
        self.policy_wakes
            .raise_change(event.event_type(), PolicyTrigger::FactsChanged);
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: RuntimeResult::InstanceChangeApplied { change },
            failure_outcome: None,
        })
    }

    /// The refusals that need no guard, and what the records and memory take: the handset the Runtime
    /// holds, its registration built anew beside the one it has (a registration refused is
    /// `candidate_invalid`), of its own device system. Nothing is written.
    fn plan_rebound_handset(
        &self,
        applied: AppliedConfiguration,
        registry: Arc<dyn crate::InstanceRegistry>,
    ) -> RebindPlanned {
        let AppliedConfiguration {
            candidate,
            host,
            added,
            ..
        } = applied;
        let (InstanceChangeKind::Change, Some((alias, instance_id))) =
            (candidate.kind, candidate.instance.clone())
        else {
            return Ok(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::UnsupportedChange,
            )));
        };
        let Some((system, was_bound)) = self.bound_now(&alias, instance_id)? else {
            return Ok(Err(unsupported(&alias)));
        };
        // The one member, and the handset's registration beside it.
        let Some(AddedInstance::Registered(spec)) =
            added.filter(|_| candidate.changed_members == [DEVICE_BINDING_MEMBER])
        else {
            return Ok(Err(unsupported(&alias)));
        };
        let invalid = || {
            InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid).with_alias(&alias)
        };
        if spec.alias() != alias || spec.instance_id() != instance_id {
            return Ok(Err(invalid()));
        }
        let discovered_at_unix_ms = self.clock.sample()?.unix_ms;
        let staged = match registry.stage_replacement(spec) {
            Ok(staged) => staged,
            Err(error) => return Ok(Err(invalid().caused_by(error.outcome()))),
        };
        let registered =
            registered_instance_of(alias.clone(), staged.resolved(), discovered_at_unix_ms);
        let is_bound = match handset_of(&registered) {
            Some((bound_system, is_bound)) if bound_system == system => is_bound,
            _ => return Ok(Err(unsupported(&alias))),
        };
        Ok(Ok(RebindPlan {
            candidate,
            host,
            alias,
            instance_id,
            system,
            was_bound,
            is_bound,
            registry,
            staged,
            registered,
        }))
    }

    /// The refusals under the configuration's gate and the phone's admission guard (`admission`), which
    /// the caller holds: the dry run's checks, every record the apply writes as the ledger takes it
    /// (`candidate_invalid`, the record's refusal its cause), what is in the way on the phone, the
    /// handset's session closed, and last that none is open.
    fn check_rebound_handset(
        &self,
        plan: &RebindPlan,
        admission: &MutexGuard<'_, ()>,
        links: Option<&EventLinksDraft>,
        expected: Option<&HandsetBindingExpectation>,
    ) -> RebindChecked {
        let target = crate::failure_identity::identifier_text(&plan.instance_id);
        let checked = match self.check_over_candidate(&plan.candidate, Some(target.as_str()))? {
            Ok(checked) => checked,
            Err(refused) => return Ok(Err(refused)),
        };
        if let Some(expected) = expected
            && let Some(refused) = self.check_binding_snapshot(plan, expected, &checked)?
        {
            return Ok(Err(refused));
        }
        let invalid = |cause: Outcome| {
            Ok(Err(InstanceChangeRefusal::new(
                InstanceChangeProblem::CandidateInvalid,
            )
            .with_alias(&plan.alias)
            .caused_by(cause)))
        };
        let facts = Self::applied_config_facts(
            &plan.candidate.manifest,
            plan.host.config_selection.as_ref(),
            &checked.current,
            &checked.over,
        );
        if let Some(cause) = facts.refusal() {
            return invalid(cause);
        }
        if let Err(error) = super::lifecycle::instance_binding_draft(&self.events, &plan.registered)
        {
            if !crate::events::is_sanitization_failure(&error) {
                return Err(error.into());
            }
            return invalid(error.outcome());
        }
        if let Some(refused) = self.phone_in_the_way(plan, admission)? {
            return Ok(Err(refused));
        }
        if expected.is_some() && self.binding_busy(plan.instance_id, &plan.alias)? {
            return Ok(Err(not_quiet(&plan.alias)));
        }
        let Some(links) = links else {
            return Ok(Ok((checked, facts, None)));
        };
        let display = (plan.system == DeviceSystem::Android)
            .then(|| self.withhold_display(plan.instance_id, EmulatorInstanceAction::Stop));
        if let Some(held) = &display {
            let kernel = self.execution()?;
            if !held.closed()
                || self
                    .device_aliases(plan.instance_id)?
                    .iter()
                    .any(|alias| kernel.display_stream_left(alias) != 0)
            {
                return Ok(Err(not_quiet(&plan.alias)));
            }
        }
        if let Some(refused) = self.close_before_application(
            (plan.instance_id, &plan.alias),
            links.clone(),
            LeaseReleaseReason::SessionClosed,
            admission,
        )? {
            return Ok(Err(refused));
        }
        let open = self
            .execution()?
            .has_session(plan.instance_id)
            .map_err(|error| {
                RuntimeHostError::execution(HostLocation::ApplyInstanceChange, &error)
            })?;
        if open {
            return Ok(Err(not_quiet(&plan.alias).caused_by(Outcome::new(
                ExecutionKernelCode::ExecutionEndpointRebindSessionOpen,
            ))));
        }
        Ok(Ok((checked, facts, display)))
    }

    /// Module documentation ("Nobody has the phone"): what stands in the way of `plan`'s change, whose
    /// phone's admission guard the caller holds (`admission`); `None` when nothing does, and nothing comes
    /// while the guard is held.
    fn phone_in_the_way(
        &self,
        plan: &RebindPlan,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let at = HostLocation::ApplyInstanceChange;
        let (alias, instance_id) = (plan.alias.as_str(), plan.instance_id);
        let members = self.members_on_device(instance_id)?;
        let held = {
            let pauses = lock(&self.scheduling_pause, at)?;
            members.iter().find_map(|(_, member)| {
                let pause = pauses.instance_state(member)?;
                let due_unix_ms = pauses.expiry_of(member)?;
                Some((member.clone(), pause.pause_reason, due_unix_ms))
            })
        };
        if let Some((member, hold_reason, due_unix_ms)) = held {
            return Ok(Some(
                not_quiet(alias)
                    .with_aliases((member != alias).then_some(member))
                    .held_until(hold_reason, due_unix_ms),
            ));
        }
        if let Some(refused) = self.device_in_use(alias, &members, admission)? {
            return Ok(Some(refused));
        }
        if let Some(refused) = self.unconfirmed_close_on_device(alias, &members)? {
            return Ok(Some(refused));
        }
        if plan.was_bound
            && let Some(fence) = self.fence_kept_from_other_backends(instance_id)?
        {
            return Ok(Some(not_quiet(alias).caused_by(fence.outcome())));
        }
        let order_lock = self.queue_order_lock(instance_id)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let reset_owed = lock(&self.scheduling_pause, at)?.awaits_client_reset(alias);
        let quiet = !reset_owed && lock(&self.scheduler, at)?.instance_is_quiet(instance_id);
        Ok((!quiet).then(|| not_quiet(alias)))
    }

    /// The memory of the change (module documentation, "Memory"), up to the device-state machine; every
    /// failure is the Runtime's own.
    fn rebind_memory(
        &self,
        shared: &Arc<HostShared>,
        plan: RebindPlan,
        checked: CheckedCandidate,
        guarded: bool,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        let RebindPlan {
            alias,
            instance_id,
            system,
            is_bound,
            registry,
            staged,
            registered,
            ..
        } = plan;
        if guarded {
            // Already left both machines atomically at the last check. No input on the
            // previous phone may be a reference for a gesture on this one.
            lock(&self.touch_history, at)?.forget_instance(&alias);
        } else {
            super::device_link::forget_handset(self, instance_id)?;
            super::device_state::forget_handset(self, instance_id)?;
        }
        self.forget_troubles_of_phone(instance_id)?;
        self.take_applied_config_of_change(checked.over)?;
        {
            // An evaluation sees the handset with the phone before and what was known of it, or with the
            // one it has now and nothing known: it reads its facts and dispatches under this lock.
            let _policy = lock(self.policy()?, at)?;
            self.replace_instance_registration_live(registered, staged, registry.as_ref())?;
            self.withhold_policy_instance_availability(instance_id)?;
        }
        // The entry is the file's; an instruction on its backends stays in effect over it.
        self.take_backends_in_effect(&alias)?;
        self.invalidate_backend_selfcheck_facts(instance_id)?;
        for key in PHONE_FACTS {
            self.invalidate_present_fact(instance_id, key)?;
        }
        match (system, is_bound) {
            // As an added one (`admit_added_instance`): before anything can run on it, so that a run meets
            // the start gate from the first.
            (DeviceSystem::Android, true) => {
                super::device_state::add_handset(shared, instance_id, &alias)
            }
            (DeviceSystem::Ios, true) => self.owe_start_preparation(instance_id, &alias),
            (_, false) => Ok(()),
        }
    }

    /// Module documentation ("Memory"): what is kept in memory alone of the troubles `instance_id` had on
    /// the phone before, each by its own lock. The caller holds the phone's admission guard, so no claim
    /// of it is granted meanwhile, and closed its session.
    fn forget_troubles_of_phone(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        // Before its ladders, whose end would hand a fence to a person.
        lock(&self.resource_fences, at)?.remove(&instance_id);
        self.drop_ladders_of_changed_entry(instance_id)?;
        // After its block ended there with its records: what is left of its tasks whose runs failed on that
        // phone, their waits and their being set aside among it. No run of it is still to settle.
        lock(&self.entry_blocks, at)?.forget_instance(instance_id);
        lock(&self.failure_pairs, at)?.forget_instance(instance_id);
        lock(&self.start_preparations_held, at)?.remove(&instance_id);
        lock(&self.unavailable_instances, at)?.remove(&instance_id);
        lock(&self.recovery_ladders, at)?.remove(&instance_id);
        lock(&self.ladder_busy_holds, at)?.remove(&instance_id);
        lock(&self.stability_counter, at)?.forget_instance(instance_id);
        lock(&self.session_deaths, at)?.remove(&instance_id);
        lock(&self.switch_cooldowns, at)?.remove(&instance_id);
        lock(&self.switch_failing, at)?.remove(&instance_id);
        lock(&self.observe_marks, at)?.forget_instance(instance_id);
        // What is in front is kept by the key of a device several applications share, and those are bound
        // to one phone before and after (`device_mismatch` else).
        if !self.in_group_of_several(instance_id) {
            lock(&self.device_fronts, at)?.remove(&instance_id);
        }
        Ok(())
    }
}
