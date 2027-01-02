// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::{CapturePurpose, HostCode, HostLocation};
use crate::error::spelled;
use actingcommand_contract::codes::SharedCode;
use actingcommand_execution_kernel::FrameOwner;

const MONITOR_POLL_INTERVAL: Duration = Duration::from_millis(25);

const MAX_MONITOR_PROBES_PER_TICK: usize = 16;

enum MonitorFailureStage {
    Capture,
    Artifact,
    Recognition,
}

/// Per-instance fence classification shared with emulator instance control.
pub(super) struct MonitorRecoveryAdmission {
    pub(super) reason: MonitorRecoveryCoordinationReason,
    lease_id: Option<LeaseId>,
}

impl MonitorRecoveryAdmission {
    pub(super) fn admitted(&self) -> bool {
        self.reason == MonitorRecoveryCoordinationReason::SchedulerAvailable
    }
}

impl HostShared {
    pub(super) fn configure_monitor(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        policy: RuntimeMonitorPolicy,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        // Workflow #479 F-2 fix round 1 (`contracts/device-binding.md`, "An iOS handset"): a
        // monitor captures on its own at each probe, so on an instance whose device system has no
        // backend in this build it is refused here, as its capture would be, and no probe ever
        // acts on that instance: nothing is recorded or changed.
        if let Some(refused) = super::lease::device_system_refusal(
            &resolved,
            super::lease::DeviceOperation::MonitorCapture,
            HostLocation::ConfigureMonitorRegistry,
        ) {
            return Err(RequestFailure::request(
                refused,
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        let links = self.append_client_command_intent(
            original,
            request,
            resolved.instance_id(),
            EventAction::MonitorConfigure,
            None,
        )?;
        let mut registry = lock(
            self.monitor_registry()?,
            HostLocation::ConfigureMonitorRegistry,
        )?;
        if !registry.allows(instance_alias) {
            return Err(self.monitor_alias_removed(links, EventAction::MonitorConfigure)?);
        }
        let update = match registry.prepare_configure(
            instance_alias,
            policy,
            unix_ms_now().map_err(RequestFailure::from)?,
        ) {
            Ok(update) => update,
            Err(error) => {
                return Err(self.monitor_mutation_failure(
                    links,
                    EventAction::MonitorConfigure,
                    error,
                )?);
            }
        };
        self.monitor_mutation_success(
            &mut registry,
            links,
            EventAction::MonitorConfigure,
            update,
            |status| RuntimeResult::MonitorConfigured { status },
        )
    }

    pub(super) fn clear_monitor(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        let links = self.append_client_command_intent(
            original,
            request,
            resolved.instance_id(),
            EventAction::MonitorClear,
            None,
        )?;
        let mut registry = lock(self.monitor_registry()?, HostLocation::ClearMonitorRegistry)?;
        if !registry.allows(instance_alias) {
            return Err(self.monitor_alias_removed(links, EventAction::MonitorClear)?);
        }
        let update = match registry.prepare_clear(instance_alias) {
            Ok(update) => update,
            Err(error) => {
                return Err(self.monitor_mutation_failure(
                    links,
                    EventAction::MonitorClear,
                    error,
                )?);
            }
        };
        self.monitor_mutation_success(
            &mut registry,
            links,
            EventAction::MonitorClear,
            update,
            |status| RuntimeResult::MonitorCleared { status },
        )
    }

    fn monitor_mutation_success(
        &self,
        registry: &mut MonitorRegistry,
        links: EventLinksDraft,
        action: EventAction,
        update: MonitorUpdate,
        result: impl FnOnce(actingcommand_contract::RuntimeMonitorInstanceStatus) -> RuntimeResult,
    ) -> Result<OperationSuccess, RequestFailure> {
        let effect = if update.changed {
            EffectDisposition::Performed
        } else {
            EffectDisposition::NotPerformed
        };
        let event = self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::validated_runtime_state(
                action,
                effect,
                update.fact,
                AuditInput::new(),
            ),
        )?;
        registry
            .apply(&event)
            .map_err(RequestFailure::poison_without_terminal)?;
        let Some(actingcommand_contract::RuntimeStateFact::MonitorChanged { change, .. }) =
            event.payload().runtime_state()
        else {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::MonitorCommittedStateMissing,
                    HostLocation::CommitMonitorUpdate,
                    RuntimeErrorCode::LedgerFailure,
                ),
            ));
        };
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: result(change.status.clone()),
            failure_outcome: None,
        })
    }

    /// Workflow #513 B1-3a (the coordinator's ruling 85): the registry no longer admits the
    /// request's alias, an instance being removed (its monitor cleared on record and its alias
    /// retired before it leaves the registered set): `instance_unknown`, Denied, its
    /// `command.rejected` recorded, nothing of the monitor changed and the Runtime going on.
    fn monitor_alias_removed(
        &self,
        links: EventLinksDraft,
        action: EventAction,
    ) -> Result<RequestFailure, RequestFailure> {
        let event = self.append_event(
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::rejected(
                action,
                DiagnosticCode::CommandRejected,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            ),
        )?;
        Ok(RequestFailure::request(
            RuntimeHostError::request(
                RuntimeErrorCode::InstanceUnknown,
                HostLocation::ValidateMonitorInstance,
                RuntimeErrorCode::InstanceUnknown,
            ),
            RuntimeReceiptState::Denied,
            Some(terminal(&event)),
        ))
    }

    fn monitor_mutation_failure(
        &self,
        links: EventLinksDraft,
        action: EventAction,
        error: RuntimeHostError,
    ) -> Result<RequestFailure, RequestFailure> {
        let event = self.append_event(
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::rejected(
                action,
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::Indeterminate,
                AuditInput::new(),
            ),
        )?;
        Ok(RequestFailure::poison(error, Some(terminal(&event))))
    }

    fn run_monitor_probe(&self, probe: &DueMonitorProbe) -> RuntimeHostResult<()> {
        let started_at_unix_ms = unix_ms_now()?;
        // Workflow #513 B1-3a: a probe read due before its instance was removed while the Runtime
        // runs (the removal retires the monitor's alias before the instance's registration, both
        // under the instance's admission guard) finds the alias gone, before or under the guard:
        // nothing is probed or recorded.
        let instance = match self.monitor_instance(&probe.instance_alias) {
            Ok(instance) => instance,
            Err(_) if !self.monitor_admits(&probe.instance_alias)? => return Ok(()),
            Err(error) => return Err(error),
        };
        let instance_guard = self
            .instance_guard(instance.instance_id())
            .map_err(|failure| *failure.error)?;
        let admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
        if !self.monitor_admits(&probe.instance_alias)? {
            return Ok(());
        }
        if instance.provenance() != ExecutionBackendProvenance::PhysicalDevice {
            return Err(RuntimeHostError::fatal(
                HostCode::FixtureMonitorScopeForbidden,
                HostLocation::RunMonitorProbe,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        // Workflow #437 MAPP-1d (`contracts/device-group.md`, "The monitor's probe in a device
        // group"): under the device's guard, a member of a device group of several whose device
        // another member holds makes no probe this round: nothing is captured or recorded and its
        // monitor state is left as it is, so the probe stays due and is taken again at the next
        // tick, taking a place of the tick and this guard each time (a blackout's takes neither).
        if self.monitor_probe_waits_for_device(instance.instance_id(), &admission)? {
            return Ok(());
        }
        // Workflow #501 S4 (E6): nor does an instance whose device a run lends to an external
        // runner now: its probe stays due and is taken again at a later tick, once the device is
        // back, as for another member's hold.
        if self.instance_lent(instance.instance_id())? {
            return Ok(());
        }
        let issued = self
            .events
            .issuer()
            .issue_monitor_probe(instance.instance_id())
            .map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::MonitorProbeIdIssueFailed,
                    HostLocation::RunMonitorProbe,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        self.probe_monitor_instance(probe, &instance, &issued, started_at_unix_ms, &admission)?;
        // Workflow #437 MAPP-1d: a member of a device group of several keeps no session from its
        // probe; it is closed before the guard frees the device, as a keyless observation's is.
        self.close_monitor_session_of_group(
            instance.instance_id(),
            issued.event_links(),
            &admission,
        )
    }

    /// One monitor probe of `instance` (its records, its capture, its recognition and its
    /// verdict), under the device's admission guard (`admission`), which the caller holds to the
    /// end.
    fn probe_monitor_instance(
        &self,
        probe: &DueMonitorProbe,
        instance: &RegisteredInstance,
        issued: &IssuedMonitorProbe,
        started_at_unix_ms: u64,
        admission: &MutexGuard<'_, ()>,
    ) -> RuntimeHostResult<()> {
        let links = issued.event_links();
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            MonitorPayloadDraft::requested(AuditInput::new()),
        )?;
        if let Err(error) = self.admit_capacity() {
            if error.is_fatal() {
                return Err(error);
            }
            return self.refuse_monitor_probe(probe, links, started_at_unix_ms, error);
        }
        // The probe would open the device session: a pending discovery binding refuses it
        // typed (`instance_not_running`) before any capture is requested.
        if let Err(error) = instance_not_running(instance) {
            return self.refuse_monitor_probe(probe, links, started_at_unix_ms, error);
        }
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            MonitorPayloadDraft::started(AuditInput::new()),
        )?;
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Device,
            OriginModule::Capture,
            EventActor::Runtime,
            links.clone(),
            CapturePayloadDraft::requested(EventAction::CaptureObserve, AuditInput::new()),
        )?;
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Recognition,
            EventActor::Runtime,
            links.clone(),
            RecognitionPayloadDraft::requested(EventAction::RecognitionObserve, AuditInput::new()),
        )?;

        let frame_id = links.frame_id().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::MonitorFrameIdentityMissing,
                HostLocation::RunMonitorCapture,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let frame_store = actingcommand_artifact_store::FrameStore::new(
            frame_retention::spill_root(self.artifacts.root(), frame_id)
                .map_err(RuntimeHostError::artifact)?,
            self.capture_frame_store_config(),
        )
        .map_err(RuntimeHostError::artifact)?;
        let memory = frame_store.memory_budget();
        let registration = self.mark_resources_in_use()?;
        // #411 A49: a monitor probe is a keyless observer; it leaves the frame of a run in flight
        // on the instance in place.
        let captured = self.execution()?.capture_retained_with_registration_guard(
            &probe.instance_alias,
            FrameOwner::Observer,
            registration,
            memory.clone(),
        );
        let mut frame = match captured {
            Ok(mut frame) => {
                self.append_backend_open_observations(
                    &std::mem::take(&mut frame.backend_open_observations),
                    links.clone(),
                    EventSource::Device,
                    OriginModule::Capture,
                )?;
                frame
            }
            Err(error) => {
                self.append_backend_open_failure_observations(
                    &error,
                    links.clone(),
                    EventSource::Device,
                    OriginModule::Capture,
                )?;
                let error =
                    self.finish_capture_failure_while_guarded(error, links.clone(), admission)?;
                let error = RuntimeHostError::execution(HostLocation::RunMonitorCapture, &error);
                let error = match self.settle_unconfirmed_resources(
                    &error,
                    Some(instance.instance_id()),
                    links.clone(),
                )? {
                    super::resource_fence::UnconfirmedResources::Confirmed => error,
                    // Workflow #403: the instance is fenced; the probe fails non-fatally.
                    super::resource_fence::UnconfirmedResources::Fenced(fence) => fence,
                    super::resource_fence::UnconfirmedResources::Retained => return Err(error),
                };
                return self.finish_monitor_failure(
                    probe,
                    &links,
                    started_at_unix_ms,
                    error,
                    MonitorFailureStage::Capture,
                );
            }
        };
        let prepared = (|| -> actingcommand_device::DeviceResult<()> {
            frame.validate_layout()?;
            let required = frame.artifact_png_workspace_bytes()?;
            let mut workspace = memory.reserve(required)?;
            if let std::borrow::Cow::Owned(png) = frame.png_for_artifact_with_budget(required)? {
                frame.retain_admitted_png(png, &mut workspace)?;
            }
            Ok(())
        })();
        if let Err(error) = prepared {
            let error = if error.frame_memory_failure().is_some() {
                RuntimeHostError::artifact(ArtifactStoreError::incoming_frame(error))
            } else {
                RuntimeHostError::request(
                    SharedCode::CaptureFrameInvalid,
                    HostLocation::RunMonitorCapture,
                    RuntimeErrorCode::CaptureFailed,
                )
            };
            if error.is_fatal() {
                return Err(error);
            }
            return self.finish_monitor_failure(
                probe,
                &links,
                started_at_unix_ms,
                error,
                MonitorFailureStage::Capture,
            );
        }
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Device,
            OriginModule::Capture,
            EventActor::Runtime,
            links.clone(),
            CapturePayloadDraft::completed_with_capture_acquire(
                EventAction::CaptureObserve,
                EffectDisposition::Performed,
                frame.width,
                frame.height,
                frame.capture_acquire_us(),
                AuditInput::new(),
            ),
        )?;
        self.note_capture_timing(
            &probe.instance_alias,
            CapturePurpose::Monitor,
            frame.capture_timing(),
        );
        let write_context =
            ArtifactWriteContext::new(issued.artifact_links(), links.clone(), unix_ms_now()?);
        let mut sink = RuntimeArtifactEventSink {
            ledger: &self.ledger,
            events: &self.events,
        };
        let persisted = (|| -> ArtifactStoreResult<()> {
            let mut pipeline = CapturePipeline::open_with_frame_store(
                Arc::clone(&self.artifacts),
                frame_store,
                CapturePipelineConfig {
                    frame_store: self.capture_frame_store_config(),
                    retention_class: RetentionClass::Adaptive,
                    redaction_state: ArtifactRedactionState::NotRequired,
                    ..CapturePipelineConfig::default()
                },
                write_context.clone(),
                &mut sink,
            )?;
            pipeline.with_frame_copy(&frame, |pipeline, frame| -> ArtifactStoreResult<()> {
                pipeline.record_frame(
                    FrameStoreFrameInput {
                        frame_index: 0,
                        file_name: "frame-0.png".to_owned(),
                        label: "initial".to_owned(),
                        recognition_state: RecognitionState::Pending,
                        pinned_reason: None,
                        frame,
                    },
                    write_context,
                    &mut sink,
                )?;
                pipeline.persist_frame(0, &mut sink)?;
                pipeline.cleanup_spills()?;
                Ok(())
            })?
        })();
        if let Err(error) = persisted {
            let error = RuntimeHostError::artifact(error);
            if error.is_fatal() {
                return Err(error);
            }
            return self.finish_monitor_failure(
                probe,
                &links,
                started_at_unix_ms,
                error,
                MonitorFailureStage::Artifact,
            );
        }

        let observation = match self.execution()?.observe_monitor(
            &probe.instance_alias,
            probe.policy.expected_page(),
            &frame,
        ) {
            Ok(observation) => observation,
            Err(error) => {
                let error =
                    RuntimeHostError::execution(HostLocation::ClassifyMonitorObservation, &error);
                return self.finish_monitor_failure(
                    probe,
                    &links,
                    started_at_unix_ms,
                    error,
                    MonitorFailureStage::Recognition,
                );
            }
        };
        let decision =
            decide_monitor(probe.policy.decision_policy(), &observation).map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::MonitorDecisionInvalid,
                    HostLocation::RunMonitorProbe,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Recognition,
            EventActor::Runtime,
            links.clone(),
            RecognitionPayloadDraft::completed(
                EventAction::RecognitionObserve,
                EffectDisposition::Performed,
                frame.width,
                frame.height,
                RecognitionVerdict::FrameDecoded,
                AuditInput::new(),
            ),
        )?;
        let mut registry = lock(self.monitor_registry()?, HostLocation::CompleteMonitorProbe)?;
        let update = registry.prepare_completion(
            probe,
            started_at_unix_ms,
            unix_ms_now()?,
            decision.clone(),
        )?;
        let completed = self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            MonitorPayloadDraft::completed(
                EffectDisposition::Performed,
                observation,
                decision.clone(),
                AuditInput::new(),
            )
            .with_runtime_state(update.fact)
            .map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::MonitorStateInvalid,
                    HostLocation::CompleteMonitorProbe,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?,
        )?;
        registry.apply(&completed)?;
        drop(registry);
        if update.changed {
            self.record_monitor_recovery_coordination(instance, issued, &decision)?;
        }
        Ok(())
    }

    /// A probe refused before it started (no capacity, or the instance is not running):
    /// `monitor.failed` with the refusal's runtime code plus the `runtime.failed` record.
    fn refuse_monitor_probe(
        &self,
        probe: &DueMonitorProbe,
        links: EventLinksDraft,
        started_at_unix_ms: u64,
        error: RuntimeHostError,
    ) -> RuntimeHostResult<()> {
        let mut registry = lock(self.monitor_registry()?, HostLocation::RefuseMonitorProbe)?;
        let update = registry.prepare_failure(
            probe,
            started_at_unix_ms,
            unix_ms_now()?,
            error.projection().code,
        )?;
        let failed = self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            MonitorPayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            )
            .with_runtime_state(update.fact)
            .map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::MonitorStateInvalid,
                    HostLocation::RefuseMonitorProbe,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?,
        )?;
        registry.apply(&failed)?;
        drop(registry);
        self.record_required_failure(&error, &failed, links)
    }

    fn record_monitor_recovery_coordination(
        &self,
        instance: &RegisteredInstance,
        issued: &IssuedMonitorProbe,
        decision: &actingcommand_contract::MonitorDecision,
    ) -> RuntimeHostResult<()> {
        let Some(recovery) = decision.recovery() else {
            return Ok(());
        };
        let admission = self.monitor_recovery_admission(instance.instance_id())?;
        let links = admission.lease_id.map_or_else(
            || issued.event_links(),
            |lease_id| issued.event_links_with_lease(lease_id),
        );
        let (severity, payload) = if admission.admitted() {
            (
                EventSeverity::Info,
                MonitorPayloadDraft::recovery_admitted(recovery, AuditInput::new()),
            )
        } else {
            (
                EventSeverity::Warning,
                MonitorPayloadDraft::recovery_deferred(
                    recovery,
                    admission.reason,
                    AuditInput::new(),
                ),
            )
        };
        self.append_event_raw(
            severity,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            payload,
        )?;
        Ok(())
    }

    pub(super) fn monitor_recovery_admission(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<MonitorRecoveryAdmission> {
        let now = self.monotonic_ms()?;
        let scheduler = lock(&self.scheduler, HostLocation::CoordinateMonitorRecovery)?;
        if let Some(active) = scheduler.active_lease(instance_id) {
            let token = active.token();
            if token.owner_epoch() != self.owner_epoch || token.instance_id() != instance_id {
                return Err(RuntimeHostError::fatal(
                    HostCode::MonitorRecoveryFencingStateInvalid,
                    HostLocation::CoordinateMonitorRecovery,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            let reason = if token.expires_at_monotonic_ms() <= now {
                MonitorRecoveryCoordinationReason::LeaseExpired
            } else if active.destructive_step_active() {
                MonitorRecoveryCoordinationReason::DestructiveStepActive
            } else if active.preempt_requested() {
                MonitorRecoveryCoordinationReason::PreemptionPending
            } else {
                MonitorRecoveryCoordinationReason::ActiveLease
            };
            return Ok(MonitorRecoveryAdmission {
                reason,
                lease_id: Some(token.lease_id()),
            });
        }
        let reason = if scheduler.cooldown_active(instance_id, now) {
            MonitorRecoveryCoordinationReason::TakeoverCooldown
        } else if scheduler.queued_count(instance_id) > 0 {
            MonitorRecoveryCoordinationReason::QueuedLeaseRequests
        } else {
            MonitorRecoveryCoordinationReason::SchedulerAvailable
        };
        Ok(MonitorRecoveryAdmission {
            reason,
            lease_id: None,
        })
    }

    fn finish_monitor_failure(
        &self,
        probe: &DueMonitorProbe,
        links: &EventLinksDraft,
        started_at_unix_ms: u64,
        error: RuntimeHostError,
        stage: MonitorFailureStage,
    ) -> RuntimeHostResult<()> {
        let runtime_code = error.projection().code;
        let diagnostic = match stage {
            MonitorFailureStage::Capture => DiagnosticCode::CaptureFailed,
            MonitorFailureStage::Artifact => DiagnosticCode::RuntimeDiagnostic,
            MonitorFailureStage::Recognition => DiagnosticCode::RecognitionFailed,
        };
        if matches!(stage, MonitorFailureStage::Capture) {
            let payload = CapturePayloadDraft::failed_with_causes(
                EventAction::CaptureObserve,
                diagnostic,
                if spelled(
                    error.code(),
                    &[
                        SharedCode::CaptureFrameInvalid.code(),
                        SharedCode::FrameWorkspaceUnavailable.code(),
                    ],
                ) {
                    EffectDisposition::Indeterminate
                } else {
                    EffectDisposition::NotPerformed
                },
                error.record_outcome(),
                error.diagnostic_detail().cloned(),
                error.cleanup_cause().cloned(),
                AuditInput::new(),
            );
            let failed = self.append_event_raw(
                EventSeverity::Error,
                EventSource::Device,
                OriginModule::Capture,
                EventActor::Runtime,
                links.clone(),
                payload,
            )?;
            self.record_required_failure(&error, &failed, links.clone())?;
        }
        self.append_event_raw(
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Recognition,
            EventActor::Runtime,
            links.clone(),
            RecognitionPayloadDraft::failed(
                EventAction::RecognitionObserve,
                diagnostic,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            ),
        )?;
        let mut registry = lock(self.monitor_registry()?, HostLocation::FailMonitorProbe)?;
        let update =
            registry.prepare_failure(probe, started_at_unix_ms, unix_ms_now()?, runtime_code)?;
        let failed = self.append_event_raw(
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            MonitorPayloadDraft::failed(
                diagnostic,
                if matches!(stage, MonitorFailureStage::Artifact) {
                    EffectDisposition::Performed
                } else {
                    EffectDisposition::NotPerformed
                },
                AuditInput::new(),
            )
            .with_runtime_state(update.fact)
            .map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::MonitorStateInvalid,
                    HostLocation::FailMonitorProbe,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?,
        )?;
        registry.apply(&failed)?;
        drop(registry);
        if matches!(stage, MonitorFailureStage::Artifact) {
            self.record_required_failure(&error, &failed, links.clone())?;
        }
        if error.code()
            == actingcommand_execution_kernel::ExecutionKernelCode::MonitorObservationInvalid
                .as_str()
            || (error.is_fatal()
                && spelled(
                    error.code(),
                    &[
                        SharedCode::FrameWorkspaceUnavailable.code(),
                        SharedCode::FrameMemoryOwnerMissingOrMismatched.code(),
                        SharedCode::FrameMemoryAccountingInvalid.code(),
                        SharedCode::FrameMemoryBudgetSourceFailed.code(),
                    ],
                ))
        {
            return Err(error);
        }
        Ok(())
    }

    /// Workflow #437 MAPP-1d (`contracts/device-group.md`, "The monitor's probe in a device
    /// group"): whether this round of the monitor probe of `instance_id` is not made because
    /// another member of its device group of several holds the device, by the judgement a keyless
    /// observation of a member is refused by (`device_held_by_another_member`), under the device's
    /// admission guard (`admission`). `false` for an instance alone on its device, before any
    /// lock.
    fn monitor_probe_waits_for_device(
        &self,
        instance_id: InstanceId,
        admission: &MutexGuard<'_, ()>,
    ) -> RuntimeHostResult<bool> {
        #[cfg(test)]
        if self.mapp1d_off_for_test.load(Ordering::Acquire) {
            return Ok(false);
        }
        self.device_held_by_another_member(instance_id, admission)
    }

    /// Workflow #437 MAPP-1d: the close of the session the monitor probe of `instance_id`, a
    /// member of a device group of several, opened on a free device, before the probe lets the
    /// device's admission guard (`admission`) go, under a session close ahead
    /// (`close_keyless_session_of_group`, as a keyless observation's). A device the member's own
    /// lease holds leaves the session to that lease's end; an instance alone on its device keeps
    /// its session, as before. A failed close is recorded by the close path, an unconfirmed one
    /// fences the member there, and the probe ends with its own records; only a failure that
    /// poisons the Runtime is returned.
    fn close_monitor_session_of_group(
        &self,
        instance_id: InstanceId,
        links: EventLinksDraft,
        admission: &MutexGuard<'_, ()>,
    ) -> RuntimeHostResult<()> {
        #[cfg(test)]
        if self.mapp1d_off_for_test.load(Ordering::Acquire) {
            return Ok(());
        }
        match self.close_keyless_session_of_group(instance_id, links, admission) {
            Ok(()) => Ok(()),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                Err((*failure.error).into_fatal())
            }
            Err(_) => Ok(()),
        }
    }

    /// Workflow #513 B1-3a: whether the monitor registry still admits `instance_alias`.
    fn monitor_admits(&self, instance_alias: &str) -> RuntimeHostResult<bool> {
        Ok(lock(self.monitor_registry()?, HostLocation::ReadDueMonitors)?.allows(instance_alias))
    }

    fn monitor_instance(&self, instance_alias: &str) -> RuntimeHostResult<RegisteredInstance> {
        // The identity check runs under the registry lock so an endpoint rebinding is never
        // observed half-applied.
        let registry = lock(
            &self.registered_instances,
            HostLocation::ResolveMonitorInstance,
        )?;
        let registered = registry
            .values()
            .find(|instance| instance.instance_alias == instance_alias)
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::MonitorInstanceUnknown,
                    HostLocation::ResolveMonitorInstance,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        let resolved = self.execution()?.resolve(instance_alias).map_err(|error| {
            RuntimeHostError::execution(HostLocation::ResolveMonitorInstance, &error)
        })?;
        if resolved.instance_id() != registered.instance_id
            || resolved.audit_endpoint() != registered.audit_endpoint
            || resolved.provenance() != registered.provenance
        {
            return Err(RuntimeHostError::fatal(
                HostCode::RuntimeInstanceIdentityMismatch,
                HostLocation::ResolveMonitorInstance,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok(registered.clone())
    }
}

/// Workflow #386 SR-4a3 (frozen scheduling model v1.4.2 §5.2a rule 17, T17;
/// `scheduling-blackout.md`, "Complete silence"): a due probe of an instance a blackout covers
/// takes no frame and records nothing (no request, no failure); it stays due and is taken at the
/// first tick after the blackout's end. Such probes are passed over before the tick's bound, so
/// they never crowd out the probes of other instances.
pub(super) fn monitor_probe_loop(shared: Arc<HostShared>) -> RuntimeHostResult<()> {
    while !shared.fatal.is_shutdown_requested() {
        let now_unix_ms = unix_ms_now()?;
        let due = lock(shared.monitor_registry()?, HostLocation::ReadDueMonitors)?
            .due(now_unix_ms, usize::MAX)?;
        let mut audible = Vec::with_capacity(due.len().min(MAX_MONITOR_PROBES_PER_TICK));
        for probe in due {
            if audible.len() == MAX_MONITOR_PROBES_PER_TICK {
                break;
            }
            match shared.monitor_probe_silenced(&probe.instance_alias) {
                Ok(true) => {}
                Ok(false) => audible.push(probe),
                Err(error) => {
                    shared.fatal.mark(error.clone())?;
                    return Err(error);
                }
            }
        }
        for probe in audible {
            if shared.fatal.is_shutdown_requested() {
                return Ok(());
            }
            // Workflow #437 MAPP-1d, tests: a test that holds the loop runs each round itself.
            #[cfg(test)]
            if shared.monitor_loop_held_for_test.load(Ordering::Acquire) {
                break;
            }
            let Some(_work) = shared.begin_work()? else {
                break;
            };
            if let Err(error) = shared.run_monitor_probe(&probe) {
                shared.fatal.mark(error.clone())?;
                return Err(error);
            }
        }
        thread::sleep(MONITOR_POLL_INTERVAL);
    }
    Ok(())
}

/// Workflow #437 MAPP-1d, tests: the resident monitor loop held, and one round of a due probe run
/// by the test itself.
#[cfg(test)]
impl RuntimeHost {
    /// The resident monitor loop takes no probe from now on; the test runs each round itself
    /// ([`Self::run_due_monitor_probe_for_test`]). Called before any monitor is configured.
    pub(crate) fn hold_monitor_loop_for_test(&self) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::HoldMonitorLoopForTest;
        self.shared_ref(location)?
            .monitor_loop_held_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// One round of the monitor probe of `instance_alias`, as the resident loop runs it, when the
    /// registry reports it due now; `false` (nothing run) when it is not due.
    pub(crate) fn run_due_monitor_probe_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<bool> {
        let location = crate::codes::test_spellings::TestLocation::RunDueMonitorProbeForTest;
        let shared = self.shared_ref(location)?;
        let due = lock(shared.monitor_registry()?, HostLocation::ReadDueMonitors)?
            .due(unix_ms_now()?, usize::MAX)?;
        let Some(probe) = due
            .into_iter()
            .find(|probe| probe.instance_alias == instance_alias)
        else {
            return Ok(false);
        };
        shared.run_monitor_probe(&probe)?;
        Ok(true)
    }

    /// Turns MAPP-1d's branches off (`true`) or on again: while off, nothing of the slice applies
    /// (`HostShared::mapp1d_off_for_test`), as before it.
    pub(crate) fn mapp1d_off_for_test(&self, off: bool) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::Mapp1dOffForTest;
        self.shared_ref(location)?
            .mapp1d_off_for_test
            .store(off, Ordering::Release);
        Ok(())
    }
}
