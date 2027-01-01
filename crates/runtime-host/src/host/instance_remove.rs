// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-3a (the coordinator's rulings of 12-05 on removing an instance while the
//! Runtime runs): the apply of an `ApplyInstanceChange` (`dry_run` false) whose file removes one
//! emulator or fixture instance that is in no device group, or (since 0.12.197) one bound handset. The
//! instance leaves the running
//! Runtime without a restart, without a global pause and without touching another instance; the
//! standard is a start of the applied file: what the Runtime holds of the instance afterwards is
//! what such a start would hold of it, nothing.
//!
//! - **The command** is the add's (`instance_add.rs`): the client's command record and
//!   `command.received` first, a refusal `command.rejected` alone, a completed apply ended by
//!   `command.validated`. The file is read by the add's own read; a removal goes on here.
//! - **Everything that may refuse, before anything is written or closed.** An emulator that names a
//!   device group, a handset bound to no device, a handset whose id is the device key of others and an
//!   instance the Runtime does not hold are `unsupported_change` naming it
//!   (`HostShared::removal_refusal`, a dry run's check too), so they take the restart path; a
//!   removal names no added registration. The dry run's checks (`check_over_candidate`, the
//!   removed instance the target, so its instruction values are dropped as a start drops them and
//!   another's dropped or superseded refuses). Then the instance's admission guard, taken without
//!   waiting (`instance_not_quiet` when it is held: something works on the instance). Under the
//!   configuration's gate, held to the end, the dry run's checks once more, and every
//!   configuration fact the apply records built and checked as the ledger takes it
//!   (`candidate_invalid`, the record's refusal its cause); the pause rows it records are those
//!   recorded before less the instance's.
//! - **The door, the last refusal** (the coordinator's ruling 77). The instance's quiet is judged
//!   and its door closed in one step (`close_removal_door`), under the queue-order lock of its
//!   device, which every request takes as it queues or is granted there: paused at stage
//!   `released`, no client's reset owed, no contained run, no policy run registered (held by its
//!   worker or left for the reconciliation), and then, under the scheduler's lock, its device
//!   retired when it holds no lease, no queued entry but the Runtime's own routine ones its pause
//!   holds back (a ladder, a startup package: the coordinator's ruling 83; a person's or a client's
//!   request waiting there, or any other entry, keeps it not quiet) and, when a session is open, is
//!   out of the takeover cool-down (the removal's close lease waits that out). A device that is
//!   not quiet is `instance_not_quiet`, nothing waited for and nothing changed. The routine entries
//!   go with the removal: each is ended as a request the scheduler refuses `instance_unknown`
//!   ends (`scheduler.denied`, its work forgotten; no thread waits on one). From the door on the
//!   scheduler refuses every request of the device `instance_unknown`, as it refuses one naming an
//!   instance the Runtime does not hold, a request that resolved the alias before the removal and
//!   reaches the scheduler after it among them: nothing is queued, prepared or granted there and no
//!   state of it is built again (`DeviceRetired`), the removal's own close lease aside. An instance
//!   of the id added again later opens its device again.
//! - **A handset** (since 0.12.197; `device_membership.rs`). Its admission guard and its queue-order lock
//!   are its device's, which other applications of the phone may share, so its removal is judged for the
//!   device as well as for itself: nobody has the device (`HostShared::device_in_use`: no lease, no run
//!   of any member, no realtime takeover and no battle that runs out after one, the handset's own
//!   included), else `instance_not_quiet` with the member that has it (`aliases`) and, for a takeover,
//!   its hold (`hold_reason`); and, while others are on the device, no fence of its own holds the device
//!   for a close not confirmed yet (`instance_resources_fenced` the cause), since the others would get
//!   the device with that session perhaps still open. No other application is paused, stopped or waited
//!   for. As soon as the door closed it leaves the device-link watch's machine and the device-state
//!   machine, before its session is closed and its registration goes, so neither the watch nor the
//!   sampler has it in hand any more; the watch goes on for the other handsets, and after the last one,
//!   with every gate let go, it is ended (`device_link.rs`). The others keep the device's worker, its
//!   guard, its queue with their entries in place, and its scheduler state; one left alone keeps its
//!   sessions past its leases again, from its next one on.
//! - **Then nothing turns back** (the coordinator's ruling 80): every failure from the door on is
//!   the Runtime's own and stops it, whatever instance it names (`into_global_fatal`: no boundary
//!   fences the removed instance instead), and the next start of the file reaches the state the
//!   apply would have left. The instance's session is closed, under its admission guard, through
//!   the fenced close every dedicated close takes, on the one lease its retired device is granted.
//!   A close that fails with its resources confirmed released is recorded so and the instance goes
//!   on out, its lease released. One that leaves them unconfirmed (ruling 81) is recorded as the
//!   current rules record it (the close's failure, and the fence its boundary enters when the
//!   close did not), and then the Runtime stops, the lease, the fence and the kernel's record kept:
//!   a restart clears what the process left, a removal cannot. Then the records:
//!   `host.scheduling_pause` without the instance's pause (a restart drops it too); an applied
//!   clear of its monitor when it has one (ruling 84, the record `monitor clear` writes), after
//!   which the registry no longer admits the alias; then the configuration facts of the file
//!   (`config.subsystems`, `config.selection`, a `config_override_dropped` note of each of its
//!   instruction values, `host.config_overrides` when its rows changed, each
//!   `config.parameters.<fact section>` that changed, the removed instance's own empty).
//!   `host.start_pause_applied` is not recorded again
//!   (the coordinator's ruling 76): a start of the file keeps the row of an id it does not
//!   configure until the fact's next record, which drops it (`start_pause.rs`), so the apply leaves
//!   it as such a start does; recording it again would make a start after a removal stopped halfway
//!   differ from a start after the completed one. Only the first-start rule's memory of the id is
//!   forgotten. No record kind is new.
//! - **Memory.** Under the policy's lock, which every evaluation reads its inputs
//!   under, so an evaluation sees all of the instance or none of it: the configuration over the
//!   file in effect; the start's preparation it owes and the scheduler's state of its device, or, of a
//!   handset others stay beside, its key there; then the backend table's entry, the registration, the
//!   instance table's record (the places of the others numbered again by the file's order) and the
//!   policy inputs replaced, the remedy table and its variable table marked to be built again. The
//!   scheduler comes before the table (since 0.12.197), the reverse of an add: once the table holds the
//!   instance no more, the host reads it as alone on its device, under a guard and a gate of its own,
//!   and a scheduler that still led it to the others' queue would have the sweep's pump of it grant an
//!   entry of theirs that their own pause holds. The door, the session's close and its lease's end came
//!   before, and the scheduler refuses every request of a retired instance whether it keys it or not.
//!   Then, each by its own lock: the pause table's and the first-start rule's memory of it, the idle
//!   planner's (`host.idle_state` recorded when what it keeps changed), the recognition binding, the
//!   worker (its sender dropped, its thread joined at the shutdown), and every map of the host that
//!   holds it by id or alias (a person's wait, a fence, an unavailability, an entry block,
//!   the failure pairs, the ladder windows and their counter, the emulator watch's counts, the
//!   observe marks, the touch history, a stopped run, the routine summary, the fact refresh
//!   recorder, the performance measurement and the performance control's level and rank of it
//!   (ruling 87: a level raised above the global one stays there without a workload), its
//!   admission guard and queue-order lock), and the process images handed over again; what the last
//!   stream for its live views left is tried once more on a thread of its own (`display_stream.rs`,
//!   never waited for). The task
//!   packages (the coordinator's ruling 78): in
//!   composer mode, when no instance of the file plays the instance's game any more, the packages
//!   the workbench's composition binds for that game are forgotten with their suspensions, as a
//!   start of the file composes without the game and never admits them; in configured mode the
//!   bindings are the configuration's, which a start admits again, so their suspensions stay. The
//!   instance is taken out of what every suspension was copied for. What a restart does not touch
//!   is not touched: the fact store, the ledger's history, the decision memory and the goal pages.
//!   The emulator is not stopped.
//! - **Lock order**: `instance_change_gate` -> (the workbench's state, alone, at the plan) -> the
//!   instance's admission guard -> the configuration's gate -> the device's queue-order lock ->
//!   (the pause table, the contained runs, the policy runs, each alone; the scheduler; the queued
//!   contexts and the ledger of the routine entries it ends) -> (the close's own locks; the pause
//!   persist gate -> the pause table; the monitor registry and the ledger; `policy`
//!   -> (the start's preparations owed, the scheduler, each alone; `policy_inputs` ->
//!   `registered_instances` -> the instance table and the backend table's
//!   map); then each leaf alone). No path takes the instance's guard under the policy's lock
//!   blocking: an evaluation dispatches only an instance that is not paused and asks a guard
//!   without waiting.

