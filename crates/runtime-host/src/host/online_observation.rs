// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::outcome::Location;
use actingcommand_contract::page_projection::{FrameIdentity, FrameKind};
use actingcommand_contract::{
    ContainedObservationEvidence, ContainedObservationRequest, ContainedPageObservation,
    MAX_OBSERVATION_ARTIFACT_BYTES, ONLINE_OBSERVATION_SCHEMA, PageObservationStatus,
};
use actingcommand_execution_kernel::{
    ExecutionKernelLocation, ObservationFrameSource, ObservationSeriesError,
    OnlineObservationError, PreparedPageObservation,
};

/// #411 Lab L5b: the further page transactions of an `observe`'s candidate layout series, each a
/// keyless transaction of the package's frame plan ([`HostShared::capture_readonly_transaction`]),
/// the layout's interval waited on the Runtime clock with no lock held. It keeps the sequence
/// of its last capture's terminal for the input check over the whole observation.
struct SeriesTransactions<'a, 'r> {
    host: &'a HostShared,
    request: &'a ValidatedRuntimeRequest<'r>,
    instance_alias: &'a str,
    instance_id: InstanceId,
    plan: actingcommand_contract::ObservationFramePlan,
    last_sequence: Option<u64>,
}

impl ObservationFrameSource for SeriesTransactions<'_, '_> {
    type Error = RequestFailure;

    fn capture(&mut self) -> Result<Vec<Vec<u8>>, RequestFailure> {
        let (samples, current) = self.host.capture_readonly_transaction(
            self.request,
            self.instance_alias,
            self.instance_id,
            self.plan,
        )?;
        self.last_sequence = Some(current.terminal.sequence());
        samples
            .iter()
            .chain(std::iter::once(&current))
            .map(|captured| {
                read_projected_verified(self.host.artifacts.root(), captured.observation.artifact())
                    .map_err(observation_artifact_failure)
            })
            .collect()
    }

    fn pause(&mut self, ms: u64) {
        self.host.kernel_pause(Duration::from_millis(ms));
    }
}

impl HostShared {
    pub(super) fn capture_material_failure(
        &self,
        error: ArtifactStoreError,
        links: EventLinksDraft,
    ) -> RequestFailure {
        let runtime = RuntimeHostError::artifact(error.clone());
        // Capture has already returned. Failure to retain its material does not
        // make the capture unperformed or create a successful FrameDecoded result.
        let recorded = self
            .append_event_raw(
                if runtime.is_fatal() {
                    EventSeverity::Error
                } else {
                    EventSeverity::Warning
                },
                EventSource::Runtime,
                OriginModule::Capture,
                EventActor::Runtime,
                links.clone(),
                CapturePayloadDraft::failed(
                    EventAction::CaptureObserve,
                    DiagnosticCode::RuntimeDiagnostic,
                    EffectDisposition::Performed,
                    AuditInput::new(),
                ),
            )
            .and_then(|event| {
                self.record_required_failure(&runtime, &event, links)?;
                Ok(event)
            });
        match recorded {
            Ok(event) => {
                let mut failure = observation_artifact_failure(error);
                failure.terminal = Some(terminal(&event));
                failure
            }
            Err(writer) => RequestFailure::poison_without_terminal(
                runtime.with_related_failure("capture_failure_record", &writer),
            ),
        }
    }

