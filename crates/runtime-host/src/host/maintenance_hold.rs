// SPDX-License-Identifier: AGPL-3.0-only

//! MAINT-HOLD (beside UPD-1, `host/application_update.rs`, and #479 PERSON,
//! `host/person_required.rs`): the host's writes of the instance fact
//! `health.application.maintenance` (`crate::maintenance`), its only writer, and the stop of the
//! instance's application that goes with a run's end at a maintenance page.
//!
//! The writes, each reading the active record and writing the new one in one hold of the fact
//! write gate, observed at max(now on the Runtime clock, the previous record's observation + 1):
//!
//! - one more than the active record holds (none, or a value that is no count above 0: 1), before
//!   the terminal of any run (scheduled, direct, a startup package's, a ladder rung's) that a
//!   shared interrupt page with `result: maintenance` ended (`standard_pack.rs`,
//!   `end_by_maintenance`); every such run appends a record, so the record's observation is when
//!   the latest one met the page;
//! - 0, before the successful terminal of a run of the instance that the host did not start itself
//!   (no startup package's, no ladder rung's, no rest's) and that is no run of the instance's own
//!   startup package, only while the active record is above 0
//!   ([`HostShared::clear_maintenance_before_terminal`]; fix round 1: that record is read first
//!   outside the gate, and a count of 0 takes neither the gate nor a store synchronization);
//! - 0 at the start, for each configured instance that has no record yet, observed at the
//!   earliest valid time; a record already there is kept.
//!
//! The stop ([`HostShared::stop_application_at_maintenance`]): right after the run's write, the
//! application of an instance that declares a startup package is stopped on the run's own key by a
//! host-minted `ApplicationLifecycle { stop }`, the stop the idle action's `close_app` and the
//! switch's stop of another member send (`command.received`, `command.validated`, then the
//! application command's own records); the key stays with the run whatever the stop's result, so a
//! host whose leases close their session at every end sends it inside the run. Fix round 1: an
//! instance that declares none keeps its application, since nothing would start it again by itself;
//! the run dispatched after the wait then finds what was left on screen. A stop that fails short of
//! fatal, at any of its steps, is recorded as those stops record theirs and linked to the run's end,
//! and the run still ends with its own code; only a fatal one poisons. Nothing presses the page.

use super::contained_task::ContainedTaskTerminalDraft;
use super::facts::FactPublicationPurpose;
use super::input::ApplicationKey;
use super::resource_fence::UnconfirmedResources;
use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::maintenance::{
    MAINTENANCE_DETECTOR, MAINTENANCE_FACT_KEY, MAINTENANCE_RUN_PREFIX, MAINTENANCE_SCHEMA,
    MAINTENANCE_SEED, MAINTENANCE_SEED_OBSERVED_AT_UNIX_MS,
};
use actingcommand_contract::codes::ContractLocation;