use super::failure_scope::Contained;
use super::instance_change::{CheckedCandidate, instance_change};
use super::runtime_config::AppliedConfigFacts;
use super::*;
use crate::codes::InstanceChangeProblem;
use actingcommand_contract::{DeviceSystem, InstancePauseStage};
use actingcommand_runtime_config::RestoreNote;

/// What a removal took before it closed anything (module documentation).
struct RemovePlan {
    candidate: ReassembledCandidate,
    host: RuntimeHostConfig,
    alias: String,
    instance_id: InstanceId,
    /// Its device key, and the members it leaves on that device; its own id and none for an instance
    /// alone on its device.
    device: InstanceId,
    others: Vec<(InstanceId, String)>,
    /// The device system of a handset.
    handset: Option<DeviceSystem>,
    registry: Arc<dyn crate::InstanceRegistry>,
    /// The coordinator's ruling 78: the package locations of the instance's game the composition
    /// binds, when no instance of the file plays that game any more (composer mode); else none.
    left_packages: BTreeSet<String>,
}

/// The refusal or the plan of a removal; the outer error is the Runtime's own failure.
type RemovePlanned = Result<Result<RemovePlan, InstanceChangeRefusal>, RequestFailure>;

/// The refusal at a removal's door, or, the door closed, whether the instance's session is to be
/// closed; the outer error is the Runtime's own failure.
type RemovalDoor = Result<Result<bool, InstanceChangeRefusal>, RequestFailure>;

