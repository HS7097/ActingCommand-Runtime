// SPDX-License-Identifier: AGPL-3.0-only

//! Move an entire named group to another phone without changing its device key, members
//! or queue. One admission, display hold and command cover the group, even a group of one.
//! The reader stages all registrations before any close. The first binding record starts
//! the same fatal-on-failure part of the change as a single handset's.

use super::guarded::{binding_caller, changed};
use super::*;
use actingcommand_contract::{ChannelBinding, HandsetGroupBindingExpectation};

const AT: HostLocation = HostLocation::ApplyInstanceChange;

impl HostShared {
    pub(in crate::host) fn guarded_group_binding(
        &self,
        original: &RuntimeRequest,
        validated: &ValidatedRuntimeRequest<'_>,
        channel: Option<ChannelBinding>,
        config_sha256: &str,
        expected: &HandsetGroupBindingExpectation,
        dry_run: bool,
    ) -> Result<OperationSuccess, RequestFailure> {
        let unsupported = || InstanceChangeRefusal::new(InstanceChangeProblem::UnsupportedChange);
        if !binding_caller(original, channel) || !expected.is_well_formed(dry_run) {
            return Err(unsupported().denied());
        }
        let source = &expected.source;
        let Some(device) = source.anchor() else {
            return Err(unsupported().denied());
        };
        let _gate = lock(&self.instance_change_gate, AT)?;
        // The command anchor is the scheduler key, not the first alias. Do not attach it
        // until the complete set of identities matches both the group and the device.
        let members = self.members_on_device(device)?;
        let groups = self.device_group_names()?;
        let identified = self.owner_epoch == expected.owner_epoch
            && self.device_key(device) == device
            && self.device_members(device).len() == members.len()
            && members.len() == source.members.len()
            && groups
                .values()
                .filter(|group| **group == source.device_group)
                .count()
                == members.len()
            && source.members.iter().all(|row| {
                groups.get(&row.instance_alias) == Some(&source.device_group)
                    && members
                        .binary_search_by_key(&row.instance_id, |(id, _)| *id)
                        .is_ok_and(|at| members[at].1 == row.instance_alias)
            });
        let links = if dry_run {
            None
        } else {
            Some(self.append_scoped_client_command_intent(
                original,
                validated,
                identified.then_some(device),
                EventAction::RuntimeAction,
                None,
            )?)
        };
        let refuse = |refused: InstanceChangeRefusal| match &links {
            Some(links) => self.refuse_instance_change(links.clone(), refused),
            None => refused.denied(),
        };
        if !identified || !self.has_installation_claim {
            return Err(refuse(changed()));
        }
        let (Some(reader), Some(registry)) = (
            self.instance_reassembler.as_ref(),
            self.instance_registry.get(),
        ) else {
            return Err(refuse(unsupported()));
        };
        let AppliedGroupBinding {
            candidate,
            host,
            members: specs,
        } = reader
            .reassemble_group_binding(config_sha256, expected, dry_run, &self.discovered_places()?)
            .map_err(refuse)?;
        let root = host.state_root().canonicalize().map_err(|_| {
            refuse(InstanceChangeRefusal::new(
                InstanceChangeProblem::CandidateUnreadable,
            ))
        })?;
        let Some((_, alias)) = members.first() else {
            return Err(refuse(changed()));
        };
        if root != self.artifacts.root()
            || candidate.config_sha256 != config_sha256
            || candidate.kind != InstanceChangeKind::Change
            || !matches!(&candidate.instance, Some((name, id)) if name == alias && *id == device)
            || candidate.changed_members != [DEVICE_BINDING_MEMBER]
            || !self.binding_layout_matches(&host)?
            || specs.len() != source.members.len()
        {
            return Err(refuse(changed()));
        }
        let invalid = |cause: Outcome| {
            refuse(
                InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid)
                    .caused_by(cause),
            )
        };
        let mut staged = Vec::with_capacity(specs.len());
        let mut replacements = Vec::with_capacity(specs.len());
        let now = self.clock.sample()?.unix_ms;
        for (spec, row) in specs.into_iter().zip(&source.members) {
            if spec.alias() != row.instance_alias || spec.instance_id() != row.instance_id {
                return Err(refuse(changed()));
            }
            let entry = registry
                .stage_replacement(spec)
                .map_err(|error| invalid(error.outcome()))?;
            if entry.alias() != row.instance_alias
                || entry.instance_id() != row.instance_id
                || entry.resolved().instance_id() != row.instance_id
            {
                return Err(refuse(changed()));
            }
            let replacement =
                registered_instance_of(row.instance_alias.clone(), entry.resolved(), now);
            if let Some(refused) = self.refused_binding_record(&replacement)? {
                return Err(refuse(refused));
            }
            replacements.push(replacement);
            staged.push(entry);
        }
        registry
            .replace_registered_group(&staged, true)
            .map_err(|error| invalid(error.outcome()))?;