    pub(super) fn record_frame_pressure_failures(
        &self,
        pipeline: &CapturePipeline,
        failures: &[actingcommand_artifact_store::FramePersistenceFailure],
    ) -> Result<(), RequestFailure> {
        for failure in failures {
            // Prepared-byte refusal already has its exact ArtifactStoreFailed record.
            if failure.error.capacity().is_some() {
                continue;
            }
            let context = pipeline.frame_context(failure.frame_index).ok_or_else(|| {
                observation_integrity_failure(HostCode::ObservationFrameContextMissing)
            })?;
            let runtime = RuntimeHostError::artifact(failure.error.clone());
            self.append_lifecycle_failure(
                RuntimeLifecycleFailureStage::OperationCleanup,
                RuntimeLifecycleFailure::Host(&runtime),
                context.event_links().clone(),
                None,
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        }
        Ok(())
    }

    pub(super) fn observe_contained_page(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        input: &ContainedObservationRequest,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        self.append_request_lifecycle(
            original,
            request,
            resolved.instance_id(),
            EventAction::RuntimeReadonlyObserve,
            None,
        )?;
        // Admission does not open a capture backend or request an input lease.
        let (mut prepared, by_frame) = (|| {
            let path = Path::new(input.package_path());
            if !path.is_absolute() {
                return Err(observation_admission_error(
                    HostCode::ObservationPathNotAbsolute,
                    HostLocation::OpenObservationPackage,
                    "absolute package path required",
                ));
            }
            // Workflow #336 PKG-S1/PKG-S4: the path chooses the loader; the request names its
            // package by its path only.
            let deadline = Instant::now()
                .checked_add(Duration::from_millis(
                    ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS,
                ))
                .ok_or_else(|| {
                    observation_admission_error(
                        HostCode::ObservationPackageDeadlineOverflow,
                        ContractLocation::AdmitContainedObservation,
                        "admission deadline overflow",
                    )
                })?;
            // #479 TPL-ALLOW: the instance's template allowance, as its runs judge; Workflow #392
            // DA-V: and its template variants, as its runs read its templates.
            let templates = self.instance_templates(instance_alias)?;
            let observer = PreparedPageObservation::load_path(
                instance_alias,
                path,
                input.targets(),
                self.execution()?.vision_provider(),
                deadline,
            )
            .map(|observer| templates.observation(observer))
            .map_err(observation_kernel_error)?;
            // Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): the display
            // layout rule a run of the instance maps its frames under, settled now as a run's
            // preparation settles it, and nothing recorded (fix round 1: with the safe insets a
            // run's frames of the instance take under it; Workflow #522 S5: or, for an instance that
            // declares a device model, the insets of the frame it captures, below; section 15: or,
            // for one whose rule is `calibrated`, the factor stored for that frame's shape).
            let display = self.lab_display_layout(
                instance_alias,
                (observer.game(), observer.server()),
                observer.base(),
                deadline,
            )?;
            Ok((
                observer.with_display_layout(display.layout, display.safe_insets),
                display.by_frame,
            ))
        })()
        .map_err(|error| {
            self.observation_failure(
                error,
                request.event_links(Some(resolved.instance_id()), None, None),
                RuntimeReceiptState::Denied,
            )
        })?;
        self.require_bound_endpoint(
            &resolved,
            self.events
                .request_links(request, Some(resolved.instance_id()), None, None),
            EventAction::RuntimeReadonlyObserve,
        )?;
        self.append_scheduler_admitted(request, &resolved, None)?;
        // #411 Lab L5: the frames the package's target consensus needs, as one transaction.
        let (samples, completed) = self.capture_readonly_transaction(
            request,
            instance_alias,
            resolved.instance_id(),
            prepared.frame_plan(),
        )?;
        if let Some(first) = samples.first() {
            self.check_observation_sample_inputs(
                request,
                resolved.instance_id(),
                first.requested_sequence,
                completed.terminal.sequence(),
            )?;
        }
        let mut pngs = Vec::with_capacity(samples.len() + 1);
        for captured in samples.iter().chain(std::iter::once(&completed)) {
            pngs.push(
                read_projected_verified(self.artifacts.root(), captured.observation.artifact())
                    .map_err(observation_artifact_failure)?,
            );
        }
        let frames = pngs.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let recognition_id = self.events.issuer().mint_recognition_id().map_err(|_| {
            observation_integrity_failure(HostCode::ObservationRecognitionIdIssueFailed)
        })?;
        let links = completed.links.with_recognition_id(recognition_id);
        self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Recognition,
            EventActor::Runtime,
            links.clone(),
            RecognitionPayloadDraft::requested(EventAction::RecognitionObserve, AuditInput::new()),
        )?;
        // Workflow #522 S5 (`contracts/display-adapter.md` sections 9.3 and 11): an instance that
        // declares a device model under a rule on the safe area reads the observation under the
        // insets its declaration gives the observation's frame, by the display and the rotation
        // its capture recorded, as a run's frame takes them; the declaration's refusal of the frame
        // refuses the observation with the run's code for it. Section 15: an instance whose rule is
        // `calibrated` reads it under the factor stored for that frame's shape, and one without a
        // stored factor is refused `calibration_missing`.
        let framed = self
            .lab_frame_rule(
                resolved.instance_id(),
                &by_frame,
                prepared.display_layout(),
                (
                    completed.observation.width(),
                    completed.observation.height(),
                ),
                &completed.producer_geometry,
            )?
            .map_err(|refused| {
                self.observation_failure(refused, links.clone(), RuntimeReceiptState::Failed)
            })?;
        if let Some(rule) = framed {
            prepared.set_display_layout(rule.layout, rule.safe_insets);
        }
        // #411 Lab L5b: the page's candidate layouts that need more frames take their series.
        let mut series = SeriesTransactions {
            host: self,
            request,
            instance_alias,
            instance_id: resolved.instance_id(),
            plan: prepared.frame_plan(),
            last_sequence: None,
        };
        let evaluated = match prepared.evaluate_with_series(
            &frames,
            FrameIdentity {
                kind: FrameKind::Artifact,
                sha256: completed
                    .observation
                    .artifact()
                    .sha256
                    .strip_prefix("sha256:")
                    .ok_or_else(|| {
                        observation_integrity_failure(HostCode::ObservationFrameHashInvalid)
                    })?
                    .to_string(),
                width: completed.observation.width(),
                height: completed.observation.height(),
            },
            &mut series,
        ) {
            Ok(value) => Ok(value),
            Err(ObservationSeriesError::Observation(error)) => Err(error),
            // The capture recorded its own failure and terminal; the reports of what was
            // evaluated before it are archived with it.
            Err(ObservationSeriesError::Source {
                error,
                ppocr_diagnostics,
            }) => {
                return Err(self.series_capture_failure(
                    error,
                    &ppocr_diagnostics,
                    links,
                    completed.artifact_links,
                ));
            }
        };
        let last_sequence = series.last_sequence;
        let evaluated = self.archive_online_ppocr_result(
            evaluated,
            links.clone(),
            completed.artifact_links.clone(),
            "online_page",
        )?;
        // #411 Lab L5b: the input check covers the whole observation, from its first capture to
        // the last capture of its series.
        if let Some(last_sequence) = last_sequence {
            self.check_observation_sample_inputs(
                request,
                resolved.instance_id(),
                samples
                    .first()
                    .map_or(completed.requested_sequence, |first| {
                        first.requested_sequence
                    }),
                last_sequence,
            )?;
        }
        let evidence = ContainedObservationEvidence {
            schema_version: ONLINE_OBSERVATION_SCHEMA.to_string(),
            request_id: original.request_id(),
            correlation_id: request.correlation_id(),
            instance_id: resolved.instance_id(),
            package_label: prepared.package_label(),
            frame: completed.observation,
            rgb8_sha256: evaluated.rgb8_sha256,
            status: evaluated.status,
            projection: evaluated.projection,
            facts: evaluated.facts,
            private_facts: evaluated.private_facts,
        };
        let bytes = serde_json::to_vec(&evidence).map_err(|_| {
            observation_integrity_failure(HostCode::ObservationEvidenceEncodeFailed)
        })?;
        if bytes.len() > MAX_OBSERVATION_ARTIFACT_BYTES {
            return Err(observation_integrity_failure(
                HostCode::ObservationEvidenceLimitExceeded,
            ));
        }
        let (artifact, verified) =
            self.persist_observation_artifact(&bytes, completed.artifact_links, links.clone())?;
        let recognized = evidence.status == PageObservationStatus::Recognized;
        let incomplete = matches!(
            evidence.status,
            PageObservationStatus::Partial | PageObservationStatus::Conflict
        );
        let payload = if incomplete {
            RecognitionPayloadDraft::failed(
                EventAction::RecognitionObserve,
                DiagnosticCode::RecognitionFailed,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
        } else {
            RecognitionPayloadDraft::completed(
                EventAction::RecognitionObserve,
                EffectDisposition::Performed,
                evidence.frame.width(),
                evidence.frame.height(),
                if recognized {
                    RecognitionVerdict::PageMatched
                } else {
                    RecognitionVerdict::PageUnmatched
                },
                AuditInput::new(),
            )
        };
        let final_event = self.append_event(
            if incomplete {
                EventSeverity::Error
            } else {
                EventSeverity::Info
            },
            EventSource::Runtime,
            OriginModule::Recognition,
            EventActor::Runtime,
            links,
            payload,
        )?;
        let observation = ContainedPageObservation {
            instance_id: evidence.instance_id,
            package_label: evidence.package_label,
            frame: evidence.frame,
            status: evidence.status,
            projection: evidence.projection,
            facts: evidence.facts,
            artifact,
            projection_sequence: verified.sequence(),
            projection_event_id: *verified.event_id(),
        };
        observation
            .validate()
            .map_err(|_| observation_integrity_failure(HostCode::ObservationResultInvalid))?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Observed,
            terminal: Some(terminal(&final_event)),
            result: RuntimeResult::ContainedPageObserved {
                observation: Box::new(observation),
            },
            failure_outcome: None,
        })
    }

    /// #411 Lab L5b: a capture of an `observe`'s candidate layout series failed and recorded its
    /// own failure and terminal; the PP-OCR reports of the observation's evaluations before it
    /// are archived, and a failure to archive them is chained to the capture's.
    fn series_capture_failure(
        &self,
        mut failure: RequestFailure,
        reports: &actingcommand_contract::PpocrDiagnostics,
        links: EventLinksDraft,
        artifact_links: ArtifactLinksDraft,
    ) -> RequestFailure {
        if reports.is_empty() {
            return failure;
        }
        if let Err(archive) = self.archive_ppocr_diagnostics(
            reports,
            super::ppocr_diagnostic::PpocrArchiveContext {
                links,
                artifact_links,
                phase: "online_page",
                target: None,
                saved_source: None,
                drain: true,
            },
        ) {
            failure.error = Box::new((*failure.error).with_complete_failure(
                crate::error::RuntimeFailureRelation::DiagnosticArchive,
                archive,
            ));
            failure.poison_runtime |= failure.error.is_fatal();
        }
        failure
    }

    /// #411 Lab L5: a keyless observation transaction holds no lease, so it cannot keep inputs
    /// away. One native query asks whether an input reached the instance between the first
    /// capture's request and the current frame; when one did, the frames are not one screen and
    /// the observation fails with `observation_samples_interrupted` before anything is
    /// recognised.
    fn check_observation_sample_inputs(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: InstanceId,
        from_sequence: u64,
        to_sequence: u64,
    ) -> Result<(), RequestFailure> {
        let inputs = self
            .ledger
            .query_page(
                EventQuery {
                    event_type: Some(EventType::InputIntent),
                    instance_id: Some(instance_id),
                    from_sequence: Some(from_sequence),
                    to_sequence: Some(to_sequence),
                    ..EventQuery::default()
                },
                0,
                u64::MAX,
                1,
            )
            .map_err(|error| {
                request_failure(
                    ledger_read_error(&error, HostLocation::CheckObservationSampleInputs)
                        .with_native_detail(error.to_string()),
                )
            })?;
        if inputs.is_empty() {
            return Ok(());
        }
        Err(self.observation_failure(
            RuntimeHostError::request(
                HostCode::ObservationSamplesInterrupted,
                HostLocation::CheckObservationSampleInputs,
                RuntimeErrorCode::RecognitionFailed,
            ),
            request.event_links(Some(instance_id), None, None),
            RuntimeReceiptState::Failed,
        ))
    }

    pub(super) fn persist_observation_artifact(
        &self,
        bytes: &[u8],
        artifact_links: ArtifactLinksDraft,
        links: EventLinksDraft,
    ) -> Result<(ProjectedArtifactReference, PersistedEvent), RequestFailure> {
        if bytes.len() > MAX_OBSERVATION_ARTIFACT_BYTES {
            return Err(observation_integrity_failure(
                HostCode::ObservationEvidenceLimitExceeded,
            ));
        }
        let mut sink = ObservationArtifactSink {
            ledger: &self.ledger,
            events: &self.events,
            verified: None,
            frame_retention: None,
        };
        let artifact = self
            .artifacts
            .put(
                ArtifactWriteRequest::new(
                    ArtifactKind::DiagnosticJson,
                    bytes,
                    ArtifactWriteContext::new(
                        artifact_links,
                        links,
                        unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
                    ),
                    ArtifactIssuePolicy::new(
                        ArtifactProducer::CapturePipeline,
                        RetentionClass::DebugFull,
                        ArtifactRedactionState::Pending,
                    ),
                ),
                &mut sink,
            )
            .map_err(observation_artifact_failure)?;
        let verified = sink.verified.ok_or_else(|| {
            observation_integrity_failure(HostCode::ObservationVerifiedEventMissing)
        })?;
        if verified.artifacts() != [artifact.reference().clone()] {
            return Err(observation_integrity_failure(
                HostCode::ObservationVerifiedArtifactMismatch,
            ));
        }
        Ok((artifact.reference().project(true), verified))
    }

    pub(super) fn observation_failure(
        &self,
        error: RuntimeHostError,
        links: EventLinksDraft,
        state: RuntimeReceiptState,
    ) -> RequestFailure {
        let ppocr = error.has_ppocr_diagnostics();
        if ppocr && error.projection().code == RuntimeErrorCode::LedgerFailure {
            return RequestFailure::poison_without_terminal(error);
        }
        let event = self.append_event(
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                error.record_outcome(),
                DiagnosticDetailDraft::new(
                    "contained_observation",
                    HostLocation::ObservationFailed,
                    "contained_package",
                    error.operation(),
                ),
                AuditInput::new(),
            ),
        );
        match event {
            Ok(event) => match self.record_required_failure(&error, &event, links) {
                Ok(()) if ppocr && error.is_fatal() => {
                    RequestFailure::poison(error, Some(terminal(&event)))
                }
                Ok(()) => RequestFailure::request(error, state, Some(terminal(&event))),
                Err(writer) if ppocr => {
                    RequestFailure::poison_without_terminal(error.with_complete_failure(
                        crate::error::RuntimeFailureRelation::LifecycleRecord,
                        writer,
                    ))
                }
                Err(error) => RequestFailure::poison_without_terminal(error),
            },
            Err(failure) if ppocr => {
                RequestFailure::poison_without_terminal(error.with_complete_failure(
                    crate::error::RuntimeFailureRelation::LifecycleRecord,
                    *failure.error,
                ))
            }
            Err(failure) => failure,
        }
    }
}