/// `instance_not_quiet` naming `alias`.
pub(super) fn not_quiet(alias: &str) -> InstanceChangeRefusal {
    InstanceChangeRefusal::new(InstanceChangeProblem::InstanceNotQuiet).with_alias(alias)
}

/// The coordinator's ruling 80: `failure`, met after a removal's door, as the failure that stops
/// the Runtime (`RuntimeHostError::into_global_fatal`).
fn stopping(failure: RequestFailure) -> RequestFailure {
    RequestFailure::poison_without_terminal((*failure.error).into_global_fatal())
}

impl HostShared {
    /// Workflow #513 B1-3a (module documentation): the removal a dry run answers and an apply
    /// makes only of an emulator or fixture instance the Runtime holds, in no device group, or
    /// (since 0.12.197) of a bound handset:
    /// `unsupported_change` naming `alias` for an instance the Runtime does not hold as `alias`,
    /// a handset of either system the private binding file binds to no device, an emulator or fixture
    /// that is a member of a device group (with its entry's `device_group` as the key), or a handset
    /// whose id is the device key of others (that key, and the others: their key would move); `None`
    /// for a removal it makes.
    pub(super) fn removal_refusal(
        &self,
        alias: &str,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<InstanceChangeRefusal>> {
        let unsupported = || {
            InstanceChangeRefusal::new(InstanceChangeProblem::UnsupportedChange).with_alias(alias)
        };
        let bound_handset = {
            let registered = lock(
                &self.registered_instances,
                HostLocation::ApplyInstanceChange,
            )?;
            match registered.get(&instance_id) {
                Some(instance) if instance.instance_alias == alias => instance
                    .bound_adb_endpoint()
                    .and_then(ResolvedAdbEndpoint::handset)
                    .map(actingcommand_execution_kernel::HandsetEndpoint::is_bound),
                _ => return Ok(Some(unsupported())),
            }
        };
        let group = || unsupported().with_keys([format!("instances[{alias}].device_group")]);
        match bound_handset {
            Some(false) => Ok(Some(unsupported())),
            Some(true) if self.device_key(instance_id) == instance_id => {
                let others = self.others_on_device(instance_id)?;
                Ok((!others.is_empty())
                    .then(|| group().with_aliases(others.into_iter().map(|(_, other)| other))))
            }
            Some(true) => Ok(None),
            None => Ok(self.in_device_group(instance_id)?.then(group)),
        }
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
        // The coordinator's ruling: the instance's admission guard, never waited for. Let go, it pumps
        // the device's queue: what another application of the phone asked meanwhile waits no tick.
        let instance_guard = self.instance_guard(plan.instance_id)?;
        let Some(admission) = self.try_lock_admission(&instance_guard, plan.device)? else {
            // Of a handset others share the device with, whichever of them it is held for.
            let refused = not_quiet(&plan.alias)
                .with_aliases(plan.others.iter().map(|(_, other)| other.clone()));
            return Err(self.refuse_instance_change(links, refused));
        };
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
        // The coordinator's ruling 77: the quiet and the door in one step, the last refusal.
        let needs_close = match self.close_removal_door(&plan, &admission)? {
            Ok(needs_close) => needs_close,
            Err(refused) => {
                drop(config_gate);
                drop(admission);
                return Err(self.refuse_instance_change(links, refused));
            }
        };
        // The coordinator's ruling 80: from the door on nothing turns back; every failure is the
        // Runtime's own and stops it, whatever instance it names.
        let fatal = RuntimeHostError::into_global_fatal;
        #[cfg(test)]
        self.run_removal_door_hook_for_test().map_err(fatal)?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::DoorClosed)
            .map_err(fatal)?;
        // Module documentation ("A handset"): nothing for any other instance.
        super::device_link::forget_handset(self, plan.instance_id).map_err(fatal)?;
        super::device_state::forget_handset(self, plan.instance_id).map_err(fatal)?;
        let handset = plan.handset;
        self.close_removed_session(plan.instance_id, needs_close, links.clone(), &admission)
            .map_err(fatal)?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Closed)
            .map_err(fatal)?;
        self.record_removed_instance(&plan, facts, &checked.notes)
            .map_err(fatal)?;
        let change = instance_change(plan.candidate.clone(), false);
        self.retire_removed_instance(plan, checked).map_err(fatal)?;
        let adopted = self
            .instance_reassembler
            .as_ref()
            .is_some_and(|reassembler| reassembler.adopt(config_sha256));
        if !adopted {
            return Err(RequestFailure::poison_without_terminal(fatal(
                RuntimeHostError::fatal(
                    HostCode::RuntimeComponentNotPrepared,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            )));
        }
        drop(config_gate);
        drop(admission);
        // The watch's reader may have waited for either gate.
        if handset == Some(DeviceSystem::Android) {
            super::device_link::end_watch_without_handsets(self).map_err(fatal)?;
        }
        let event = self
            .append_event(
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
            )
            .map_err(stopping)?;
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
            ..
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
        let left_packages = self.left_game_packages(&alias, &host)?;
        let handset = lock(
            &self.registered_instances,
            HostLocation::ApplyInstanceChange,
        )?
        .get(&instance_id)
        .and_then(RegisteredInstance::handset_system);
        Ok(Ok(RemovePlan {
            device: self.device_key(instance_id),
            others: self.others_on_device(instance_id)?,
            handset,
            candidate,
            host,
            alias,
            instance_id,
            registry,
            left_packages,
        }))
    }

