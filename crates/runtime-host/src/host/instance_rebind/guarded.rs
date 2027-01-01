// SPDX-License-Identifier: AGPL-3.0-only

//! A conditional change of one phone, without a change to the configuration file.
//! The preview checks the actual staged registration but closes and records nothing.
//! The apply rereads the files and all current identities, then closes the old registration
//! to new claims under the same short lock each claim takes to enter the device's queue.

use super::*;
use actingcommand_contract::{
    CONFIG_OVERRIDES_FACT_KEY, CONFIG_SELECTION_FACT_KEY, ChannelBinding, Initiator,
    InstancePauseStage, RuntimeChannel, handset_registry_sha256,
};

pub(super) fn changed() -> InstanceChangeRefusal {
    InstanceChangeRefusal::new(InstanceChangeProblem::ChecksDisagree)
}

/// A Lab command with a CLI envelope is recorded on the CLI or MCP channel. Only the
/// connection's own binding establishes that it came through the Lab.
pub(super) fn binding_caller(original: &RuntimeRequest, channel: Option<ChannelBinding>) -> bool {
    matches!(
        channel,
        Some(ChannelBinding {
            channel: RuntimeChannel::Lab,
            via: None,
            initiator: Some(
                Initiator::LabCli
                    | Initiator::LabMcp
                    | Initiator::LabAuthoring
                    | Initiator::LabRescue
            ),
        })
    ) && original.actor() == EventActor::Cli
        && original.source() == EventSource::Cli
}

impl HostShared {
    pub(in crate::host) fn guarded_binding(
        &self,
        original: &RuntimeRequest,
        validated: &ValidatedRuntimeRequest<'_>,
        channel: Option<ChannelBinding>,
        config_sha256: &str,
        expected: &HandsetBindingExpectation,
        dry_run: bool,
    ) -> Result<OperationSuccess, RequestFailure> {
        let source = &expected.source;
        if !binding_caller(original, channel) {
            return Err(unsupported(&source.instance_alias).denied());
        }
        let _gate = lock(
            &self.instance_change_gate,
            HostLocation::ApplyInstanceChange,
        )?;
        let id = source.instance_id;
        let same_instance = self.owner_epoch == expected.owner_epoch
            && self.bound_now(&source.instance_alias, id)?.is_some();
        let links = if dry_run {
            None
        } else {
            Some(self.append_scoped_client_command_intent(
                original,
                validated,
                same_instance.then_some(id),
                EventAction::RuntimeAction,
                None,
            )?)
        };
        let refuse = |refused: InstanceChangeRefusal| match &links {
            Some(links) => self.refuse_instance_change(links.clone(), refused),
            None => refused.denied(),
        };
        if !same_instance || !expected.is_well_formed(dry_run) {
            return Err(refuse(changed()));
        }
        if !self.has_installation_claim
            || source.device_group.is_some()
            || self.in_device_group(id)?
        {
            return Err(refuse(unsupported(&source.instance_alias)));
        }
        let (Some(reader), Some(registry)) = (
            self.instance_reassembler.as_ref(),
            self.instance_registry.get(),
        ) else {
            return Err(refuse(unsupported(&source.instance_alias)));
        };
        let applied = reader
            .reassemble_binding(config_sha256, expected, dry_run, &self.discovered_places()?)
            .map_err(refuse)?;
        let host = &applied.host;
        let root = host.state_root().canonicalize().map_err(|_| {
            refuse(InstanceChangeRefusal::new(
                InstanceChangeProblem::CandidateUnreadable,
            ))
        })?;
        if root != self.artifacts.root()
            || applied.candidate.config_sha256 != config_sha256
            || applied.candidate.kind != InstanceChangeKind::Change
            || !matches!(&applied.candidate.instance, Some((alias, target))
                if *target == id && alias == &source.instance_alias)
            || applied.candidate.changed_members != [DEVICE_BINDING_MEMBER]
            || applied.application_id.is_some()
            || host.device_group_names.contains_key(&source.instance_alias)
            || host
                .device_keys
                .iter()
                .any(|(member, key)| (*member == id) != (*key == id))
        {
            return Err(refuse(changed()));
        }
        self.rebind_handset(
            links,
            applied,
            Arc::clone(registry),
            config_sha256,
            Some(expected),
        )
    }

