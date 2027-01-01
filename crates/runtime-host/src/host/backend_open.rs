// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::{BackendObservationStatus, BackendOpenEntry};
use actingcommand_device::BackendOpenObservation;

impl HostShared {
    /// The opens `error` carries, recorded as every open is. Workflow #515 ACIPB-WIRE fix round 1:
    /// an ACIPB touch open whose cause lands on another code (another writer's seat
    /// `device_in_use`, a sleeping phone `device_asleep`) makes its instance unavailable with that
    /// code, in the preparation and in a run's open alike.
    pub(super) fn append_backend_open_failure_observations(
        &self,
        error: &ExecutionKernelError,
        links: EventLinksDraft,
        source: EventSource,
        module: OriginModule,
    ) -> RuntimeHostResult<()> {
        self.append_session_opens(Err(error), links, source, module, false)
    }

    /// A window can prove its own frame and gesture, not readiness for policy.
    /// Even a failed gesture can carry a successful open before the failure.
    /// Still record every report and let failed opens withdraw availability.
    pub(super) fn append_session_opens(
        &self,
        result: Result<&[BackendOpenObservation], &ExecutionKernelError>,
        links: EventLinksDraft,
        source: EventSource,
        module: OriginModule,
        window: bool,
    ) -> RuntimeHostResult<()> {
        let error = match result {
            Ok(opens) if window => {
                return self.append_backend_open_records(opens, links, source, module, false, None);
            }
            Ok(opens) => {
                return self.append_backend_open_observations(opens, links, source, module);
            }
            Err(error) => error,
        };
        let instance_id = links.instance_id().copied();
        let landed = error
            .failure_context()
            .acipb_failure()
            .and_then(crate::error::acipb_landing_code);
        let opens = error.failure_context().backend_open_observations();
        if window {
            opens.iter().try_for_each(|open| {
                let report = &open.report;
                let failed = BackendObservationStatus::Failed;
                let withdraw = report.status == failed
                    || report.connection == failed
                    || (report.entry != BackendOpenEntry::Input && report.capture_check == failed)
                    || (report.entry != BackendOpenEntry::Capture && report.input_check == failed);
                self.append_backend_open_records(
                    std::slice::from_ref(open),
                    links.clone(),
                    source,
                    module,
                    withdraw,
                    if withdraw { landed } else { None },
                )
            })
        } else {
            self.append_backend_open_records(opens, links, source, module, true, landed)
        }
        .map_err(|writer| {
            writer.with_complete_failure(
                crate::error::RuntimeFailureRelation::DiagnosticArchive,
                RuntimeHostError::execution(HostLocation::BackendOpenSource, error),
            )
        })?;
        if window {
            Ok(())
        } else {
            self.note_backends_opened_in_use(instance_id)
        }
    }

    /// Workflow #479 IOS-BLACK fix round 1 (the coordinator's ruling 8 of 12-05;
    /// `contracts/device-binding.md`, "The black picture"): the opens `error`, a run's failed
    /// capture, carries. A capture that saw no picture (a picture its backend refused as no frame,
    /// nothing unconfirmed: `ExecutionKernelError::frame_refused_holding_nothing`) says nothing of
    /// its backend: its opens are recorded as every open is (`backend.open_observed`), but none
    /// becomes its instance's self-check facts or its `device.self_check` hint, and its policy
    /// availability is left as it was. Every other failure's opens are recorded as before
    /// ([`Self::append_backend_open_failure_observations`]).
    pub(super) fn append_run_capture_failure_observations(
        &self,
        error: &ExecutionKernelError,
        links: EventLinksDraft,
        source: EventSource,
        module: OriginModule,
    ) -> RuntimeHostResult<()> {
        if !error.frame_refused_holding_nothing() {
            return self.append_backend_open_failure_observations(error, links, source, module);
        }
        self.append_backend_open_records(
            error.failure_context().backend_open_observations(),
            links,
            source,
            module,
            false,
            None,
        )
        .map_err(|writer| {
            writer.with_complete_failure(
                crate::error::RuntimeFailureRelation::DiagnosticArchive,
                RuntimeHostError::execution(HostLocation::BackendOpenSource, error),
            )
        })
    }