impl HostShared {
    /// Records the instance `alias`'s `health.application.maintenance` as `next` gives it from the
    /// count its active record holds (0 without one, or for a value that is no count above 0),
    /// from `source_snapshot_id`; `next` answering `None` appends nothing. The active record is
    /// read, the time taken and the new record written in one hold of the fact write gate. The
    /// count written, if any. A refusal of the store is returned as it is (the caller fails its
    /// run, Fail Loud); a fatal one too, and it latches the Runtime.
    fn write_maintenance_count(
        &self,
        alias: &str,
        next: impl FnOnce(u32) -> Option<u32>,
        source_snapshot_id: String,
    ) -> RuntimeHostResult<Option<u32>> {
        let result = (|| -> RuntimeHostResult<Option<u32>> {
            let scope = FactScope::Instance {
                instance_id: alias.to_owned(),
            };
            let _gate = lock(&self.fact_write_gate, ContractLocation::PublishFact)?;
            self.synchronize_fact_store_under_gate()?;
            let previous = lock(&self.facts, ContractLocation::PublishFact)?
                .active_revision(&scope, MAINTENANCE_FACT_KEY)
                .map(|(record, _, _)| (record.content.clone(), record.observed_at_unix_ms));
            let held = previous
                .as_ref()
                .map_or(0, |(content, _)| held_count(content));
            let Some(count) = next(held) else {
                return Ok(None);
            };
            let now_unix_ms = self.clock.sample()?.unix_ms;
            let observed_at_unix_ms = previous.map_or(now_unix_ms, |(_, observed_at_unix_ms)| {
                now_unix_ms.max(observed_at_unix_ms.saturating_add(1))
            });
            self.publish_facts_under_gate(
                actingcommand_contract::FactObservation {
                    records: vec![maintenance_record(
                        alias,
                        count,
                        source_snapshot_id,
                        observed_at_unix_ms,
                    )?],
                },
                None,
                FactPublicationPurpose::Maintenance,
                (EventSource::Runtime, EventActor::Runtime),
            )?;
            Ok(Some(count))
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// A run on the instance `alias` met a maintenance page: its
    /// `health.application.maintenance` one higher, from `source_snapshot_id`. A refusal of the
    /// store is returned as it is; a fatal one too.
    pub(super) fn record_maintenance(
        &self,
        alias: &str,
        source_snapshot_id: String,
    ) -> RuntimeHostResult<()> {
        self.write_maintenance_count(
            alias,
            |held| Some(held.saturating_add(1)),
            source_snapshot_id,
        )
        .map(|_| ())
    }

    /// The count the instance `alias`'s `health.application.maintenance` holds now (0 without a
    /// record), with its record's observation (`None` without one). Test builds read it.
    #[cfg(test)]
    pub(super) fn maintenance_count(&self, alias: &str) -> RuntimeHostResult<(u32, Option<u64>)> {
        let active = self.active_fact_revision(
            &FactScope::Instance {
                instance_id: alias.to_owned(),
            },
            MAINTENANCE_FACT_KEY,
        )?;
        Ok(active.map_or((0, None), |(record, _, _)| {
            (
                held_count(&record.content),
                Some(record.observed_at_unix_ms),
            )
        }))
    }

    /// Workflow #526 rest here, fix round 1 (`contracts/device-group.md`, "The member the device rests
    /// on"): whether the deferral a maintenance page gave the instance `alias` has not ended now
    /// (`crate::maintenance::deferral_end`, by the interval in effect): none of its tasks is dispatched
    /// before. Read from memory, without the fact write gate, for the idle check.
    pub(super) fn maintenance_awaited(&self, alias: &str) -> RuntimeHostResult<bool> {
        let scope = FactScope::Instance {
            instance_id: alias.to_owned(),
        };
        let (count, observed_at_unix_ms) = lock(&self.facts, crate::codes::IdleLocation::Check)?
            .active_revision(&scope, MAINTENANCE_FACT_KEY)
            .map_or((0, 0), |(record, _, _)| {
                (held_count(&record.content), record.observed_at_unix_ms)
            });
        if count == 0 {
            return Ok(false);
        }
        let probe = self.unavailable_probe_config()?;
        let until = crate::maintenance::deferral_end(count, observed_at_unix_ms, &probe);
        Ok(self.runtime_clock_sample()?.unix_ms < until)
    }

    /// The start's seed: 0 for each configured policy instance that holds no record of the key, so
    /// the fact is never missing. A record already there is kept; a second start appends nothing.
    /// Any refusal fails the start, as a policy instance seed's does.
    pub(super) fn seed_maintenance_facts(&self) -> RuntimeHostResult<()> {
        let Some(inputs) =
            lock(&self.policy_inputs, HostLocation::SeedPolicyInstanceFacts)?.clone()
        else {
            return Ok(());
        };
        for instance in inputs.instance_seeds() {
            self.seed_maintenance_fact_of(&instance.instance_id)?;
        }
        Ok(())
    }

    /// [`Self::seed_maintenance_facts`]'s step for the configured policy instance
    /// `instance_alias`, which an instance added while the Runtime runs takes too.
    pub(super) fn seed_maintenance_fact_of(&self, instance_alias: &str) -> RuntimeHostResult<()> {
        let scope = FactScope::Instance {
            instance_id: instance_alias.to_owned(),
        };
        if self
            .active_fact_revision(&scope, MAINTENANCE_FACT_KEY)?
            .is_some()
        {
            return Ok(());
        }
        self.publish_facts(
            actingcommand_contract::FactObservation {
                records: vec![maintenance_seed_record(instance_alias)?],
            },
            None,
            FactPublicationPurpose::Maintenance,
        )
        .map(|_| ())
    }

    /// H9 (before a run's terminal): a successful run of the instance `token` names records its
    /// `health.application.maintenance` 0 while it is above 0, unless the host started the run
    /// itself (a startup package's, a ladder rung's, a rest's: `is_host_package`) or the run is one
    /// of the instance's own startup package (`own_startup`): a startup package that succeeds while
    /// the game is still closed (its package declaring the page itself) would end the deferral for
    /// nothing. A store refusal fails the run instead (its terminal carries the refusal; the fact
    /// stays as it was); a fatal failure poisons it. Every other terminal writes nothing.
    ///
    /// Fix round 1: the active record is read first without the fact write gate; a count of 0 (no
    /// record, or one that holds no count above 0) ends here, taking neither the gate nor a store
    /// synchronization, so a successful run's end gains no way to fail by this step. Only a count
    /// above 0 takes the gate, where the write reads the record again.
    pub(super) fn clear_maintenance_before_terminal(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        draft: &mut ContainedTaskTerminalDraft,
        own_startup: bool,
    ) -> Result<Option<RequestFailure>, RequestFailure> {
        if draft.outcome != TaskOutcome::Success || own_startup {
            return Ok(None);
        }
        let host_run = lock(
            &self.contained_runs,
            HostLocation::AppendContainedTaskTerminal,
        )?
        .get(&request.request_id())
        .is_some_and(|control| control.is_host_package());
        if host_run {
            return Ok(None);
        }
        let alias = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&token.instance_id())
        .map(|instance| instance.instance_alias.clone());
        let Some(alias) = alias else {
            return Ok(None);
        };
        let scope = FactScope::Instance {
            instance_id: alias.clone(),
        };
        let held = lock(&self.facts, HostLocation::AppendContainedTaskTerminal)?
            .active_revision(&scope, MAINTENANCE_FACT_KEY)
            .map_or(0, |(record, _, _)| held_count(&record.content));
        if held == 0 {
            return Ok(None);
        }
        let cleared = self.write_maintenance_count(
            &alias,
            |held| (held > 0).then_some(0),
            maintenance_run_snapshot(draft.run_id.transport()),
        );
        match cleared {
            Ok(_) => Ok(None),
            Err(error) if error.is_fatal() => Err(RequestFailure::poison_without_terminal(error)),
            Err(error) => {
                draft.outcome = TaskOutcome::Failure;
                draft.final_page = None;
                draft.failure = Some(error.outcome());
                draft.failure_severe = false;
                draft.scheduling_outcome = None;
                draft.selected_scheduling_outcome = None;
                Ok(Some(RequestFailure::request(
                    error,
                    RuntimeReceiptState::Failed,
                    None,
                )))
            }
        }
    }

    /// H4: stops the application of the instance `alias`, whose run holds `token` on
    /// `connection_id` ([`Self::send_maintenance_stop`]), when the instance declares a startup
    /// package. Fix round 1: an instance that declares none keeps its application, nothing sent
    /// (`Ok(None)`): once stopped, no automatic path would start it again. A failure short of fatal
    /// is returned for the run's end to link, whichever step it came from: the stop's own command
    /// recorded it under the stop's links, and one before the command went out (the instance table,
    /// an instance the stop cannot resolve) is recorded here as such a stop's, under `run_links`, the
    /// run's own. Only a fatal failure is the error, so one instance's trouble never stops the
    /// Runtime.
    pub(super) fn stop_application_at_maintenance(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        alias: &str,
        run_links: EventLinksDraft,
    ) -> RuntimeHostResult<Option<RuntimeHostError>> {
        let stopped = match self.has_startup_package(token.instance_id()) {
            Ok(false) => return Ok(None),
            Ok(true) => self.send_maintenance_stop(token, connection_id, alias),
            Err(error) => Err(error),
        };
        match stopped {
            Err(error) if !error.is_fatal() => {
                self.append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&error),
                    run_links,
                    None,
                )?;
                Ok(Some(error))
            }
            stopped => stopped,
        }
    }