    /// Both gates are held: no other change can replace a registration or change a setting.
    /// Compare the observed stamps as well as the values: a change back is a new observation.
    pub(super) fn binding_settings_match(
        &self,
        host: &RuntimeHostConfig,
        config_sha256: &str,
        checked: &CheckedCandidate,
        selection_observed: u64,
        config_version: u64,
        overrides_observed: Option<u64>,
    ) -> RuntimeHostResult<bool> {
        let Some(selection) = &host.config_selection else {
            return Ok(false);
        };
        if selection.config_sha256 != config_sha256
            || checked.current.version() != config_version
            || checked.over.version() != config_version
            || !checked.notes.is_empty()
        {
            return Ok(false);
        }
        let facts = lock(&self.runtime_facts, HostLocation::ApplyInstanceChange)?;
        let installed = selection.to_fact_record(selection_observed, OriginModule::Runtime);
        Ok(
            facts.get(&RuntimeFactScope::Runtime, CONFIG_SELECTION_FACT_KEY) == Some(&installed)
                && facts
                    .get(&RuntimeFactScope::Runtime, CONFIG_OVERRIDES_FACT_KEY)
                    .map(|record| record.observed_at_unix_ms)
                    == overrides_observed,
        )
    }

    pub(super) fn check_binding_snapshot(
        &self,
        plan: &RebindPlan,
        expected: &HandsetBindingExpectation,
        checked: &CheckedCandidate,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        if plan.system != expected.source.system
            || !self.binding_settings_match(
                &plan.host,
                &plan.candidate.config_sha256,
                checked,
                expected.selection_observed_at_unix_ms,
                expected.config_version,
                expected.overrides_observed_at_unix_ms,
            )?
        {
            return Ok(Some(changed()));
        }
        // The normal Status projection takes the registry and backend identities together.
        // Use its exact key derivation also for the prospective replacement, never an alias,
        // a serial from the request, or the file reader's opinion about which key was chosen.
        let status = match self.control_plane_status_projection(false, true) {
            Ok(status) => status,
            Err(failure) if failure.poison_runtime => return Err(failure),
            Err(failure) => return Ok(Some(changed().caused_by(failure.error.outcome()))),
        };
        let Some(rows) = status.handset_bindings() else {
            return Ok(Some(changed()));
        };
        if handset_registry_sha256(rows) != expected.registry_sha256
            || !rows.contains(&expected.source)
        {
            return Ok(Some(changed()));
        }
        let target = expected.target.device_key();
        if target == expected.source.device_key.as_deref()
            || (target.is_some() && rows.iter().any(|row| row.device_key.as_deref() == target))
        {
            return Ok(Some(unsupported(&plan.alias)));
        }
        let staged = self.status_handset_bindings(
            &[(plan.registered.clone(), plan.staged.resolved().clone())],
            BTreeMap::new(),
        );
        let staged = match staged {
            Ok(staged) => staged,
            Err(failure) if failure.poison_runtime => return Err(failure),
            Err(failure) => return Ok(Some(changed().caused_by(failure.error.outcome()))),
        };
        if !matches!(staged.as_slice(), [row] if row.instance_id == plan.instance_id
            && row.instance_alias == plan.alias && row.system == plan.system
            && row.device_key.as_deref() == target)
        {
            return Ok(Some(changed()));
        }
        Ok(None)
    }