pub(super) fn observation_admission_error(
    code: impl Into<Code>,
    stage: impl Into<Location>,
    cause: impl ToString,
) -> RuntimeHostError {
    RuntimeHostError::request(code, stage, RuntimeErrorCode::InvalidRequest)
        .with_native_detail(cause.to_string())
}
pub(super) fn observation_kernel_error(error: OnlineObservationError) -> RuntimeHostError {
    let relayed = RuntimeHostError::request(
        error.code(),
        error.stage(),
        if error.stage() == ContractLocation::AdmitContainedObservation.location()
            || error.stage() == ExecutionKernelLocation::LoadObservationResources.location()
        {
            RuntimeErrorCode::InvalidRequest
        } else {
            RuntimeErrorCode::RecognitionFailed
        },
    )
    .with_native_detail(error.cause().to_string());
    // Workflow #392 DA-5ab: a frame the display map refuses answers the run's code for it with
    // the values that code carries (`display_map_unresolved`: `display_problem`, `stage`, the
    // frame's and the base's sizes).
    match error.values() {
        Some(values) => {
            let values = values.clone().operation(error.stage());
            relayed.with_outcome_values(|_| values)
        }
        None => relayed,
    }
}
pub(super) fn observation_integrity_failure(code: impl Into<Code>) -> RequestFailure {
    RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
        code,
        HostLocation::PersistContainedPageObservation,
        RuntimeErrorCode::RuntimeHalted,
    ))
}
pub(super) fn observation_artifact_failure(error: ArtifactStoreError) -> RequestFailure {
    let error = RuntimeHostError::artifact(error);
    if error.is_fatal() {
        return RequestFailure::poison_without_terminal(error);
    }
    let evidence = TaskFailureEvidence {
        outcome: error.outcome(),
        severe: false,
    };
    let mut failure = RequestFailure::request(error, RuntimeReceiptState::Failed, None);
    failure.task_failure = Some(evidence);
    failure
}