    /// [`Self::stop_application_at_maintenance`]'s stop, as a host-minted
    /// `ApplicationLifecycle { stop }` under a fresh causation id: `command.received`,
    /// `command.validated`, then the application command's own records (`scheduler.admitted`,
    /// `application.intent`, `application.completed` or `application.failed`) under the stop's
    /// links. The key stays with the run whatever the result ([`ApplicationKey::Ladder`]), and the
    /// instance leaves its device with none in front. A failure of the command short of fatal is
    /// recorded as the idle action's stop records its own (an unconfirmed close fences the
    /// instance first) and returned (`Ok(Some)`); any other failure is the error.
    fn send_maintenance_stop(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        alias: &str,
    ) -> RuntimeHostResult<Option<RuntimeHostError>> {
        let instance_id = token.instance_id();
        let resolved = self
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?;
        let action = actingcommand_contract::ApplicationLifecycleAction::Stop;
        let issuer = self.events.issuer();
        let causation_id = issuer
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        let invalid = || {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::InterruptHandle,
                RuntimeErrorCode::RuntimeHalted,
            )
        };
        let message = RuntimeRequest::new(
            issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?,
            issuer
                .mint_correlation_id()
                .map_err(|_| runtime_identifier_error())?,
            Some(causation_id),
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::ApplicationLifecycle {
                instance_alias: alias.to_owned(),
                holder_id: token.holder_id(),
                action,
            },
        )
        .map_err(|_| invalid())?;
        let stop = message.validate().map_err(|_| invalid())?;
        let stop_links = self
            .events
            .request_links(&stop, Some(instance_id), None, None);
        for payload in [
            CommandPayloadDraft::received(action.event_action(), AuditInput::new()),
            CommandPayloadDraft::validated(
                action.event_action(),
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            ),
        ] {
            self.append_event_raw(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                stop_links.clone(),
                payload,
            )?;
        }
        // Workflow #437 ORD-1c: a member whose application is stopped leaves its device with none
        // in front, whatever the stop's result, as the idle action's close does. Workflow #526 rest
        // quiet: down, since what would be left in front is the maintenance page.
        self.forget_front(instance_id, super::switch::FrontLoss::Member)?;
        match self.application_control(
            &stop,
            token,
            action,
            connection_id,
            None,
            ApplicationKey::Ladder,
        ) {
            Ok(_) => Ok(None),
            Err(mut failure) => {
                if let UnconfirmedResources::Fenced(fence) = self.settle_unconfirmed_resources(
                    &failure.error,
                    Some(instance_id),
                    EventLinksDraft::default(),
                )? {
                    *failure.error = fence;
                    failure.poison_runtime = false;
                }
                if failure.poison_runtime {
                    return Err((*failure.error).into_fatal());
                }
                if failure.error.is_fatal() {
                    return Err(*failure.error);
                }
                self.append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&failure.error),
                    stop_links,
                    None,
                )?;
                Ok(Some(*failure.error))
            }
        }
    }
}