    /// The coordinator's ruling 78 (module documentation): the package locations the workbench's
    /// composition binds for the game of `alias` when no instance of the applied file (`host`)
    /// plays it; none when one does, when `alias` names no policy instance, and in configured mode.
    fn left_game_packages(
        &self,
        alias: &str,
        host: &RuntimeHostConfig,
    ) -> RuntimeHostResult<BTreeSet<String>> {
        let game = lock(&self.policy_inputs, HostLocation::ApplyInstanceChange)?
            .as_ref()
            .and_then(|inputs| {
                inputs
                    .instance_identities()
                    .find(|identity| identity.instance_id == alias)
                    .map(|identity| identity.game_id.to_owned())
            });
        let Some(game) = game else {
            return Ok(BTreeSet::new());
        };
        let played = host.policy_inputs.as_ref().is_some_and(|inputs| {
            inputs
                .instance_identities()
                .any(|identity| identity.game_id == game.as_str())
        });
        if played {
            return Ok(BTreeSet::new());
        }
        self.composed_game_packages(&game)
    }

    /// The coordinator's ruling 77 (module documentation): the removal's last refusal, its quiet
    /// and its door in one step, under the queue-order lock of the device of `plan`'s instance,
    /// which every request takes as it queues or is granted there,
    /// the caller holding its admission guard (`admission`): of a handset, first, what of its device
    /// stands in the way (module documentation, "A handset"); then paused at stage `released`, no
    /// client's reset owed,
    /// no contained run, no policy run registered, and then, under the scheduler's lock, its device
    /// retired when it holds no lease, no queued entry but routine ones its pause holds back
    /// (ruling 83) and, when a session is open, is out of its takeover cool-down. The routine
    /// entries the door took out are then ended, still under the lock (`end_retired_entries`;
    /// a failure there is past the door and stops the Runtime, ruling 80). Answers whether the
    /// session is to be closed once the door closed, or `instance_not_quiet` (nothing changed).
    fn close_removal_door(&self, plan: &RemovePlan, admission: &MutexGuard<'_, ()>) -> RemovalDoor {
        let at = HostLocation::ApplyInstanceChange;
        let (alias, instance_id) = (plan.alias.as_str(), plan.instance_id);
        if plan.handset.is_some()
            && let Some(refused) = self.handset_held(plan, admission)?
        {
            return Ok(Err(refused));
        }
        let order_lock = self.queue_order_lock(instance_id)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        if !self.released_with_no_run(alias, instance_id)? {
            return Ok(Err(not_quiet(alias)));
        }
        // Nothing opens a session without a lease of the device, and none is granted from here on.
        let needs_close = self
            .execution()?
            .has_owned_resources(instance_id)
            .map_err(|error| {
                RuntimeHostError::execution(HostLocation::InspectRetainedSession, &error)
            })?;
        let now_monotonic_ms = self.monotonic_ms()?;
        let retired = lock(&self.scheduler, at)?
            .retire_quiet_device(instance_id, needs_close, now_monotonic_ms)
            .map_err(|error| RuntimeHostError::scheduler(at, &error).into_global_fatal())?;
        let Some(dropped) = retired else {
            return Ok(Err(not_quiet(alias)));
        };
        self.end_retired_entries(dropped).map_err(stopping)?;
        Ok(Ok(needs_close))
    }

