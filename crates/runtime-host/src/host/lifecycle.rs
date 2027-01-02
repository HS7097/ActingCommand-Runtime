// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::HostLocation;
use actingcommand_contract::outcome::Outcome;

/// The detail category of the start's record of an instance without its emulator
/// ([`HostShared::record_unresolved_emulator`]), by which the wake of it knows the record: its outcome
/// has the code the entry was refused with.
pub(super) const UNRESOLVED_EMULATOR_DETAIL: &str = "startup_discovery";

impl RuntimeLifecycleFailureStage {
    /// The stage's registered location: the `stage` of its lifecycle failure's outcome and of
    /// its record's diagnostic detail (Workflow #378 A2-P; the detail kept the dotted
    /// `runtime.lifecycle.*` token until then).
    pub(super) const fn location(self) -> HostLocation {
        match self {
            Self::PolicyInitialization => HostLocation::RuntimeLifecyclePolicyInitialization,
            Self::PolicyMonitor => HostLocation::RuntimeLifecyclePolicyMonitor,
            Self::PolicyForward => HostLocation::RuntimeLifecyclePolicyForward,
            Self::StrategicReport => HostLocation::RuntimeLifecycleStrategicReport,
            Self::SessionClose => HostLocation::RuntimeLifecycleSessionClose,
            Self::ConnectionPreparation => HostLocation::RuntimeLifecycleConnectionPreparation,
            Self::OperationCleanup => HostLocation::RuntimeLifecycleOperationCleanup,
            Self::ConnectionCleanup => HostLocation::RuntimeLifecycleConnectionCleanup,
            Self::ShutdownJoin => HostLocation::RuntimeLifecycleShutdownJoin,
            Self::InfoFileRemoval => HostLocation::RuntimeLifecycleInfoFileRemoval,
            Self::RetainedReference => HostLocation::RuntimeLifecycleRetainedReference,
            Self::HostClose => HostLocation::RuntimeLifecycleHostClose,
            Self::PolicyDriver => HostLocation::RuntimeLifecyclePolicyDriver,
            Self::PolicyControl => HostLocation::RuntimeLifecyclePolicyControl,
            Self::PolicyBootstrap => HostLocation::RuntimeLifecyclePolicyBootstrap,
        }
    }
}

