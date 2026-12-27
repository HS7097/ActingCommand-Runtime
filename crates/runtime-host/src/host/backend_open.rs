// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::BackendObservationStatus;
use actingcommand_device::{BackendOpenObservation, acipb_stream_ended_as_planned};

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
        let landed = error
            .failure_context()
            .acipb_failure()
            .and_then(crate::error::acipb_landing_code);
        self.append_backend_open_records(
            error.failure_context().backend_open_observations(),
            links,
            source,
            module,
            true,
            landed,
        )
        .map_err(|writer| {
            writer.with_complete_failure(
                crate::error::RuntimeFailureRelation::DiagnosticArchive,
                RuntimeHostError::execution(HostLocation::BackendOpenSource, error),
            )
        })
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
        self.append_backend_open_records(observations, links, source, module, true, None)
    }

    /// The records of `observations`; with `self_check`, each recorded open then becomes its
    /// instance's self-check facts as well. Workflow #515 ACIPB-WIRE fix round 1: `landed`, the
    /// code a failed ACIPB touch open's cause landed on, is the code its instance is unavailable
    /// with. Workflow #515 S2d: a passed open whose warnings only say that an ACIPB stream ended as
    /// planned before it is an info record.
    fn append_backend_open_records(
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
                if observation.report.status == BackendObservationStatus::Failed
                    || observation.report.capture_check == BackendObservationStatus::Failed
                    || observation.report.input_check == BackendObservationStatus::Failed
                {
                    EventSeverity::Error
                } else if observation
                    .report
                    .warnings
                    .iter()
                    .any(|warning| !acipb_stream_ended_as_planned(warning))
                    || observation
                        .report
                        .attempts
                        .iter()
                        .any(|attempt| attempt.status == BackendObservationStatus::Failed)
                {
                    EventSeverity::Warning
                } else {
                    EventSeverity::Info
                },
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