    /// Module documentation ("A handset"): what of the device of `plan`'s handset stands in the way of
    /// its removal, whose device's admission guard the caller holds (`admission`); `None` when nothing
    /// does.
    fn handset_held(
        &self,
        plan: &RemovePlan,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let mut members = self.members_on_device(plan.instance_id)?;
        if let Some(refused) = self.device_in_use(&plan.alias, &members, admission)? {
            return Ok(Some(refused));
        }
        if plan.others.is_empty() {
            return Ok(None);
        }
        members.retain(|(member, _)| *member == plan.instance_id);
        Ok(self.unconfirmed_close_on_device(&plan.alias, &members)?)
    }

    /// Whether `instance_id` (`alias`) is paused at stage `released` with no client's reset owed, no
    /// contained run and no policy run registered (held by its worker or left for the
    /// reconciliation): the host's half of an instance's quiet, a removal's and (Workflow #513 B1-4)
    /// a change's. The caller holds the queue-order lock of its device; each lock here is taken alone.
    pub(super) fn released_with_no_run(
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
        let contained = lock(&self.contained_runs, at)?
            .values()
            .any(|control| control.instance_id == instance_id);
        Ok(!contained && !self.policy_run_registered(instance_id)?)
    }

    /// The coordinator's ruling 83: each routine entry a removal's door took out of its device's
    /// queue (its pause held it back) ended as a request the scheduler refuses `instance_unknown`
    /// ends: its context taken, its `scheduler.denied` recorded under its own links with the
    /// diagnostic such a refusal records, and its work forgotten. No thread waits on one: the
    /// Runtime's routine claims are granted to their work, which goes with them. The caller holds
    /// the device's queue-order lock.
    fn end_retired_entries(
        &self,
        dropped: Vec<CancelledQueuedLease>,
    ) -> Result<(), RequestFailure> {
        let diagnostic =
            super::requests::diagnostic_for_projection(&SchedulerError::DeviceRetired.projection());
        for cancelled in dropped {
            let context = self.take_queued_context(&cancelled)?;
            self.append_queue_terminal(&context, diagnostic)?;
            lock(&self.host_claim_work, HostLocation::ForgetHostClaimWork)?
                .remove(&cancelled.queued().request_id());
        }
        Ok(())
    }