    /// In addition to the ordinary rebind's checks, even an open-failure fence, an unfinished
    /// hand-back and a paused routine claim keep this change out. No pause is lifted or taken.
    pub(super) fn binding_busy(&self, id: InstanceId, alias: &str) -> Result<bool, RequestFailure> {
        let at = HostLocation::ApplyInstanceChange;
        let held = {
            let pauses = lock(&self.scheduling_pause, at)?;
            pauses.player_holds(alias)
                || pauses
                    .instance_state(alias)
                    .is_some_and(|pause| pause.stage != InstancePauseStage::Released)
        };
        let close_owed = lock(&self.expired_lease_closes, at)?
            .values()
            .any(|owed| owed.contains(&id));
        let kernel = self.execution()?;
        if held
            || close_owed
            || self.fatal.is_shutdown_requested()
            || self.pending_phone_control(self.device_key(id))?
            || self.instance_lent(id)?
            || self.resource_fenced(id)?
            || self.resume_reconnect_deferred(id)?
            || !self.phone_free_to_leave(id, false)?
            || kernel.display_stream_left(alias) != 0
            || kernel
                .unconfirmed_instance_close_error(id)
                .map_err(|error| RuntimeHostError::execution(at, &error))?
                .is_some()
        {
            return Ok(true);
        }
        let scheduler = lock(&self.scheduler, at)?;
        Ok(scheduler.queued_count(id) != 0 || scheduler.cooldown_active(id, self.monotonic_ms()?))
    }

    /// The close uses a dedicated lease and its release takes queue order itself. Check again
    /// *after* that close. While we have admission another claim can still enter the queue;
    /// under queue order it either already won, or will find its original registration sealed.
    pub(super) fn finish_binding_checks(
        &self,
        plan: &RebindPlan,
        expected: &HandsetBindingExpectation,
        dry_run: bool,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let id = plan.instance_id;
        let at = HostLocation::ApplyInstanceChange;
        let busy = || Some(not_quiet(&plan.alias));
        let Some(reader) = &self.instance_reassembler else {
            return Ok(Some(unsupported(&plan.alias)));
        };
        if let Err(refused) =
            reader.verify_binding(&plan.candidate.config_sha256, expected, dry_run)
        {
            return Ok(Some(refused));
        }
        if let Some(refused) = self.phone_in_the_way(plan, admission)? {
            return Ok(Some(refused));
        }
        if self.binding_busy(id, &plan.alias)?
            || (!dry_run
                && self
                    .execution()?
                    .has_owned_resources(id)
                    .map_err(|error| RuntimeHostError::execution(at, &error))?)
        {
            return Ok(busy());
        }
        self.seal_phone_bindings(id, &plan.alias, &[id], dry_run)
    }

    /// All the applications share this one queue. Leave both machines and seal the old pins
    /// together only after every refusal, never while waiting for a close.
    pub(super) fn seal_phone_bindings(
        &self,
        device: InstanceId,
        alias: &str,
        members: &[InstanceId],
        dry_run: bool,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let at = HostLocation::ApplyInstanceChange;
        let pins = {
            let registered = lock(&self.registered_instances, at)?;
            members
                .iter()
                .map(|id| {
                    registered
                        .get(id)
                        .map(|entry| Arc::clone(&entry.window_registration))
                })
                .collect::<Option<Vec<_>>>()
        };
        let Some(pins) = pins else {
            return Ok(Some(changed()));
        };
        let order_lock = self.queue_order_lock(device)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        {
            let scheduler = lock(&self.scheduler, at)?;
            if scheduler.active_lease(device).is_some() || scheduler.queued_count(device) != 0 {
                return Ok(Some(not_quiet(alias)));
            }
        }
        if pins.iter().any(|pin| pin.get().is_some())
            || self.pending_phone_control(device)?
            || !self.phone_members_free_to_leave(members, !dry_run)?
        {
            return Ok(Some(not_quiet(alias)));
        }
        if !dry_run {
            // Window checks take the registry lock; requests take admission or queue order.
            // Membership cannot change while this request holds the instance change gate.
            let _registered = lock(&self.registered_instances, at)?;
            for pin in pins {
                pin.set(()).map_err(|_| {
                    RuntimeHostError::fatal(
                        HostCode::RuntimeInstanceIdentityMismatch,
                        at,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                })?;
            }
        }
        Ok(None)
    }
}