/// This request retains the sequence returned by its own native append.
pub(super) struct ObservationArtifactSink<'a> {
    pub(super) ledger: &'a GlobalLedger,
    pub(super) events: &'a RuntimeEvents,
    pub(super) verified: Option<PersistedEvent>,
    pub(super) frame_retention: Option<(
        actingcommand_contract::OwnerEpoch,
        actingcommand_contract::ArtifactPinReason,
    )>,
}
impl ObservationArtifactSink<'_> {
    pub(super) fn publish_frame(
        &mut self,
        store: &actingcommand_artifact_store::ArtifactStore,
        request: actingcommand_artifact_store::ArtifactWriteRequest<'_>,
        expected_frame: Option<actingcommand_contract::FrameId>,
    ) -> ArtifactStoreResult<actingcommand_artifact_store::StoredArtifact> {
        let frame_id = request.context().event_links().frame_id().copied();
        if frame_id.is_none() {
            return Err(ArtifactStoreError::fatal(
                HostCode::ObservationFrameIdentityMissing.as_str(),
                "publish_capture_frame",
                "frame publication requires its original frame identity",
            ));
        }
        if frame_id == expected_frame && self.verified.is_some() {
            return Err(ArtifactStoreError::fatal(
                "observation_duplicate_verified_event",
                "publish_capture_frame",
                "the current frame has already been published",
            ));
        }
        let mut frame_sink = ObservationArtifactSink {
            ledger: self.ledger,
            events: self.events,
            verified: None,
            frame_retention: self.frame_retention,
        };
        let artifact = store.put(request, &mut frame_sink)?;
        let verified = frame_sink.verified.ok_or_else(|| {
            ArtifactStoreError::fatal(
                HostCode::ObservationVerifiedEventMissing.as_str(),
                "publish_capture_frame",
                "successful frame publication has no verified Ledger receipt",
            )
        })?;
        if frame_id == expected_frame {
            self.verified = Some(verified);
        }
        Ok(artifact)
    }
}
impl ArtifactEventSink for ObservationArtifactSink<'_> {
    fn append(&mut self, draft: EventDraft) -> ArtifactStoreResult<()> {
        let sanitized = self.events.sanitize(draft).map_err(|error| {
            ArtifactStoreError::fatal(
                "artifact_event_sanitize_failed",
                "append_observation_artifact_event",
                error.to_string(),
            )
        })?;
        let event = self.ledger.append(sanitized).map_err(|error| {
            ArtifactStoreError::fatal(
                "artifact_event_append_failed",
                "append_observation_artifact_event",
                error.to_string(),
            )
        })?;
        if event.event_type() == EventType::ArtifactVerified {
            if let Some((owner, reason)) = self.frame_retention {
                frame_retention::pin_published_frames(
                    self.ledger,
                    self.events,
                    owner,
                    &event,
                    reason,
                )?;
            }
            if self.verified.replace(event).is_some() {
                return Err(ArtifactStoreError::fatal(
                    "observation_duplicate_verified_event",
                    "append_observation_artifact_event",
                    "one diagnostic artifact per request",
                ));
            }
        }
        Ok(())
    }
}