    /// The instance's session closed under its admission guard (`admission`) through the fenced
    /// close a dedicated close takes, on the one lease its retired device is granted
    /// (`prepare_retiring_close`); nothing when the door found none open (`needs_close`). A close
    /// that failed with its resources confirmed released is recorded as the close path records it
    /// and the removal goes on; the lease is then released before the instance leaves the
    /// registered set (a lease of an instance the Runtime does not hold is the Runtime's own
    /// failure). The coordinator's ruling 81: a close that leaves them unconfirmed is recorded as
    /// the current rules record it (the close's own failure record, and the fence its boundary
    /// enters, `contain_failure`, when the close did not fence the instance) and then answers the
    /// failure that stops the Runtime: the lease, the fence and the kernel's record of the close
    /// stay as they are. Every failure is the Runtime's own: the device was retired quiet and
    /// nothing else can hold it.
    fn close_removed_session(
        &self,
        instance_id: InstanceId,
        needs_close: bool,
        links: EventLinksDraft,
        admission: &MutexGuard<'_, ()>,
    ) -> RuntimeHostResult<()> {
        // The coordinator's ruling 82, tests: a failure naming the instance met past the door.
        #[cfg(test)]
        if self
            .removal_instance_fault_for_test
            .swap(false, Ordering::AcqRel)
        {
            return Err(RuntimeHostError::instance_fault(
                crate::codes::test_spellings::TestCode::InstanceChangeStoppedForTest,
                HostLocation::ApplyInstanceChange,
                RuntimeErrorCode::RuntimeHalted,
                instance_id,
            ));
        }
        if !needs_close {
            return Ok(());
        }
        let (token, connection_id, _) = self.grant_runtime_lease(
            instance_id,
            RESOURCE_CLOSE_CONNECTION_VALUE,
            |request_id, holder_id, connection_id| {
                let now_monotonic_ms = self.monotonic_ms()?;
                lock(&self.scheduler, HostLocation::PrepareResourceCloseLease)?
                    .prepare_retiring_close(
                        request_id,
                        instance_id,
                        holder_id,
                        connection_id,
                        now_monotonic_ms,
                    )
                    .map_err(|error| {
                        RuntimeHostError::scheduler(HostLocation::PrepareResourceCloseLease, &error)
                    })
            },
        )?;
        let closed = self
            .close_instance_resources_result(&token, connection_id, links.clone())
            .map_err(|failure| *failure.error)?;
        if let Err(close_error) = closed
            && let Some(unconfirmed) = self.settle_retained_close_failure(
                HostLocation::ApplyInstanceChange,
                instance_id,
                &close_error,
            )?
        {
            let recorded = match self.contain_failure(unconfirmed, Some(instance_id), links)? {
                Contained::Latched(error) | Contained::Fenced(error) | Contained::Failed(error) => {
                    error
                }
            };
            return Err(recorded.into_global_fatal());
        }
        self.cleanup_token_inner(
            &token,
            connection_id,
            LeaseReleaseReason::InstancePaused,
            None,
            Some(admission),
        )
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
        {
            // The coordinator's ruling 84: an applied clear of the alias's monitor, the record
            // `monitor clear` writes, so neither a restart nor the alias added again brings its
            // monitor back; and, under the same lock, the registry no longer admits the alias, so
            // no change of its monitor (a person's, a probe's) is recorded after the clear.
            let mut registry = lock(self.monitor_registry()?, HostLocation::ApplyInstanceChange)?;
            registry.clear_removed(&plan.alias, &self.ledger, &self.events)?;
            registry.retire_alias(&plan.alias);
        }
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
            device,
            others,
            registry,
            left_packages,
            ..
        } = plan;
        {
            let at = HostLocation::ApplyInstanceChange;
            // The coordinator's ruling: an evaluation sees all of the instance or none of it.
            let mut policy = lock(self.policy()?, at)?;
            self.take_applied_config(checked.over, &alias)?;
            // Module documentation ("Memory"): before the instance leaves the registered set and the
            // table, the reverse of an add.
            lock(&self.start_preparations_held, at)?.remove(&instance_id);
            lock(&self.scheduler, at)?.forget_idle_device(instance_id);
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
            self.forget_order_of_member(&mut policy, device, (instance_id, &alias), &others)?;
        }
        #[cfg(test)]
        self.run_membership_hook_for_test(super::device_membership::MembershipPoint::LeftTheTable)?;
        self.forget_removed_instance(instance_id, &alias, device == instance_id)?;
        // The coordinator's ruling 78: the packages of a game no instance plays any more.
        self.pack_admission.forget_removed(&left_packages, &alias)?;
        self.hand_over_owned_images_of_registered()?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Retired)?;
        Ok(())
    }

    /// Every other memory of `instance_id` (`alias`) once it left the registered set (module
    /// documentation), each by its own lock (the pause table under its persist gate, the idle
    /// planner while its record is written). `keyed_device`: its id was its device's key, under which
    /// nobody else is (`HostShared::removal_refusal`), so what is kept by that key goes with it; of a
    /// handset that leaves others on their device nothing is kept by its own id there, and theirs stays.
    fn forget_removed_instance(
        &self,
        instance_id: InstanceId,
        alias: &str,
        keyed_device: bool,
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
        if keyed_device {
            self.invalidate_display_binding(instance_id);
            super::host_claims::retire_instance_worker(self, instance_id)?;
        }
        lock(&self.person_waits, at)?.remove(&instance_id);
        self.forget_device_of_instance(instance_id, alias)?;
        self.stopped_runs.forget_instance(instance_id)?;
        self.routine_summary.forget_instance(alias)?;
        lock(&self.fact_refresh_recorder, at)?.forget_instance(alias);
        lock(&self.performance_control, at)?.forget_instance(alias);
        self.execution()?
            .forget_unconfirmed_instance_close(instance_id)
            .map_err(|error| RuntimeHostError::execution(at, &error))?;
        lock(&self.admission_guards, at)?.remove(&instance_id);
        lock(&self.queue_order_locks, at)?.remove(&instance_id);
        // The console's live view, S6: what its last stream for the views left, never waited for.
        self.retire_display(alias);
        Ok(())
    }

    /// What the Runtime keeps in memory alone of the device `instance_id` (`alias`) is on and of the
    /// troubles it had there, each by its own lock: a fence, an unavailability, an entry block, the
    /// failures counted, every recovery and the cooldowns, what is in front, a close still owed, the
    /// emulator watch's counts, the observe marks, the touch history and the performance measurement. A
    /// start holds none of it. A removal forgets it with the rest of the instance; since 0.12.201 an
    /// instance moved between an emulator and a phone (`instance_swap.rs`) forgets it and nothing else.
    /// Its session is closed and nothing of it runs.
    pub(super) fn forget_device_of_instance(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        lock(&self.resource_fences, at)?.remove(&instance_id);
        lock(&self.unavailable_instances, at)?.remove(&instance_id);
        lock(&self.entry_blocks, at)?.forget_instance(instance_id);
        lock(&self.failure_pairs, at)?.forget_instance(instance_id);
        lock(&self.recovery_ladders, at)?.remove(&instance_id);
        lock(&self.ladder_busy_holds, at)?.remove(&instance_id);
        lock(&self.stability_counter, at)?.forget_instance(instance_id);
        lock(&self.session_deaths, at)?.remove(&instance_id);
        lock(&self.switch_cooldowns, at)?.remove(&instance_id);
        lock(&self.switch_failing, at)?.remove(&instance_id);
        lock(&self.device_fronts, at)?.remove(&instance_id);
        lock(&self.expired_lease_closes, at)?.retain(|_, owed| {
            owed.remove(&instance_id);
            !owed.is_empty()
        });
        lock(&self.emulator_watch, at)?.forget_instance(instance_id);
        lock(&self.observe_marks, at)?.forget_instance(instance_id);
        lock(&self.touch_history, at)?.forget_instance(alias);
        lock(&self.performance, at)?.forget_instance(alias);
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
    facts.refusal().map(|cause| {
        InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid)
            .with_alias(alias)
            .caused_by(cause)
    })
}