impl HostShared {
    pub(super) fn append_lifecycle_observed(
        &self,
        phase: RuntimeLifecyclePhase,
        links: EventLinksDraft,
    ) -> RuntimeHostResult<EventId> {
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::lifecycle_observed(self.owner_epoch, phase, AuditInput::new()),
        )
        .map(|event| *event.event_id())
        .map_err(|_| ledger_error(HostLocation::AppendRuntimeLifecycleObserved))
    }

    pub(super) fn append_stdio_close_observations(
        &self,
        observations: &[actingcommand_execution_kernel::ExecutionStdioObservation],
        instance_id: Option<InstanceId>,
        links: EventLinksDraft,
    ) -> RuntimeHostResult<()> {
        if observations.is_empty() {
            return Ok(());
        }
        let gate = lock(&self.fact_write_gate, HostLocation::AppendVendorStdioClose)?;
        let mut persisted = Vec::new();
        for observation in observations {
            if observation.recorded_event.get().is_some() {
                continue;
            }
            let residual = observation.facts.paths.iter().any(|path| {
                matches!(
                    path.removal,
                    actingcommand_contract::StdioPathRemoval::Residual(_)
                )
            });
            // FOREIGN-WRITE (FW6): a close that found the vendor sink's handle moved is a warning.
            let sink_moved = observation.facts.sink_moved();
            let event = self
                .append_event_under_fact_gate(
                    if residual || sink_moved {
                        EventSeverity::Warning
                    } else {
                        EventSeverity::Info
                    },
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                    links.clone(),
                    RuntimePayloadDraft::vendor_stdio_close(
                        self.owner_epoch,
                        instance_id,
                        (*observation.facts).clone(),
                    ),
                )
                .map_err(|_| ledger_error(HostLocation::AppendVendorStdioClose))?;
            persisted.push((observation, event));
        }
        if !persisted.is_empty() {
            self.synchronize_fact_store_under_gate()?;
            for (observation, event) in &persisted {
                let _ = observation.recorded_event.set(*event.event_id());
            }
        }
        drop(gate);
        for (_, event) in persisted {
            self.observe_pipeline_event(&event)?;
        }
        Ok(())
    }

    /// FOREIGN-WRITE fix round 1 (`contracts/nemu-owned-resource-close.md`, "Vendor output"):
    /// each warning the device layer gave about the vendor output since the last call
    /// (`actingcommand_device::take_vendor_output_warnings`: a cut back of the vendor sink
    /// refused, a vendor library's file changed at its path, the daemon's sink opened in the
    /// system's temporary directory, a sink a session's close found moved), first to the daemon's
    /// log, then as one Warning `runtime.failed` with system links whose outcome is the warning,
    /// as the frame stores' floor warnings are. Called at the start and at each tick of the sweep.
    pub(super) fn record_vendor_output_warnings(&self) -> RuntimeHostResult<()> {
        for warning in actingcommand_device::take_vendor_output_warnings() {
            self.fatal.report_warning(&warning);
            self.append_event_raw(
                // The envelope derives the record's severity from the warning's category.
                EventSeverity::Warning,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                self.events.system_links()?,
                RuntimePayloadDraft::failed(
                    DiagnosticCode::RuntimeDiagnostic,
                    EffectDisposition::NotPerformed,
                    warning,
                    DiagnosticDetailDraft::new(
                        "vendor_output",
                        HostLocation::RecordVendorOutputWarnings,
                        "nemu_ipc",
                        HostLocation::RecordVendorOutputWarnings.as_str(),
                    ),
                    AuditInput::new(),
                ),
            )?;
        }
        Ok(())
    }

    /// Since 0.12.200 (`contracts/provider-startup.md`, "An entry the discovery does not resolve"):
    /// the start's record of `instance_id`, whose emulator its discovery did not resolve: one
    /// `runtime.failed` under the instance whose outcome is `refusal` as the start refused the
    /// entry (its own code, the alias and what the entry declares), so its severity is that code's,
    /// `error`; then the same outcome to the daemon's log. Written once per start.
    pub(super) fn record_unresolved_emulator(
        &self,
        instance_id: InstanceId,
        refusal: &Outcome,
    ) -> RuntimeHostResult<()> {
        let links = self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id));
        self.append_event_raw(
            // The envelope derives the record's severity from the refusal's category.
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                refusal.clone(),
                DiagnosticDetailDraft::new(
                    UNRESOLVED_EMULATOR_DETAIL,
                    HostLocation::AdbEndpointUnresolved,
                    "mumu_manager",
                    actingcommand_contract::codes::ContractLocation::DiscoverInstances.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(refusal);
        Ok(())
    }

    pub(super) fn append_lifecycle_failure(
        &self,
        stage: RuntimeLifecycleFailureStage,
        failure: RuntimeLifecycleFailure<'_>,
        links: EventLinksDraft,
        entered_event_id: Option<EventId>,
    ) -> RuntimeHostResult<()> {
        self.append_lifecycle_failure_with_severity(stage, failure, links, entered_event_id, None)
    }

    /// `append_lifecycle_failure` whose primary record of a non-fatal failure requests
    /// `primary_severity` instead of `Error`; a cause record and a fatal record keep theirs
    /// (Workflow #336 L2c: a `linear_steps` task failure's record takes its terminal's severity).
    /// Ledger revision 3 derives every record's severity from its outcome's category, so the
    /// record and the terminal of the same failure agree; only a `Debug` request is kept.
    pub(super) fn append_lifecycle_failure_with_severity(
        &self,
        stage: RuntimeLifecycleFailureStage,
        failure: RuntimeLifecycleFailure<'_>,
        links: EventLinksDraft,
        entered_event_id: Option<EventId>,
        primary_severity: Option<EventSeverity>,
    ) -> RuntimeHostResult<()> {
        // Only a run's linear failure detail asks for a refused record's own code
        // (`Self::record_run_failure_detail`); here none is answered so.
        self.append_lifecycle_failure_records(
            stage,
            failure,
            links,
            (
                entered_event_id,
                primary_severity,
                RefusedRecordContent::LedgerFailure,
            ),
        )?
        .map_err(|_| ledger_error(HostLocation::AppendRuntimeLifecycleFailure))
    }

    /// [`Self::append_lifecycle_failure_with_severity`], its records' content refusals answered as
    /// `refused` says (REC-CONTENT, the coordinator's ruling of 12-10, C6; revision W2). `Ok(Err)`
    /// with the check's own code only when `refused` is [`RefusedRecordContent::Refusal`] and the
    /// ledger's content check refused a record's draft for what the record holds
    /// (`crate::events::record_content_refusal`): that record and the ones after it are not
    /// written, and the ones written before it are synchronized and observed as always. `Err` is
    /// every other failure, the Runtime's as before: a draft not made or refused for what is not
    /// its content, a write, and everything after a write (the stdio observations' own fact store
    /// synchronization and the one after these records among them), whatever code it carries.
    fn append_lifecycle_failure_records(
        &self,
        stage: RuntimeLifecycleFailureStage,
        failure: RuntimeLifecycleFailure<'_>,
        links: EventLinksDraft,
        (entered_event_id, primary_severity, refused): (
            Option<EventId>,
            Option<EventSeverity>,
            RefusedRecordContent,
        ),
    ) -> RuntimeHostResult<Result<(), Code>> {
        let decision_id = match &failure {
            RuntimeLifecycleFailure::PolicyAdmission { decision_id, .. } => Some(*decision_id),
            _ => None,
        };
        let host_error = match &failure {
            RuntimeLifecycleFailure::Host(error)
            | RuntimeLifecycleFailure::PolicyAdmission { error, .. } => Some(*error),
            _ => None,
        };
        let failure_stage = host_error
            .and_then(|error| error.lifecycle.failure_stage)
            .unwrap_or_else(|| stage.location().location());
        if let Some(error) = host_error
            && let Some(complete) = &error.lifecycle.complete_failure
        {
            if error.projection().code == RuntimeErrorCode::LedgerFailure {
                return Err(error.clone());
            }
            self.append_lifecycle_failure(
                stage,
                match decision_id {
                    Some(decision_id) => RuntimeLifecycleFailure::PolicyAdmission {
                        error: &complete.primary,
                        decision_id,
                    },
                    None => RuntimeLifecycleFailure::Host(&complete.primary),
                },
                links.clone(),
                entered_event_id,
            )?;
            let reference = complete
                .primary
                .diagnostics()
                .recorded_event()
                .get()
                .copied()
                .or(entered_event_id);
            for (_, secondary) in &complete.secondary {
                self.append_lifecycle_failure(
                    stage,
                    match decision_id {
                        Some(decision_id) => RuntimeLifecycleFailure::PolicyAdmission {
                            error: secondary,
                            decision_id,
                        },
                        None => RuntimeLifecycleFailure::Host(secondary),
                    },
                    links.clone(),
                    reference,
                )?;
            }
            return Ok(Ok(()));
        }
        if let Some(error) = host_error
            && error.diagnostics().recorded_event().get().is_some()
            && error
                .diagnostics()
                .lifecycle_causes()
                .iter()
                .all(|cause| cause.recorded_event.get().is_some())
            && error
                .diagnostics()
                .vendor_stdio()
                .iter()
                .all(|observation| observation.recorded_event.get().is_some())
        {
            return Ok(Ok(()));
        }
        if let Some(error) = host_error
            && error.projection().code == RuntimeErrorCode::LedgerFailure
        {
            return Err(error.clone());
        }
        if let Some(error) = host_error {
            self.append_stdio_close_observations(
                error.diagnostics().vendor_stdio(),
                error.lifecycle.instance_id,
                links.clone(),
            )?;
        }
        // Ledger revision 3 (Workflow #378 A3): the failure is the record's outcome, built from
        // the failing error or from the client's or actingd's own code, with the registered
        // stage; no Runtime text (the former JSON summary, the client's display) is recorded.
        let (origin, outcome, operation, fatal, runtime_code) = match failure {
            RuntimeLifecycleFailure::Host(error)
            | RuntimeLifecycleFailure::PolicyAdmission { error, .. } => (
                "runtime_host",
                error.outcome(),
                error.operation(),
                error.is_fatal(),
                Some(error.projection().code),
            ),
            RuntimeLifecycleFailure::Client {
                code,
                operation,
                fatal,
                runtime_code,
                message: _,
            } => (
                "runtime_client",
                Outcome::new(code).operation(operation),
                operation.as_str(),
                fatal,
                runtime_code,
            ),
            RuntimeLifecycleFailure::Process { code } => (
                "actingd",
                Outcome::relayed(code),
                "actingd_process",
                false,
                None,
            ),
        };
        let outcome = outcome.stage(failure_stage);
        let gate = lock(
            &self.fact_write_gate,
            HostLocation::AppendRuntimeLifecycleFailure,
        )?;
        let mut persisted = Vec::new();
        let mut emit = |cause: Option<&actingcommand_contract::LifecycleCauseDraft>,
                        reference: Option<EventId>|
         -> RuntimeHostResult<Result<EventId, Code>> {
            let lifecycle = actingcommand_contract::RuntimeLifecycleFailureDraft::new(
                self.owner_epoch,
                origin,
                outcome.clone(),
            )
            .with_runtime_code(runtime_code)
            .with_entered_event_id(reference.or_else(|| {
                host_error.and_then(|error| error.diagnostics().prior_recorded_event())
            }))
            .with_instance_id(host_error.and_then(|error| error.lifecycle.instance_id))
            .with_resource_dispositions(if cause.is_none() {
                host_error.and_then(|error| error.diagnostics().resource_dispositions())
            } else {
                None
            })
            .with_primary_detail(host_error.and_then(|error| error.diagnostic_detail().cloned()))
            .with_adb_recovery(
                host_error.and_then(|error| error.diagnostics().adb_recovery().cloned()),
            )
            .with_native_detail(
                host_error.and_then(|error| error.diagnostics().native_detail().cloned()),
            )
            .with_capacity(host_error.and_then(|error| error.lifecycle.capacity.clone()))
            .with_task_timing(host_error.and_then(|error| error.lifecycle.task_timing.clone()))
            .with_raw_os_error(host_error.and_then(|error| error.lifecycle.raw_os_error))
            .with_cleanup_cause(host_error.and_then(|error| error.cleanup_cause().cloned()))
            .with_cause(cause.cloned());
            // The record's severity is its outcome's category (ledger revision 3); this
            // requested severity is kept only as the producer's choice of a non-debug record.
            let cause_fatal = cause.map_or(fatal, |cause| {
                cause.severity() == actingcommand_contract::CleanupCauseSeverity::Fatal
            });
            // REC-CONTENT (C6; revision W2): the record is drafted and checked once, then written.
            // Only a draft the check refuses for its own content is answered with the check's own
            // code, when `refused` says so (`Ok(Err)`, nothing written); every other failure of the
            // draft, and every failure of the write, is the ledger's.
            let draft = match self.draft_under_fact_gate(
                if cause_fatal {
                    EventSeverity::Fatal
                } else {
                    primary_severity
                        .filter(|_| cause.is_none())
                        .unwrap_or(EventSeverity::Error)
                },
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links.clone(),
                (
                    RuntimePayloadDraft::failed_with_lifecycle(
                        if decision_id.is_some() {
                            DiagnosticCode::PolicyRejected
                        } else if runtime_code == Some(RuntimeErrorCode::ProtocolInvalid) {
                            DiagnosticCode::RuntimeProtocolInvalid
                        } else {
                            DiagnosticCode::RuntimeDiagnostic
                        },
                        host_error
                            .and_then(|error| error.lifecycle.installation_effect)
                            .unwrap_or(if decision_id.is_some() {
                                EffectDisposition::NotPerformed
                            } else {
                                EffectDisposition::Indeterminate
                            }),
                        DiagnosticDetailDraft::new(
                            "runtime_lifecycle",
                            failure_stage,
                            origin,
                            operation,
                        ),
                        lifecycle,
                        AuditInput::new(),
                    ),
                    None,
                ),
            ) {
                Ok(draft) => draft,
                Err(error) => {
                    return match (refused, crate::events::record_content_refusal(&error)) {
                        (RefusedRecordContent::Refusal, Some(code)) => Ok(Err(code)),
                        _ => Err(ledger_error(HostLocation::AppendRuntimeLifecycleFailure)),
                    };
                }
            };
            let event = self
                .append_sanitized_under_fact_gate(draft, None)
                .map_err(|_| ledger_error(HostLocation::AppendRuntimeLifecycleFailure))?;
            let id = *event.event_id();
            persisted.push(event);
            Ok(Ok(id))
        };
        // REC-CONTENT (revision W2): the first record whose draft the check refused for its own
        // content (`Refusal` only); no record after it is written.
        let mut refusal = None;
        if let Some(error) = host_error {
            let phase_close = crate::error::spelled(
                error.code(),
                &[
                    actingcommand_execution_kernel::ExecutionKernelCode::InputBackendCloseFailed
                        .code(),
                    actingcommand_execution_kernel::ExecutionKernelCode::CaptureBackendCloseFailed
                        .code(),
                ],
            ) && error.diagnostics().resource_dispositions().is_none()
                && !error.diagnostics().is_resource_close_recording()
                && error.diagnostics().lifecycle_causes().iter().any(|cause| {
                    cause.cause.phase() != actingcommand_contract::LifecycleFailurePhase::Retirement
                });
            if error.diagnostics().recorded_event().get().is_none() && !phase_close {
                // Ledger revision 3: the PPOCR display text (Runtime text) is not recorded, so
                // the failure is one record, not one per 1 KiB part of that text.
                match emit(None, entered_event_id)? {
                    Ok(id) => {
                        let _ = error.diagnostics().recorded_event().set(id);
                    }
                    Err(code) => refusal = Some(code),
                }
            }
            let reference =
                entered_event_id.or_else(|| error.diagnostics().recorded_event().get().copied());
            for cause in error.diagnostics().lifecycle_causes() {
                if refusal.is_some() {
                    break;
                }
                if cause.recorded_event.get().is_none() {
                    match emit(Some(&cause.cause), reference)? {
                        Ok(id) => {
                            let _ = cause.recorded_event.set(id);
                        }
                        Err(code) => refusal = Some(code),
                    }
                }
            }
            if phase_close
                && let Some(id) = error
                    .diagnostics()
                    .lifecycle_causes()
                    .first()
                    .and_then(|cause| cause.recorded_event.get())
            {
                let _ = error.diagnostics().recorded_event().set(*id);
            }
        } else if let Err(code) = emit(None, entered_event_id)? {
            // A client's or actingd's failure: one record of its code. Ledger revision 3 does
            // not record the client's display (Runtime text).
            refusal = Some(code);
        }
        if !persisted.is_empty() {
            // REC-CONTENT (revision W2), tests only: the fact store's synchronization after a
            // run's linear failure detail was written fails as a refusal of the content check
            // would answer, its code and operation the check's
            // (`RuntimeHost::fail_next_run_failure_detail_sync_for_test`).
            #[cfg(test)]
            if refused == RefusedRecordContent::Refusal
                && self
                    .run_failure_detail_sync_failure_for_test
                    .swap(false, Ordering::AcqRel)
            {
                return Err(RuntimeHostError::fatal(
                    actingcommand_contract::codes::SanitizationCode::InvalidLifecycleNativeDetail
                        .code(),
                    crate::events::SANITIZE_RUNTIME_EVENT,
                    RuntimeErrorCode::LedgerFailure,
                ));
            }
            self.synchronize_fact_store_under_gate()?;
        }
        drop(gate);
        for event in persisted {
            self.observe_pipeline_event(&event)?;
        }
        Ok(match refusal {
            Some(code) => Err(code),
            None => Ok(()),
        })
    }

    pub(super) fn record_lifecycle_result(
        &self,
        stage: RuntimeLifecycleFailureStage,
        slot: &mut Option<RuntimeHostError>,
        result: RuntimeHostResult<()>,
    ) {
        if let Err(error) = result {
            let error = error.with_failure_stage(stage.location());
            // Workflow #383 AO-1: a ledger failure is not recorded in the ledger; no latch refuses
            // the later appends (a write the ledger gave up on stops the Runtime by its dump).
            let writer_failed = slot.as_ref().is_some_and(|failure| {
                failure.projection().code == RuntimeErrorCode::LedgerFailure
            }) || error.projection().code == RuntimeErrorCode::LedgerFailure;
            if !writer_failed
                && let Err(append_error) = self.append_lifecycle_failure(
                    stage,
                    RuntimeLifecycleFailure::Host(&error),
                    EventLinksDraft::default(),
                    None,
                )
            {
                let complete = error.with_complete_failure(
                    crate::error::RuntimeFailureRelation::LifecycleRecord,
                    append_error.with_failure_stage(stage.location()),
                );
                record_failure(slot, Err(complete));
                return;
            }
            record_failure(slot, Err(error));
        }
    }

    pub(super) fn record_required_failure(
        &self,
        error: &RuntimeHostError,
        outcome: &PersistedEvent,
        links: EventLinksDraft,
    ) -> RuntimeHostResult<()> {
        self.record_required_failure_with_severity(error, outcome, links, None)
    }

    /// `record_required_failure` whose lifecycle record, when one is written for a non-fatal
    /// error, takes `severity` instead of `Error` (Workflow #336 L2c: a `linear_steps` task
    /// failure's record takes the severity of the task terminal it names).
    pub(super) fn record_required_failure_with_severity(
        &self,
        error: &RuntimeHostError,
        outcome: &PersistedEvent,
        links: EventLinksDraft,
        severity: Option<EventSeverity>,
    ) -> RuntimeHostResult<()> {
        self.record_required_failure_records(
            error,
            outcome,
            links,
            (severity, RefusedRecordContent::LedgerFailure),
        )?
        .map_err(|_| ledger_error(HostLocation::AppendRuntimeLifecycleFailure))
    }

    /// REC-CONTENT (the coordinator's ruling of 12-10, C6; revision W2):
    /// [`Self::record_required_failure_with_severity`] of a run's linear failure, whose record
    /// carries the kernel's detail after the run's terminal was written. Two outcomes, apart by
    /// type: `Ok(Err(code))` when the ledger's content check refused the record's draft for what it
    /// holds (`crate::events::record_content_refusal`, `code` its own; the detail is cleaned where
    /// it is made since NATIVE-DETAIL, so a control character or a word of a secret in it has the
    /// draft refused no more: what is left to is a detail read back and an empty one), nothing of
    /// it written, so the run can drop it; `Err` for every other failure, the Runtime's as before,
    /// a failure after the record was written (the fact store's synchronization) among them,
    /// whatever its code.
    pub(super) fn record_run_failure_detail(
        &self,
        error: &RuntimeHostError,
        outcome: &PersistedEvent,
        links: EventLinksDraft,
        severity: Option<EventSeverity>,
    ) -> RuntimeHostResult<Result<(), Code>> {
        self.record_required_failure_records(
            error,
            outcome,
            links,
            (severity, RefusedRecordContent::Refusal),
        )
    }

    fn record_required_failure_records(
        &self,
        error: &RuntimeHostError,
        outcome: &PersistedEvent,
        links: EventLinksDraft,
        (severity, refused): (Option<EventSeverity>, RefusedRecordContent),
    ) -> RuntimeHostResult<Result<(), Code>> {
        // These original failure builders copy this error's primary and cleanup
        // details into their outcome. Extra native details still need lifecycle facts.
        let (primary_detail_recorded, cleanup_cause_recorded) = match outcome.payload() {
            EventPayload::Capture(CapturePayload::Failed(payload))
            | EventPayload::Input(InputPayload::Failed(payload)) => (
                payload.detail().is_some(),
                // Ledger revision 3: a recorded cleanup cause is the outcome's `cleanup` link.
                payload.outcome().causes().iter().any(|link| {
                    *link.relation() == actingcommand_contract::outcome::CauseRelation::Cleanup
                }),
            ),
            _ => (false, false),
        };
        // Ledger revision 3: the earlier record carries this error's outcome when its own
        // outcome has the error's code with every value and every link of it: a capture or
        // input failure built from `record_outcome()`, a `runtime.failed` diagnostic of it, a
        // policy rejection. A record of another code (a diagnostic code alone) does not, so an
        // error whose outcome carries a `caused_by` link or values gets its lifecycle record.
        let error_outcome = error.outcome();
        let outcome_recorded = outcome.payload().outcome().is_some_and(|recorded| {
            recorded.code() == error_outcome.code()
                && error_outcome
                    .values()
                    .iter()
                    .all(|(key, value)| recorded.value(key) == Some(value))
                && error_outcome
                    .causes()
                    .iter()
                    .all(|link| recorded.causes().contains(link))
        });
        // Ledger revision 3: the device message of a failure without a fixed summary was the
        // primary detail's message before; the failure's outcome now carries it as a foreign
        // link, so like the detail it needs no lifecycle fact of its own.
        let native_detail_recorded = error.diagnostics().native_detail().is_none()
            || (primary_detail_recorded && error.diagnostics().native_detail_is_device_message());
        if native_detail_recorded
            && (outcome_recorded
                || (error.lifecycle.caused_by.is_none() && !error.has_outcome_values()))
            && error.lifecycle.capacity.is_none()
            && (error.diagnostic_detail().is_none() || primary_detail_recorded)
            && (error.cleanup_cause().is_none() || cleanup_cause_recorded)
            && error.lifecycle.raw_os_error.is_none()
            && error.diagnostics().adb_recovery().is_none()
            && error.lifecycle.complete_failure.is_none()
            && error.lifecycle.ppocr_message.is_none()
        {
            // This marks only the primary outcome. append_lifecycle_failure still
            // records every cause and stdio observation with its own identity.
            let _ = error
                .diagnostics()
                .recorded_event()
                .set(*outcome.event_id());
        }
        self.append_lifecycle_failure_records(
            RuntimeLifecycleFailureStage::OperationCleanup,
            RuntimeLifecycleFailure::Host(error),
            links,
            (Some(*outcome.event_id()), severity, refused),
        )
    }

    pub(super) fn append_connection_failure(
        &self,
        context: &ConnectionFailureContext,
        stage: ConnectionFailureStage,
        error: &RuntimeHostError,
    ) -> RuntimeHostResult<()> {
        if error.diagnostics().recorded_event().get().is_some()
            || error.projection().code == RuntimeErrorCode::LedgerFailure
        {
            return self.append_lifecycle_failure(
                RuntimeLifecycleFailureStage::ConnectionCleanup,
                RuntimeLifecycleFailure::Host(error),
                context.links.clone(),
                None,
            );
        }
        let diagnostic = if error.projection().code == RuntimeErrorCode::ProtocolInvalid {
            DiagnosticCode::RuntimeProtocolInvalid
        } else {
            DiagnosticCode::RuntimeDiagnostic
        };
        self.append_event_raw(
            if error.is_fatal() {
                EventSeverity::Fatal
            } else {
                EventSeverity::Error
            },
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            context.links.clone(),
            // Ledger revision 3: the failure is the record's outcome; the former `key=value`
            // summary and the connection's timing observation (Runtime text) are not recorded.
            RuntimePayloadDraft::failed(
                diagnostic,
                stage.effect(),
                error.record_outcome(),
                DiagnosticDetailDraft::new(
                    "runtime_connection",
                    stage.location(),
                    "local_ipc",
                    error.operation(),
                ),
                AuditInput::new(),
            ),
        )
        .map_err(|_| ledger_error(HostLocation::AppendRuntimeConnectionFailure))
        .and_then(|event| self.record_required_failure(error, &event, context.links.clone()))
    }
}