    pub(super) fn append_backend_open_observations(
        &self,
        observations: &[BackendOpenObservation],
        links: EventLinksDraft,
        source: EventSource,
        module: OriginModule,
    ) -> RuntimeHostResult<()> {
        let instance_id = links.instance_id().copied();
        self.append_backend_open_records(observations, links, source, module, true, None)?;
        self.note_backends_opened_in_use(instance_id)
    }

    /// Workflow #513 hot slice 4 fix round 2: the one place that ends `instance_id`'s wait for the first
    /// open of backends a changed file gave it (`await_first_backend_open`) when a use of it opened them:
    /// a run, an input, an observation, a monitor's probe. Its stored self-check says so once it passes,
    /// the change having dropped that of the backends before. A preparation both of whose backends opened
    /// records them without coming here: it ends the wait only by passing, its close with it
    /// (`record_preparation_finished`); one of whose backends one did not open leaves no self-check that
    /// passes.
    fn note_backends_opened_in_use(
        &self,
        instance_id: Option<InstanceId>,
    ) -> RuntimeHostResult<()> {
        let Some(instance_id) = instance_id else {
            return Ok(());
        };
        let at = HostLocation::RecordBackendSelfcheckFacts;
        let awaited = lock(&self.stability_counter, at)?.awaits_backends(instance_id);
        if awaited && self.backend_selfcheck_passed(instance_id)? {
            lock(&self.stability_counter, at)?.backends_opened(instance_id);
        }
        Ok(())
    }

    /// The records of `observations`; with `self_check`, each recorded open then becomes its
    /// instance's self-check facts as well. Workflow #515 ACIPB-WIRE fix round 1: `landed`, the
    /// code a failed ACIPB touch open's cause landed on, is the code its instance is unavailable
    /// with. Every one is an info record, a failed open's too: it carries no outcome, so the ledger
    /// gives it its event type's category (`record_severity`), and what went wrong is in its report.
    pub(super) fn append_backend_open_records(
        &self,
        observations: &[BackendOpenObservation],
        links: EventLinksDraft,
        source: EventSource,
        module: OriginModule,
        self_check: bool,
        landed: Option<Code>,
    ) -> RuntimeHostResult<()> {
        if observations.is_empty() {
            return Ok(());
        }
        let gate = lock(
            &self.fact_write_gate,
            HostLocation::AppendBackendOpenObservations,
        )?;
        let mut persisted = Vec::new();
        let mut recorded = Vec::new();
        for observation in observations {
            let receipt = observation.occurrence.recorded_event::<EventId>();
            if receipt.get().is_some() {
                continue;
            }
            let event = self.append_event_under_fact_gate(
                EventSeverity::Info,
                source,
                module,
                EventActor::Runtime,
                links.clone(),
                RuntimePayloadDraft::backend_open_observed(
                    self.owner_epoch,
                    observation.report.clone(),
                ),
            )?;
            let _ = receipt.set(*event.event_id());
            persisted.push(event);
            recorded.push(&observation.report);
        }
        if !persisted.is_empty() {
            self.synchronize_fact_store_under_gate()?;
        }
        drop(gate);
        for event in persisted {
            self.observe_pipeline_event(&event)?;
        }
        if recorded.is_empty() || !self_check {
            return Ok(());
        }
        // Workflow #317 sc1: every recorded open becomes its instance's self-check facts and,
        // for a device self-checked instance, one `device.self_check` status hint (sc3); such a
        // physical policy instance is available only while its self-check passes (sc3).
        let instance_id = *links.instance_id().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::BackendSelfcheckInstanceMissing,
                HostLocation::RecordBackendSelfcheckFacts,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        for report in recorded {
            self.record_backend_selfcheck_facts(instance_id, &links, report, landed)?;
        }
        Ok(())
    }
}