/// Workflow #513 B1-3a, tests only.
#[cfg(test)]
impl HostShared {
    /// The coordinator's ruling 77, tests: runs the hook armed for the next removal, once, right
    /// after its door closed (`RuntimeHost::run_after_removal_door_for_test`).
    fn run_removal_door_hook_for_test(&self) -> RuntimeHostResult<()> {
        run_hook_for_test(&self.removal_door_hook_for_test)
    }

    /// The coordinator's ruling 86, tests: runs the hook armed for the next keyless observation,
    /// once, right before it waits for its instance's admission guard.
    pub(super) fn run_observation_guard_hook_for_test(&self) -> RuntimeHostResult<()> {
        run_hook_for_test(&self.observation_guard_hook_for_test)
    }

    /// The coordinator's ruling 86, tests: runs the hook armed for the next instance pause, once,
    /// right before it waits for the pause persist gate.
    pub(super) fn run_pause_persist_hook_for_test(&self) -> RuntimeHostResult<()> {
        run_hook_for_test(&self.pause_persist_hook_for_test)
    }
}

/// Workflow #513 B1-3a, tests only: takes the hook `slot` holds and runs it, once.
#[cfg(test)]
fn run_hook_for_test(slot: &Mutex<Option<Box<dyn FnOnce() + Send>>>) -> RuntimeHostResult<()> {
    let hook = lock(slot, HostLocation::ApplyInstanceChange)?.take();
    if let Some(hook) = hook {
        hook();
    }
    Ok(())
}