/// The count a record's content holds: its integer when above 0 (at most `u32::MAX`), else 0.
fn held_count(content: &FactContent) -> u32 {
    match content {
        FactContent::Inline {
            value: ContractFactValue::Integer(count),
        } if *count > 0 => u32::try_from(*count).unwrap_or(u32::MAX),
        _ => 0,
    }
}

/// One record of the instance `alias`'s `health.application.maintenance`: `count`, from
/// `source_snapshot_id`, observed at `observed_at_unix_ms`.
fn maintenance_record(
    alias: &str,
    count: u32,
    source_snapshot_id: String,
    observed_at_unix_ms: u64,
) -> RuntimeHostResult<FactRecord> {
    let value = ContractFactValue::Integer(i64::from(count));
    let digest = maintenance_digest(alias, observed_at_unix_ms, &value)?;
    Ok(FactRecord {
        scope: FactScope::Instance {
            instance_id: alias.to_owned(),
        },
        key: MAINTENANCE_FACT_KEY.to_owned(),
        content: FactContent::Inline { value },
        observed_at_unix_ms,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: MAINTENANCE_DETECTOR.to_owned(),
        source_snapshot_id,
        schema_version: MAINTENANCE_SCHEMA.to_owned(),
        resource_bundle_hash: digest,
        invalidate_on: Vec::new(),
    })
}

/// The start's seed record of `alias` (0, from the seed's snapshot, at its fixed observation), as
/// `HostShared::seed_maintenance_fact_of` publishes it.
pub(super) fn maintenance_seed_record(alias: &str) -> RuntimeHostResult<FactRecord> {
    maintenance_record(
        alias,
        0,
        MAINTENANCE_SEED.to_owned(),
        MAINTENANCE_SEED_OBSERVED_AT_UNIX_MS,
    )
}

/// The `source_snapshot_id` of a run's write: `maintenance:run:<run_id>`.
pub(super) fn maintenance_run_snapshot(run_id: &RunId) -> String {
    format!(
        "{MAINTENANCE_RUN_PREFIX}{}",
        crate::failure_identity::identifier_text(run_id)
    )
}

/// The lowercase hex SHA-256 of the instance alias, the observation time and the value: the
/// record's `resource_bundle_hash`.
fn maintenance_digest(
    alias: &str,
    observed_at_unix_ms: u64,
    value: &ContractFactValue,
) -> RuntimeHostResult<String> {
    let bytes = serde_json::to_vec(&(alias, observed_at_unix_ms, value)).map_err(|_| {
        RuntimeHostError::fatal(
            HostCode::FactSnapshotEncodeFailed,
            ContractLocation::PublishFacts,
            RuntimeErrorCode::RuntimeHalted,
        )
    })?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}