        let guard = self.instance_guard(device)?;
        let Some(admission) = self.admission_within(&guard, Instant::now(), None)? else {
            return Err(refuse(not_quiet(alias)));
        };
        let settings = lock(&self.config_override_gate, AT)?;
        let checked = self
            .check_over_candidate(&candidate, None)?
            .map_err(refuse)?;
        if !self.binding_settings_match(
            &host,
            config_sha256,
            &checked,
            expected.selection_observed_at_unix_ms,
            expected.config_version,
            expected.overrides_observed_at_unix_ms,
        )? {
            return Err(refuse(changed()));
        }
        let facts = Self::applied_config_facts(
            &candidate.manifest,
            host.config_selection.as_ref(),
            &checked.current,
            &checked.over,
        );
        if let Some(cause) = facts.refusal() {
            return Err(invalid(cause));
        }
        let proposed = replacements
            .iter()
            .zip(&staged)
            .map(|(next, entry)| (next.clone(), entry.resolved().clone()))
            .collect::<Vec<_>>();
        let rows = match self.status_handset_bindings(&proposed, host.device_group_names) {
            Ok(rows) => rows,
            Err(failure) if failure.poison_runtime => return Err(failure),
            Err(failure) => return Err(invalid(failure.error.outcome())),
        };
        if rows.len() != source.members.len()
            || !rows.iter().zip(&source.members).all(|(new, old)| {
                new.instance_alias == old.instance_alias
                    && new.instance_id == old.instance_id
                    && new.device_group == old.device_group
                    && new.system == old.system
                    && new.device_key.as_deref() == expected.target.device_key()
            })
        {
            return Err(refuse(changed()));
        }
        let system = rows[0].system;
        if let Some(refused) = self.group_in_the_way(expected, &members, &admission, false)? {
            return Err(refuse(refused));
        }
        let mut display = None;
        if let Some(links) = &links {
            if system == DeviceSystem::Android {
                let hold = self.withhold_display(device, EmulatorInstanceAction::Stop);
                let kernel = self.execution()?;
                if !hold.closed()
                    || members
                        .iter()
                        .any(|(_, name)| kernel.display_stream_left(name) != 0)
                {
                    return Err(refuse(not_quiet(alias)));
                }
                display = Some(hold);
            }
            if let Some(refused) = self.close_kept_sessions(alias, &members, links, &admission)? {
                return Err(refuse(refused));
            }
        }
        // A close releases its own lease under queue order. Recheck the files, the full
        // registry, all pending work and every old resource before locking that queue.
        reader
            .verify_group_binding(config_sha256, expected, dry_run)
            .map_err(refuse)?;
        if let Some(refused) = self.group_in_the_way(expected, &members, &admission, !dry_run)? {
            return Err(refuse(refused));
        }
        let ids = members.iter().map(|(id, _)| *id).collect::<Vec<_>>();
        if let Some(refused) =
            self.seal_registrations(device, alias, &ids, LastLook::Confirmed, dry_run)?
        {
            return Err(refuse(refused));
        }
        let Some(links) = links else {
            return Ok(OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: None,
                result: expected.applied(config_sha256),
                failure_outcome: None,
            });
        };

        // One record per member, not one command per member. No refusal past this boundary.
        for next in &replacements {
            lifecycle::append_instance_binding_event(&self.ledger, &self.events, next)?;
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Bound)?;
        self.record_applied_config(facts, &checked.notes)?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Configured)?;
        let shared = self.own_host()?;
        lock(&self.device_fronts, AT)?.remove(&device);
        for (id, name) in &members {
            lock(&self.touch_history, AT)?.forget_instance(name);
            self.forget_troubles_of_phone(*id)?;
            self.invalidate_backend_selfcheck_facts(*id)?;
            for key in PHONE_FACTS {
                self.invalidate_present_fact(*id, key)?;
            }
        }
        self.take_applied_config_of_change(checked.over)?;
        {
            let _policy = lock(self.policy()?, AT)?;
            self.replace_phone_group(registry.as_ref(), &staged, replacements)?;
            for id in &ids {
                self.withhold_policy_instance_availability(*id)?;
            }
        }
        for (_, name) in &members {
            self.take_backends_in_effect(name)?;
        }
        let handsets = || members.iter().map(|(id, name)| (*id, name.as_str()));
        match system {
            DeviceSystem::Android => device_state::add_handsets(&shared, handsets())?,
            DeviceSystem::Ios => {
                for (id, name) in &members {
                    self.owe_start_preparation(*id, name)?;
                }
            }
        }
        if let Some(display) = display {
            display.registration_changed();
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::InEffect)?;
        if !reader.adopt_group_binding(config_sha256, expected) {
            return Err(RuntimeHostError::fatal(
                HostCode::RuntimeComponentNotPrepared,
                AT,
                RuntimeErrorCode::RuntimeHalted,
            )
            .into());
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Adopted)?;
        drop(settings);
        drop(admission);
        // Never join the old watch under a lock its reader may need.
        match system {
            DeviceSystem::Android => device_link::add_handsets(&shared, device, handsets())?,
            DeviceSystem::Ios => {
                device_link::record_ios_bindings(self, ids.iter().map(|id| (*id, true)))?;
            }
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
        self.policy_wakes
            .raise_change(event.event_type(), PolicyTrigger::FactsChanged);
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: expected.applied(config_sha256),
            failure_outcome: None,
        })
    }

    fn group_in_the_way(
        &self,
        expected: &HandsetGroupBindingExpectation,
        members: &[(InstanceId, String)],
        admission: &MutexGuard<'_, ()>,
        closed: bool,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let status = match self.control_plane_status_projection(false, true) {
            Ok(status) => status,
            Err(failure) if failure.poison_runtime => return Err(failure),
            Err(failure) => return Ok(Some(changed().caused_by(failure.error.outcome()))),
        };
        if !status
            .handset_bindings()
            .is_some_and(|rows| expected.matches_registry(rows))
        {
            return Ok(Some(changed()));
        }
        let alias = &members[0].1;
        if let Some(refused) = self.device_in_use(alias, members, admission)? {
            return Ok(Some(refused));
        }
        if let Some(refused) = self.unconfirmed_close_on_device(alias, members)? {
            return Ok(Some(refused));
        }
        {
            let pauses = lock(&self.scheduling_pause, AT)?;
            for (_, name) in members {
                if let Some(due) = pauses.expiry_of(name)
                    && let Some(held) = pauses.instance_state(name)
                {
                    return Ok(Some(not_quiet(name).held_until(held.pause_reason, due)));
                }
                if pauses.awaits_client_reset(name) {
                    return Ok(Some(not_quiet(name)));
                }
            }
        }
        for (id, name) in members {
            if self.binding_busy(*id, name)?
                || (closed
                    && self
                        .execution()?
                        .has_owned_resources(*id)
                        .map_err(|error| RuntimeHostError::execution(AT, &error))?)
            {
                return Ok(Some(not_quiet(name)));
            }
        }
        Ok(None)
    }
}