/// Workflow #513 B1-3a, tests only.
#[cfg(test)]
impl RuntimeHost {
    /// The coordinator's ruling 77: `hook` runs once in the next removal right after its door
    /// closed, before its session's close, the removal holding the instance's admission guard and
    /// the configuration's gate (no queue-order lock and no scheduler lock).
    pub(crate) fn run_after_removal_door_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        *lock(&self.shared_ref(at)?.removal_door_hook_for_test, at)? = Some(hook);
        Ok(())
    }

    /// The coordinator's ruling 86: a policy run of `instance_id` registered while `held` (nothing
    /// of it runs), and forgotten again.
    pub(crate) fn hold_policy_run_for_test(
        &self,
        instance_id: InstanceId,
        held: bool,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::ApplyInstanceChange)?
            .hold_policy_run_for_test(instance_id, held)
    }

    /// The coordinator's ruling 86: the client on `connection_id` owes `alias` a reset while
    /// `owed` (as after its cancelled contained run), and settled it again.
    pub(crate) fn owe_client_reset_for_test(
        &self,
        alias: &str,
        connection_id: ConnectionId,
        owed: bool,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ApplyInstanceChange)?;
        if owed {
            shared.await_client_reset(alias, connection_id)
        } else {
            shared.settle_client_reset(alias, connection_id)
        }
    }

    /// The coordinator's ruling 86: a claim of `kind` waiting in the queue of `instance_id`'s
    /// device, queued straight in the scheduler under the device's queue-order lock as a request
    /// that waits there is (no context, no work, nothing granted), or (`kind` `None`) every entry
    /// of the device taken out again.
    pub(crate) fn queue_bare_claim_for_test(
        &self,
        instance_id: InstanceId,
        kind: Option<ClaimKind>,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        let shared = self.shared_ref(at)?;
        let order_lock = shared
            .queue_order_lock(instance_id)
            .map_err(|failure| *failure.error)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let now_monotonic_ms = shared.monotonic_ms()?;
        let mut scheduler = lock(&shared.scheduler, at)?;
        let Some(kind) = kind else {
            scheduler
                .remove_queued_for_instance(instance_id)
                .map_err(|error| RuntimeHostError::scheduler(at, &error))?;
            shared
                .queue_grant_hold_for_test
                .store(false, Ordering::Release);
            return Ok(());
        };
        // The entry has no context, which the queue's grant reads: no pump may choose it. Set
        // under the queue-order lock, which a pump holds while it chooses and grants.
        shared
            .queue_grant_hold_for_test
            .store(true, Ordering::Release);
        let issuer = shared.events.issuer();
        let claim = ClaimRequest {
            request_id: *issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?
                .transport(),
            instance_id,
            holder_id: *issuer
                .mint_holder_id()
                .map_err(|_| runtime_identifier_error())?
                .transport(),
            connection_id: ConnectionId::new(u64::MAX - 66)
                .map_err(|error| RuntimeHostError::scheduler(at, &error))?,
            kind,
            priority: actingcommand_contract::LeasePriority::Normal,
            lease_ttl_ms: 60_000,
        };
        scheduler
            .enqueue_claim(claim, now_monotonic_ms)
            .map_err(|error| RuntimeHostError::scheduler(at, &error))?;
        Ok(())
    }

    /// The coordinator's ruling 82: the next removal meets, right after its door, a failure that
    /// names its instance (an instance-scoped failure, as an execution failure of its session is).
    pub(crate) fn fail_removal_after_door_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::ApplyInstanceChange)?
            .removal_instance_fault_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// The coordinator's ruling 86: `hook` runs once in the next keyless observation, right before
    /// it waits for its instance's admission guard (its alias resolved, its instance checked).
    pub(crate) fn run_before_observation_guard_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        *lock(&self.shared_ref(at)?.observation_guard_hook_for_test, at)? = Some(hook);
        Ok(())
    }

    /// The coordinator's ruling 86: `hook` runs once in the next instance pause, right before it
    /// waits for the pause persist gate (its alias resolved).
    pub(crate) fn run_before_pause_persist_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        *lock(&self.shared_ref(at)?.pause_persist_hook_for_test, at)? = Some(hook);
        Ok(())
    }

    /// The coordinator's ruling 77: whether the scheduler holds any state of the device
    /// `device_key` (a lease, a queued entry, a last release or a cool-down).
    pub(crate) fn scheduler_holds_device_for_test(
        &self,
        device_key: InstanceId,
    ) -> RuntimeHostResult<bool> {
        let at = HostLocation::ApplyInstanceChange;
        Ok(lock(&self.shared_ref(at)?.scheduler, at)?.holds_device(device_key))
    }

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