/// The start's own record: `runtime.started`, or `runtime.takeover` when the Runtime before it never
/// closed; since 0.12.205 answered, for the wake of a start (`agent_wake/anomalies.rs`).
pub(super) fn append_runtime_start_event(
    ledger: &GlobalLedger,
    events: &RuntimeEvents,
    state_root: &Path,
    takeover: bool,
    device_diagnostic_mode: actingcommand_contract::DeviceDiagnosticMode,
) -> RuntimeHostResult<PersistedEvent> {
    let payload = RuntimePayloadDraft::start_with_device_diagnostics(
        takeover,
        device_diagnostic_mode,
        audit_path(state_root),
    );
    let draft = events.draft(
        EventSeverity::Info,
        EventSource::Runtime,
        OriginModule::Runtime,
        EventActor::Runtime,
        EventLinksDraft::default(),
        payload,
    )?;
    let draft = events.sanitize(draft)?;
    ledger
        .append(draft)
        .map_err(|_| ledger_error(HostLocation::AppendRuntimeStart))
}

/// The `runtime.instance_bound` payload of one registered instance: a pending discovery
/// binding carries the discovered facts without host and port. Workflow #398 RD-1b (model-398
/// v1.1 §3.4): an instance addressed by its serial records no host and port, and a handset
/// records its device, whose serial the sanitization keeps only as its fingerprint.
pub(super) fn instance_bound_payload(instance: &RegisteredInstance) -> RuntimePayloadDraft {
    let endpoint = instance.bound_adb_endpoint();
    let discovered = instance
        .adb_endpoint
        .as_ref()
        .and_then(ResolvedInstanceEndpoint::discovered_binding);
    let serial_configured = endpoint.is_some_and(ResolvedAdbEndpoint::serial_configured);
    let target = endpoint.filter(|_| !serial_configured);
    // Workflow #479 F-2: a bound iOS handset records its device key as the fingerprint as it is
    // (one under the installation's own secret already); its record has the shape of an Android
    // handset's.
    let device = endpoint
        .and_then(ResolvedAdbEndpoint::handset)
        .map(
            |handset| match (handset.binding(), handset.keyed_binding()) {
                (Some(binding), _) => actingcommand_contract::InstanceDeviceBindingDraft::handset(
                    binding.serial().adb_arg(),
                    binding.bound_at_unix_ms(),
                    binding.bound_via(),
                ),
                (None, Some(keyed)) => {
                    actingcommand_contract::InstanceDeviceBindingDraft::keyed_handset(
                        keyed.device_key().clone(),
                        keyed.bound_at_unix_ms(),
                        keyed.bound_via(),
                    )
                }
                (None, None) => {
                    actingcommand_contract::InstanceDeviceBindingDraft::unbound_handset()
                }
            },
        );
    RuntimePayloadDraft::instance_bound(
        instance.instance_alias.clone(),
        instance.provenance,
        target.map(|endpoint| endpoint.host().to_owned()),
        target.map(ResolvedAdbEndpoint::port),
        serial_configured,
        if discovered.is_some() {
            InstanceBindingSource::Discovered
        } else {
            InstanceBindingSource::Explicit
        },
        discovered.map(DiscoveredInstanceBinding::instance_index),
        discovered.map(|binding| binding.instance_name().to_owned()),
        discovered.map(|binding| binding.provider_version().to_owned()),
        device,
        AuditInput::new(),
    )
}

/// Records one `runtime.instance_bound` fact per registered instance, in instance_id order. Since
/// 0.12.200 none for an instance whose emulator the start did not resolve: it is bound to nothing,
/// and its record is `runtime.failed` ([`HostShared::record_unresolved_emulator`]).
pub(super) fn append_instance_binding_events(
    ledger: &GlobalLedger,
    events: &RuntimeEvents,
    instances: &BTreeMap<InstanceId, RegisteredInstance>,
) -> RuntimeHostResult<()> {
    for instance in instances
        .values()
        .filter(|instance| instance.unresolved_emulator().is_none())
    {
        append_instance_binding_event(ledger, events, instance)?;
    }
    Ok(())
}

/// The start's `runtime.instance_bound` of one registered instance (Workflow #513 B1-1b: the
/// start's step for one instance, which an instance added while the Runtime runs records too).
pub(super) fn append_instance_binding_event(
    ledger: &GlobalLedger,
    events: &RuntimeEvents,
    instance: &RegisteredInstance,
) -> RuntimeHostResult<()> {
    let draft = instance_binding_draft(events, instance)?;
    ledger
        .append(draft)
        .map(|_| ())
        .map_err(|_| ledger_error(HostLocation::AppendRuntimeInstanceBound))
}

/// The `runtime.instance_bound` of one registered instance as [`append_instance_binding_event`]
/// appends it: drafted and sanitized as the ledger takes it. Workflow #513 B1-1b: an apply drafts
/// it before it records anything, so a payload the ledger would refuse (an alias, a discovered
/// name or version out of bounds) refuses the apply instead; a refused payload is a sanitization
/// failure (`crate::events::is_sanitization_failure`).
pub(super) fn instance_binding_draft(
    events: &RuntimeEvents,
    instance: &RegisteredInstance,
) -> RuntimeHostResult<actingcommand_contract::SanitizedEventDraft> {
    let links = events.system_links()?.with_instance_id(
        events
            .issuer()
            .issue_registered_instance(instance.instance_id),
    );
    let draft = events.draft(
        EventSeverity::Info,
        EventSource::Runtime,
        OriginModule::Runtime,
        EventActor::Runtime,
        links,
        instance_bound_payload(instance),
    )?;
    events.sanitize(draft)
}

/// REC-CONTENT (the coordinator's ruling of 12-10, C6): how a lifecycle failure record whose draft
/// the ledger's content check refused for its own content is answered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RefusedRecordContent {
    /// As the ledger's failure (`ledger_failure`), as every other failure of the record's write.
    LedgerFailure,
    /// With the check's own code (`crate::events::record_content_refusal`), apart from every
    /// failure of the Runtime by its type (revision W2), so the caller can drop the record: a
    /// run's linear failure detail (`HostShared::record_run_failure_detail`).
    Refusal,
}

pub(super) fn record_failure(slot: &mut Option<RuntimeHostError>, result: RuntimeHostResult<()>) {
    if let Err(error) = result {
        *slot = Some(match slot.take() {
            Some(prior) => prior.with_complete_failure(
                crate::error::RuntimeFailureRelation::LifecycleRecord,
                error,
            ),
            None => error,
        });
    }
}
