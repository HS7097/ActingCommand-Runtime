// SPDX-License-Identifier: AGPL-3.0-only

use super::contained_task::{contained_task_sampling_seed, input_send_failure};
use super::foreground::refused_by_gate;
use super::online_observation::{
    observation_admission_error, observation_artifact_failure, observation_integrity_failure,
    observation_kernel_error,
};
use super::standard_pack::LabByFrame;
use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::codes::{RuntimeContractCode, SharedCode};
use actingcommand_contract::outcome::{Code, Outcome, StateProblem};
use actingcommand_contract::page_projection::{FrameIdentity, FrameKind, Geometry, PageProjection};
use actingcommand_contract::{
    ContainedLabOperationRequest, ContainedLabOperationResult, ContainedObservationEvidence,
    ContainedPageObservation, InputFrameReference, InputSamplingEvidence, InputSamplingRegion,
    LAB_ARRIVAL_INTERVAL_MS, LAB_OPERATION_PREPARED_SCHEMA, LAB_OPERATION_TERMINAL_SCHEMA,
    LabArrivalResult, LabArrivalSample, LabArrivalStatus, LabDeclaredOperation,
    LabDeclaredOperationResult, LabEvidenceReference, LabGuardOutcome, LabOperationAttempt,
    LabOperationEnd, LabOperationFailure, LabOperationFrame, LabOperationFrameEntry,
    LabOperationPrepared, LabOperationRecord, LabOperationSelection, LabOperationStage,
    LabTargetType, MAX_INPUT_DURATION_MS, MAX_LAB_ARRIVAL_FRAMES,
    MAX_LAB_DECLARED_OPERATION_FRAMES, ONLINE_OBSERVATION_SCHEMA, PageObservationStatus,
};
use actingcommand_execution_kernel::{
    ContainedTaskCode, ContainedTaskError, ContainedTaskGuardOutcome, DeclaredOperation,
    DeclaredOperationOutcome, FrameOwner, ObservationMode, PreparedPageObservation, StepPacing,
    TouchSampling,
};

impl HostShared {
    pub(super) fn run_contained_lab_operation(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        holder_id: actingcommand_contract::HolderId,
        input: &ContainedLabOperationRequest,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        let run_links = lock(&self.debug_runs, HostLocation::ReadLabOperationRun)?
            .get(&request.correlation_id())
            .map(|run| RuntimeRunLinks::new(run.task_id, run.run_id));
        self.append_request_lifecycle(
            original,
            request,
            resolved.instance_id(),
            RuntimeDebugOperation::Do.event_action(),
            run_links,
        )?;
        // LR-10 (#412 B-3 S2, design §2.3): an operation the package declares runs as the kernel
        // runs it; element and coordinate selections take the path below.
        if let LabOperationSelection::Operation { operation_id, seed } = &input.selection {
            return self.run_lab_declared_operation(
                LabOperationContext {
                    original,
                    request,
                    instance_alias,
                    holder_id,
                    connection_id,
                    run_links,
                    instance_id: resolved.instance_id(),
                    provenance: resolved.provenance(),
                },
                &resolved,
                input,
                operation_id,
                *seed,
            );
        }
        let (mut observer, by_frame) = (|| {
            let path = Path::new(&input.package_path);
            if !path.is_absolute() {
                return Err(observation_admission_error(
                    HostCode::ObservationPathNotAbsolute,
                    HostLocation::OpenLabOperationPackage,
                    "absolute package path required",
                ));
            }
            // Workflow #336 PKG-S1: the path chooses the loader; the request's reference is
            // recorded and compared with nothing.
            let deadline = Instant::now()
                .checked_add(Duration::from_millis(
                    ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS,
                ))
                .ok_or_else(|| {
                    observation_admission_error(
                        HostCode::LabPackageDeadlineOverflow,
                        HostLocation::AdmitLabOperation,
                        "admission deadline overflow",
                    )
                })?;
            // Workflow #336 PKG-S4: the request names its package by its path only.
            // #479 TPL-ALLOW: the instance's template allowance, as its runs judge; Workflow #392
            // DA-V: and its template variants, as its runs read its templates.
            let templates = self.instance_templates(instance_alias)?;
            let observer = templates.observation(
                PreparedPageObservation::load_path(
                    instance_alias,
                    path,
                    &[],
                    self.execution()?.vision_provider(),
                    deadline,
                )
                .map_err(observation_kernel_error)?,
            );
            // Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): the display
            // layout rule a run of the instance maps its frames under, settled now as a run's
            // preparation settles it, and nothing recorded; the operation's observations read
            // under it and its input leaves under it (fix round 1: with the safe insets a run's
            // frames of the instance take under it; Workflow #522 S5: or, for an instance that
            // declares a device model, the insets of each frame it captures,
            // [`HostShared::evaluate_lab_operation_frame`]; section 15: or, for one whose rule is
            // `calibrated`, the factor stored for each frame's shape, there too).
            let display = self.lab_display_layout(
                instance_alias,
                (observer.game(), observer.server()),
                observer.base(),
                deadline,
            )?;
            let observer = observer.with_display_layout(display.layout, display.safe_insets);
            if input
                .after
                .as_ref()
                .is_some_and(|after| !observer.contains_page(&after.page_id))
            {
                return Err(observation_admission_error(
                    HostCode::LabArrivalPageAbsent,
                    HostLocation::AdmitLabOperation,
                    "arrival page must be an exact page ID in the verified package",
                ));
            }
            Ok((observer, display.by_frame))
        })()
        .map_err(|error| {
            self.observation_failure(
                error,
                request.event_links(Some(resolved.instance_id()), None, None),
                RuntimeReceiptState::Denied,
            )
        })?;

        let mut prepared = LabOperationPrepared {
            schema_version: LAB_OPERATION_PREPARED_SCHEMA.to_string(),
            request_id: original.request_id(),
            correlation_id: request.correlation_id(),
            instance_id: resolved.instance_id(),
            package_label: observer.package_label(),
            lease_id: None,
            selection: input.selection.clone(),
            // LR-10 (#412 B-3): an element or coordinate selection states no declared operation.
            operation: None,
            projection_hint: input.projection_hint.clone(),
            after: input.after.clone(),
            before_frame: None,
            before_projection: None,
            selected_element: None,
            geometry: None,
            action: None,
        };
        let mut token = None;
        let mut stage = LabOperationStage::Lease;
        let preparation = (|| -> Result<(), RequestFailure> {
            let lease = self.acquire_lease(RuntimeLeaseAcquisition {
                request,
                request_id: original.request_id(),
                instance_alias,
                named: Some(&resolved),
                holder_id,
                connection_id,
                run_links,
                lease_ttl_ms: None,
                kind: ClaimKind::LabOperation,
            })?;
            let RuntimeResult::LeaseGranted { token: acquired } = lease.result else {
                return Err(observation_integrity_failure(
                    HostCode::LabOperationLeaseResultInvalid,
                ));
            };
            prepared.lease_id = Some(acquired.lease_id());
            token = Some(acquired);
            let held = token.as_ref().expect("lease acquired");
            stage = LabOperationStage::BeforeFrame;
            // #411 Lab L5: the before observation is one transaction of the frames the
            // package's target consensus needs, the last its frame.
            let LabObservationTransaction {
                samples,
                frame,
                fence,
            } = self.capture_lab_operation_transaction(
                request,
                held,
                connection_id,
                run_links,
                observer.frame_plan(),
            )?;
            prepared.before_frame = Some(LabOperationFrame {
                observation: frame.observation.clone(),
                verified: frame.verified,
                lease_valid_after_capture: fence.is_ok(),
            });
            fence?;
            stage = LabOperationStage::BeforeProjection;
            let projection = self.evaluate_lab_operation_frame(
                original,
                request,
                (&mut observer, &by_frame),
                &samples,
                &frame,
                resolved.instance_id(),
            )?;
            prepared.before_projection = Some(projection);
            stage = LabOperationStage::Selection;
            let projection = &prepared
                .before_projection
                .as_ref()
                .expect("projection evaluated")
                .projection;
            let selected = input.selection.resolve(projection).map_err(|error| {
                RequestFailure::request(
                    selection_failure(&input.selection, error.code(), projection, &observer),
                    RuntimeReceiptState::Denied,
                    None,
                )
            })?;
            prepared.selected_element = selected.0;
            prepared.geometry = Some(selected.1);
            prepared.action = Some(selected.2);
            Ok(())
        })();
        // Workflow #378 A4 (coordinator ruling A-M2): the receipt outcome of the operation's
        // failure, which tops its receipt.
        let (failure, mut failure_outcome) = match preparation {
            Ok(()) => None,
            Err(failure) => Some(lab_operation_failure(stage, failure)?),
        }
        .unzip();
        let mut links = request.event_links(Some(resolved.instance_id()), prepared.lease_id, None);
        let mut artifact_links = request.artifact_links();
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
            artifact_links = artifact_links.with_run_id(run_links.run_id);
        }
        let bytes = serde_json::to_vec(&prepared)
            .map_err(|_| observation_integrity_failure(HostCode::LabPreparedEncodeFailed))?;
        let (artifact, verified) =
            self.persist_observation_artifact(&bytes, artifact_links.clone(), links.clone())?;
        let mut record = LabOperationRecord {
            schema_version: LAB_OPERATION_TERMINAL_SCHEMA.to_string(),
            prepared,
            prepared_artifact: LabEvidenceReference {
                artifact,
                verified: terminal(&verified),
            },
            input_returned: false,
            input_action_id: None,
            input_intent: None,
            input_event: None,
            effect: EffectDisposition::NotPerformed,
            after_frame: None,
            after_projection: None,
            arrival: input.after.as_ref().map(|_| LabArrivalResult {
                status: LabArrivalStatus::Aborted,
                elapsed_ms: 0,
                samples: Vec::new(),
            }),
            operation_result: None,
            failure,
            cleanup_failure: None,
        };
        // Workflow #392 DA-5ab (`contracts/display-adapter.md` section 11): the selection's input
        // is in the package's base; it leaves for the device through the run's own exit, or the
        // operation fails at its input with nothing sent. Workflow #392 DA-2b-C1: under the rule a
        // run of the instance takes; on a translation an element's box and point, on the scale
        // frame, go back to the base first, and a coordinate selection is refused.
        let sent = if record.failure.is_some() {
            None
        } else {
            // Workflow #522 S4c: an element that follows a recognition target is pressed in the
            // anchor the target declares, when it declares one. Workflow #522 S4d: one whose own
            // click declares an anchor (a target's `click_display_anchor`, a navigation edge's, page
            // operation's or control point's `display_anchor`) in that one, as it was placed.
            let anchor = record
                .prepared
                .selected_element
                .as_ref()
                .and_then(|element| observer.element_display_anchor(element));
            let converted = lab_selection_input(
                observer.base(),
                observer.display_layout(),
                observer.safe_insets(),
                record
                    .prepared
                    .before_frame
                    .as_ref()
                    .expect("prepared frame"),
                (&input.selection, anchor),
                record.prepared.action.as_ref().expect("prepared action"),
                record.prepared.geometry.as_ref(),
            );
            match converted {
                Ok(action) => Some(action),
                Err(failed) => {
                    let (input_failure, outcome) =
                        lab_operation_failure(LabOperationStage::Input, failed)?;
                    record.failure = Some(input_failure);
                    failure_outcome = Some(outcome);
                    None
                }
            }
        };
        if let Some(sent) = &sent {
            let held = token.as_ref().expect("prepared action holds lease");
            // No instance guard or destructive step is held across this owner call.
            let (input_terminal, input_failure) = match self.input(
                request,
                held,
                sent,
                connection_id,
                resolved.provenance(),
                RuntimeInputContext {
                    run_links,
                    source_step_action_id: None,
                    before_frame_id: record
                        .prepared
                        .before_frame
                        .as_ref()
                        .and_then(|frame| frame.observation.artifact().frame_id().copied()),
                    input_frame: record.prepared.before_frame.as_ref().and_then(|frame| {
                        frame
                            .observation
                            .artifact()
                            .frame_id()
                            .copied()
                            .map(|frame_id| actingcommand_contract::InputFrameReference {
                                frame_id,
                                width: frame.observation.width(),
                                height: frame.observation.height(),
                            })
                    }),
                    ..RuntimeInputContext::default()
                },
            ) {
                Ok((success, _)) => (success.terminal, None),
                Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                    return Err(failure);
                }
                Err(failure) => (failure.terminal, Some(failure)),
            };
            let refused_unsent = input_failure.as_ref().is_some_and(refused_before_intent);
            record.input_returned = true;
            record.effect = EffectDisposition::Indeterminate;
            if let Err(mut evidence_failure) = self.resolve_lab_input_evidence(
                &mut record,
                input_terminal,
                input_failure.is_some(),
                refused_unsent,
            ) {
                if let Some(original_failure) = input_failure {
                    evidence_failure.error =
                        Box::new(evidence_failure.error.as_ref().clone().with_native_detail(
                            format!(
                                "input_failure={}; evidence_failure={}",
                                original_failure.error.code(),
                                evidence_failure.error.code(),
                            ),
                        ));
                    evidence_failure.terminal = original_failure.terminal;
                }
                return Err(evidence_failure);
            }
            (record.failure, failure_outcome) = match input_failure {
                Some(failure) => Some(lab_operation_failure(LabOperationStage::Input, failure)?),
                None if record.input_event.is_none() => Some(lab_operation_failure(
                    LabOperationStage::Input,
                    RequestFailure::request(
                        RuntimeHostError::request(
                            HostCode::LabInputOutcomeMissing,
                            HostLocation::ResolveLabInputEvidence,
                            RuntimeErrorCode::BackendOperationFailed,
                        ),
                        RuntimeReceiptState::Failed,
                        None,
                    ),
                )?),
                None => None,
            }
            .unzip();
            if record.failure.is_none() {
                let started = self.monotonic_ms()?;
                let elapsed = |now: u64| {
                    now.checked_sub(started).ok_or_else(|| {
                        observation_integrity_failure(HostCode::LabArrivalClockRegressed)
                    })
                };
                let deadline = input
                    .after
                    .as_ref()
                    .map(|after| {
                        started.checked_add(after.timeout_ms).ok_or_else(|| {
                            observation_integrity_failure(HostCode::LabArrivalDeadlineOverflow)
                        })
                    })
                    .transpose()?;
                let post = (|| -> Result<(), RequestFailure> {
                    let captures = if deadline.is_some() {
                        MAX_LAB_ARRIVAL_FRAMES
                    } else {
                        1
                    };
                    for index in 0..captures {
                        stage = LabOperationStage::AfterFrame;
                        // #411 A18 option ④: the instant this arrival sample starts.
                        let mut sample_started = None;
                        if let Some(deadline) = deadline {
                            self.validate_lab_arrival_token(request, held, connection_id)?;
                            let now = self.monotonic_ms()?;
                            if now >= deadline {
                                break;
                            }
                            sample_started = Some(now);
                        }
                        // Re-fence the original token, including any safe-boundary transfer.
                        // #411 Lab L5: each after observation is one transaction.
                        let LabObservationTransaction {
                            samples,
                            frame,
                            fence,
                        } = self.capture_lab_operation_transaction(
                            request,
                            held,
                            connection_id,
                            run_links,
                            observer.frame_plan(),
                        )?;
                        record.after_frame = Some(LabOperationFrame {
                            observation: frame.observation.clone(),
                            verified: frame.verified,
                            lease_valid_after_capture: fence.is_ok(),
                        });
                        record.after_projection = None;
                        if let Some(arrival) = &mut record.arrival {
                            arrival.samples.push(LabArrivalSample {
                                frame: record.after_frame.as_ref().expect("captured frame").clone(),
                                projection: None,
                            });
                        }
                        fence?;
                        stage = LabOperationStage::AfterProjection;
                        record.after_projection = Some(self.evaluate_lab_operation_frame(
                            original,
                            request,
                            (&mut observer, &by_frame),
                            &samples,
                            &frame,
                            resolved.instance_id(),
                        )?);
                        if let Some(arrival) = &mut record.arrival {
                            let projection =
                                record.after_projection.as_ref().expect("evaluated frame");
                            arrival
                                .samples
                                .last_mut()
                                .expect("captured sample")
                                .projection = Some(LabEvidenceReference {
                                artifact: projection.artifact.clone(),
                                verified: TerminalEvent {
                                    sequence: projection.projection_sequence,
                                    event_id: projection.projection_event_id,
                                },
                            });
                        }
                        {
                            let instance_guard = self.instance_guard(held.instance_id())?;
                            let _admission =
                                lock(&instance_guard, HostLocation::ValidateLabAfterProjection)?;
                            self.validated_instance(request, held, connection_id)?;
                        }
                        let Some(deadline) = deadline else {
                            return Ok(());
                        };
                        self.validate_lab_arrival_token(request, held, connection_id)?;
                        let now = self.monotonic_ms()?;
                        let arrival = record.arrival.as_mut().expect("arrival requested");
                        arrival.elapsed_ms = elapsed(now)?;
                        let projection = record.after_projection.as_ref().expect("evaluated frame");
                        if now < deadline
                            && projection.status == PageObservationStatus::Recognized
                            && projection.projection.matched
                            && projection.projection.page
                                == input.after.as_ref().expect("arrival requested").page_id
                        {
                            arrival.status = LabArrivalStatus::Reached;
                            return Ok(());
                        }
                        if matches!(
                            projection.status,
                            PageObservationStatus::Partial | PageObservationStatus::Conflict
                        ) {
                            return Err(RequestFailure::request(
                                RuntimeHostError::request(
                                    HostCode::LabArrivalObservationFailed,
                                    HostLocation::WaitLabArrival,
                                    RuntimeErrorCode::RecognitionFailed,
                                ),
                                RuntimeReceiptState::Failed,
                                None,
                            ));
                        }
                        if now >= deadline || index + 1 == captures {
                            break;
                        }
                        // #411 A18 option ④: the samples start one interval apart, start to
                        // start: the wait is what is left of the interval after this sample's
                        // capture and evaluation (none when they took longer), never past the
                        // deadline, on the Runtime clock as the transaction's own interval.
                        let next_start = sample_started
                            .expect("an arrival sample starts on the clock")
                            .saturating_add(LAB_ARRIVAL_INTERVAL_MS)
                            .min(deadline);
                        // No owner/instance lock is held while waiting on the request thread.
                        self.kernel_pause(Duration::from_millis(next_start.saturating_sub(now)));
                    }
                    stage = LabOperationStage::Arrival;
                    let arrival = record.arrival.as_mut().expect("bounded arrival ended");
                    arrival.elapsed_ms = elapsed(self.monotonic_ms()?)?;
                    arrival.status = LabArrivalStatus::TimedOut;
                    Err(RequestFailure::request(
                        RuntimeHostError::request(
                            SharedCode::LabArrivalTimeout,
                            HostLocation::WaitLabArrival,
                            RuntimeErrorCode::RecognitionFailed,
                        ),
                        RuntimeReceiptState::Failed,
                        None,
                    ))
                })();
                if let Err(failure) = post {
                    if let Some(arrival) = &mut record.arrival
                        && arrival.status == LabArrivalStatus::Aborted
                        && !failure.poison_runtime
                        && !failure.error.is_fatal()
                    {
                        arrival.elapsed_ms = elapsed(self.monotonic_ms()?)?;
                    }
                    let (failure, outcome) = lab_operation_failure(stage, failure)?;
                    record.failure = Some(failure);
                    failure_outcome = Some(outcome);
                }
            }
        }
        self.finish_lab_operation(
            LabOperationContext {
                original,
                request,
                instance_alias,
                holder_id,
                connection_id,
                run_links,
                instance_id: resolved.instance_id(),
                provenance: resolved.provenance(),
            },
            token.as_ref(),
            (links, artifact_links),
            record,
            failure_outcome,
        )
    }

    /// The end of a Lab operation of either mode: the release of its lease (a release that fails
    /// is the operation's failure, or its cleanup failure after another one), its terminal record,
    /// the request's final command event and the result's own validation.
    fn finish_lab_operation(
        &self,
        context: LabOperationContext<'_>,
        token: Option<&LeaseToken>,
        (links, artifact_links): (EventLinksDraft, ArtifactLinksDraft),
        mut record: LabOperationRecord,
        mut failure_outcome: Option<Outcome>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let LabOperationContext {
            original,
            request,
            connection_id,
            run_links,
            ..
        } = context;
        if let Some(held) = token {
            let still_owned = lock(&self.scheduler, HostLocation::ReadLabOperationCleanupLease)?
                .active_tokens()
                .iter()
                .any(|active| active == held);
            if still_owned
                && let Err(failure) = self.release_lease(
                    request,
                    original.request_id(),
                    held,
                    connection_id,
                    run_links,
                )
            {
                let (cleanup, outcome) =
                    lab_operation_failure(LabOperationStage::Release, failure)?;
                if record.failure.is_none() {
                    record.failure = Some(cleanup);
                    failure_outcome = Some(outcome);
                } else {
                    record.cleanup_failure = Some(cleanup);
                }
            }
        }
        let bytes = serde_json::to_vec(&record)
            .map_err(|_| observation_integrity_failure(HostCode::LabTerminalEncodeFailed))?;
        let (artifact, verified) =
            self.persist_observation_artifact(&bytes, artifact_links, links.clone())?;
        let payload = if record.failure.is_some() {
            CommandPayloadDraft::rejected(
                RuntimeDebugOperation::Do.event_action(),
                DiagnosticCode::CommandRejected,
                record.effect,
                AuditInput::new(),
            )
        } else {
            CommandPayloadDraft::validated(
                RuntimeDebugOperation::Do.event_action(),
                record.effect,
                AuditInput::new(),
            )
        };
        let final_event = self.append_event(
            if record.failure.is_some() {
                EventSeverity::Error
            } else {
                EventSeverity::Info
            },
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            payload,
        )?;
        let operation = ContainedLabOperationResult {
            record,
            terminal_artifact: LabEvidenceReference {
                artifact,
                verified: terminal(&verified),
            },
        };
        operation
            .validate()
            .map_err(|_| observation_integrity_failure(HostCode::LabOperationResultInvalid))?;
        Ok(OperationSuccess {
            state: if operation.record.failure.is_some() {
                RuntimeReceiptState::Failed
            } else {
                RuntimeReceiptState::Completed
            },
            terminal: Some(terminal(&final_event)),
            result: RuntimeResult::ContainedLabOperation {
                operation: Box::new(operation),
            },
            failure_outcome,
        })
    }

    /// LR-10 (#412 B-3 S2, design §2.3 "Flow"): the Lab operation that runs `operation_id`, an
    /// operation of its package's entry task, as the kernel runs it, over the Lab lease; attempt
    /// 1 draws its point from `seed` when one is given (decision Q9).
    ///
    /// 1. **Admit.** The kernel admits the package with the Runtime's provider and the declared
    ///    operation (`PreparedContainedTask::declared_operation`); a refusal is a Denied receipt
    ///    with no record. The page observation that projects the last frame is admitted too.
    /// 2. **Lease.** It lasts the package's task timeout and the longest input (the run's bound,
    ///    design §2.4), plus the heartbeat reserve, as a run's lease. Since 0.12.205 it is asked by
    ///    the registration the request named its instance by (`named`), not by one it got since.
    /// 3. **Run.** `run_declared_operation` over [`LabOperationRuntime`]; attempt 1's effect
    ///    intent persists and verifies the prepared record before its input.
    /// 4. **After projection.** Once the operation completed, its last frame is projected, after
    ///    the run, so no recognition comes between the kernel's decision and its input.
    /// 5. **Record.** The terminal record states the end, every attempt and every frame; then the
    ///    lease's release, the final command event and the result's validation.
    fn run_lab_declared_operation(
        &self,
        context: LabOperationContext<'_>,
        named: &RegisteredInstance,
        input: &ContainedLabOperationRequest,
        operation_id: &str,
        seed: Option<u64>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let LabOperationContext {
            original,
            request,
            instance_alias,
            holder_id,
            connection_id,
            run_links,
            instance_id,
            provenance,
        } = context;
        let admitted = (|| {
            let path = Path::new(&input.package_path);
            if !path.is_absolute() {
                return Err(observation_admission_error(
                    HostCode::ObservationPathNotAbsolute,
                    HostLocation::OpenLabOperationPackage,
                    "absolute package path required",
                ));
            }
            let deadline = Instant::now()
                .checked_add(Duration::from_millis(
                    ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS,
                ))
                .ok_or_else(|| {
                    observation_admission_error(
                        HostCode::LabPackageDeadlineOverflow,
                        HostLocation::AdmitLabOperation,
                        "admission deadline overflow",
                    )
                })?;
            let provider = self.execution()?.vision_provider();
            // #479 TPL-ALLOW: the declared operation's run and its observations judge the
            // instance's frames under its template allowance, as its runs do; Workflow #392
            // DA-V: and read its templates for its template variants.
            let templates = self.instance_templates(instance_alias)?;
            let task = templates.task(
                PreparedContainedTask::load_path(instance_alias, path, provider.clone(), deadline)
                    .map_err(lab_declared_admission_error)?,
            );
            let declared = task
                .declared_operation(operation_id)
                .map_err(lab_declared_admission_error)?;
            // Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): the display
            // layout rule a run of the instance maps its frames under, settled now as a run's
            // preparation settles it, and nothing recorded: the kernel's frame gate reads every
            // frame of the operation under it ([`LabOperationRuntime::display_layout`]), its input
            // leaves under it and its after projection reads under it (fix round 1: with the safe
            // insets a run's frames of the instance take under it,
            // [`LabOperationRuntime::read_back_safe_insets`]; Workflow #522 S5: for an instance
            // that declares a device model, the insets of each frame it captures,
            // [`LabOperationRuntime::capture_frame`]; section 15: for one whose rule is
            // `calibrated`, the factor stored for each frame's shape, there too).
            let display = self.lab_display_layout(
                instance_alias,
                (task.game(), Some(task.server())),
                task.resolution(),
                deadline,
            )?;
            let observer = templates
                .observation(
                    PreparedPageObservation::load_path(
                        instance_alias,
                        path,
                        &[],
                        provider,
                        deadline,
                    )
                    .map_err(observation_kernel_error)?,
                )
                .with_display_layout(display.layout, display.safe_insets);
            Ok((task, declared, observer, display.by_frame))
        })();
        let (task, declared, mut observer, by_frame) = admitted.map_err(|error| {
            self.observation_failure(
                error,
                request.event_links(Some(instance_id), None, None),
                RuntimeReceiptState::Denied,
            )
        })?;
        let reserve = lock(
            &self.scheduler,
            HostLocation::ReadContainedTaskLeaseTtlConfig,
        )?
        .config()
        .maximum_client_heartbeat_interval_ms;
        let lease_ttl_ms = task
            .effective_timing()
            .task_timeout
            .milliseconds
            .saturating_add(MAX_INPUT_DURATION_MS)
            .min(ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS)
            .checked_add(reserve)
            .ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::ContainedTaskLeaseTtlOverflow,
                    HostLocation::DeriveContainedTaskLeaseTtl,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })?;
        let mut prepared = LabOperationPrepared {
            schema_version: LAB_OPERATION_PREPARED_SCHEMA.to_string(),
            request_id: original.request_id(),
            correlation_id: request.correlation_id(),
            instance_id,
            package_label: observer.package_label(),
            lease_id: None,
            selection: input.selection.clone(),
            operation: None,
            projection_hint: input.projection_hint.clone(),
            after: None,
            before_frame: None,
            before_projection: None,
            selected_element: None,
            geometry: None,
            action: None,
        };
        let granted = self
            .acquire_lease(RuntimeLeaseAcquisition {
                request,
                request_id: original.request_id(),
                instance_alias,
                named: Some(named),
                holder_id,
                connection_id,
                run_links,
                lease_ttl_ms: Some(lease_ttl_ms),
                kind: ClaimKind::LabOperation,
            })
            .and_then(|lease| match lease.result {
                RuntimeResult::LeaseGranted { token } => Ok(token),
                _ => Err(observation_integrity_failure(
                    HostCode::LabOperationLeaseResultInvalid,
                )),
            });
        prepared.lease_id = granted.as_ref().ok().map(LeaseToken::lease_id);
        let mut links = request.event_links(Some(instance_id), prepared.lease_id, None);
        let mut artifact_links = request.artifact_links();
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
            artifact_links = artifact_links.with_run_id(run_links.run_id);
        }
        let token = match granted {
            Ok(token) => token,
            // No lease, no frame: the records state no declared operation, as LR-10 writes a
            // request that failed before any input.
            Err(failure) => {
                let (failure, failure_outcome) =
                    lab_operation_failure(LabOperationStage::Lease, failure)?;
                let prepared_artifact =
                    self.persist_lab_prepared(&prepared, (links.clone(), artifact_links.clone()))?;
                let record = LabOperationRecord {
                    schema_version: LAB_OPERATION_TERMINAL_SCHEMA.to_string(),
                    prepared,
                    prepared_artifact,
                    input_returned: false,
                    input_action_id: None,
                    input_intent: None,
                    input_event: None,
                    effect: EffectDisposition::NotPerformed,
                    after_frame: None,
                    after_projection: None,
                    arrival: None,
                    operation_result: None,
                    failure: Some(failure),
                    cleanup_failure: None,
                };
                return self.finish_lab_operation(
                    context,
                    None,
                    (links, artifact_links),
                    record,
                    Some(failure_outcome),
                );
            }
        };
        let mut runtime = LabOperationRuntime {
            host: self,
            request,
            token: &token,
            instance_alias,
            instance_id,
            connection_id,
            provenance,
            run_links,
            links: links.clone(),
            artifact_links: artifact_links.clone(),
            declared: &declared,
            request_id: original.request_id(),
            seed,
            first_seed: None,
            prepared,
            prepared_artifact: None,
            prepared_unwritten: false,
            frames: Vec::new(),
            last_capture: None,
            attempts: Vec::new(),
            started_attempts: 0,
            after_input: false,
            recheck_from: None,
            failure_stage: None,
            clock_failure: None,
            base: task.resolution(),
            display_layout: observer.display_layout().cloned(),
            safe_insets: observer.safe_insets(),
            by_frame: &by_frame,
        };
        let outcome = task.run_declared_operation(&mut runtime, operation_id);
        let recheck_frames = runtime.recheck_frames()?;
        let LabOperationRuntime {
            mut prepared,
            prepared_artifact,
            prepared_unwritten,
            frames,
            last_capture,
            attempts,
            after_input,
            failure_stage,
            ..
        } = runtime;
        // A prepared record that could not be persisted stopped the run before its input; the
        // request fails without a record, as an element operation's does.
        if prepared_unwritten {
            return Err(match outcome {
                Err(
                    ContainedTaskRunError::Boundary(failure)
                    | ContainedTaskRunError::NonfatalOperation(failure),
                ) => failure,
                _ => observation_integrity_failure(HostCode::LabOperationResultInvalid),
            });
        }
        // Design §3.2: a failure before the current attempt's input is at `selection`, after it
        // at `arrival`; a failure of the device or the ledger at the stage it arose.
        let kernel_stage = if after_input {
            LabOperationStage::Arrival
        } else {
            LabOperationStage::Selection
        };
        let (mut end, final_page, outcome_key, failed) = match outcome {
            Ok(DeclaredOperationOutcome::Confirmed { page }) => {
                (LabOperationEnd::Confirmed, Some(page), None, None)
            }
            Ok(DeclaredOperationOutcome::RunCompleted { page, outcome_key }) => {
                (LabOperationEnd::RunCompleted, page, outcome_key, None)
            }
            Ok(DeclaredOperationOutcome::PassedOver { refusal }) => (
                LabOperationEnd::PassedOver,
                None,
                None,
                Some((LabOperationStage::Selection, lab_kernel_failure(&refusal))),
            ),
            Ok(DeclaredOperationOutcome::RecoveryRequested {
                failure_reason,
                after_page,
            }) => (
                LabOperationEnd::RecoveryRequested,
                after_page,
                None,
                Some((kernel_stage, lab_recovery_failure(failure_reason))),
            ),
            Err(ContainedTaskRunError::Task(error)) => (
                LabOperationEnd::Failed,
                None,
                None,
                Some((kernel_stage, lab_kernel_failure(&error))),
            ),
            Err(
                ContainedTaskRunError::Boundary(failure)
                | ContainedTaskRunError::NonfatalOperation(failure),
            ) => (
                LabOperationEnd::Failed,
                None,
                None,
                Some((failure_stage.unwrap_or(kernel_stage), failure)),
            ),
        };
        let (mut failure, mut failure_outcome) = match failed {
            Some((stage, failed)) => {
                let (failure, outcome) = lab_operation_failure(stage, failed)?;
                (Some(failure), Some(outcome))
            }
            None => (None, None),
        };
        let mut after_projection = None;
        if failure.is_none()
            && let Some(captured) = &last_capture
            && frames
                .last()
                .is_some_and(|entry| entry.frame.lease_valid_after_capture)
        {
            let projected = self
                .evaluate_lab_operation_frame(
                    original,
                    request,
                    (&mut observer, &by_frame),
                    &[],
                    captured,
                    instance_id,
                )
                .and_then(|projection| {
                    // As an element operation's after observation: the token holds after it.
                    let instance_guard = self.instance_guard(token.instance_id())?;
                    let _admission =
                        lock(&instance_guard, HostLocation::ValidateLabAfterProjection)?;
                    self.validated_instance(request, &token, connection_id)?;
                    Ok(projection)
                });
            match projected {
                Ok(projection) => after_projection = Some(projection),
                Err(failed) => {
                    let (stage_failure, outcome) =
                        lab_operation_failure(LabOperationStage::AfterProjection, failed)?;
                    failure = Some(stage_failure);
                    failure_outcome = Some(outcome);
                    end = LabOperationEnd::Failed;
                }
            }
        }
        let prepared_artifact = match prepared_artifact {
            Some(prepared_artifact) => prepared_artifact,
            // No attempt reached its effect intent: the prepared record states the operation as
            // admitted, with no input frame, action or draw, and no guard decision
            // (`not_evaluated`).
            None => {
                prepared.operation = Some(LabDeclaredOperation {
                    phase_id: declared.phase_id.clone(),
                    from_page: declared.from_page.clone(),
                    destination_pages: declared.destination_pages.clone(),
                    max_attempts: declared.max_attempts,
                    recheck_frames,
                    guard: LabGuardOutcome::NotEvaluated,
                    sampling: None,
                });
                self.persist_lab_prepared(&prepared, (links.clone(), artifact_links.clone()))?
            }
        };
        let last = attempts.last();
        let (input_returned, input_action_id, input_intent, input_event) = (
            last.is_some_and(|attempt| attempt.input_returned),
            last.and_then(|attempt| attempt.input_action_id),
            last.and_then(|attempt| attempt.input_intent),
            last.and_then(|attempt| attempt.input_event),
        );
        let effect = aggregate_effect(&attempts);
        let after_frame = frames.last().map(|entry| entry.frame.clone());
        let record = LabOperationRecord {
            schema_version: LAB_OPERATION_TERMINAL_SCHEMA.to_string(),
            prepared,
            prepared_artifact,
            input_returned,
            input_action_id,
            input_intent,
            input_event,
            effect,
            after_frame,
            after_projection,
            arrival: None,
            operation_result: Some(LabDeclaredOperationResult {
                end,
                final_page,
                outcome_key,
                attempts,
                frames,
            }),
            failure,
            cleanup_failure: None,
        };
        self.finish_lab_operation(
            context,
            Some(&token),
            (links, artifact_links),
            record,
            failure_outcome,
        )
    }

    /// A Lab operation's prepared record, persisted and verified.
    fn persist_lab_prepared(
        &self,
        prepared: &LabOperationPrepared,
        (links, artifact_links): (EventLinksDraft, ArtifactLinksDraft),
    ) -> Result<LabEvidenceReference, RequestFailure> {
        let bytes = serde_json::to_vec(prepared)
            .map_err(|_| observation_integrity_failure(HostCode::LabPreparedEncodeFailed))?;
        let (artifact, verified) =
            self.persist_observation_artifact(&bytes, artifact_links, links)?;
        Ok(LabEvidenceReference {
            artifact,
            verified: terminal(&verified),
        })
    }

    /// Realtime S3: also before a realtime step's pause, after its wait.
    pub(super) fn validate_lab_arrival_token(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> Result<(), RequestFailure> {
        if let Some(error) = self.fatal.answer()? {
            return Err(RequestFailure::poison_without_terminal(error));
        }
        if self.fatal.is_shutdown_requested() {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::LabArrivalShutdown,
                    HostLocation::WaitLabArrival,
                    RuntimeErrorCode::RuntimeUnavailable,
                ),
                RuntimeReceiptState::Failed,
                None,
            ));
        }
        let instance_guard = self.instance_guard(token.instance_id())?;
        let _admission = lock(&instance_guard, HostLocation::ValidateLabArrivalToken)?;
        self.validated_instance(request, token, connection_id)
            .map(|_| ())
    }

    fn resolve_lab_input_evidence(
        &self,
        record: &mut LabOperationRecord,
        returned_terminal: Option<TerminalEvent>,
        input_failed: bool,
        refused_unsent: bool,
    ) -> Result<(), RequestFailure> {
        let prepared = &record.prepared;
        let evidence = self.resolve_lab_input(
            &LabInputIdentity {
                request_id: prepared.request_id,
                correlation_id: prepared.correlation_id,
                instance_id: prepared.instance_id,
                lease_id: prepared.lease_id,
                action: prepared.action.as_ref().map(InputAction::event_action),
            },
            (0, record.prepared_artifact.verified.sequence),
            returned_terminal,
            input_failed,
            refused_unsent,
        )?;
        // #402 HS-5e: an input its own check refused before its intent never reached its input; the
        // record says so, as for any failure before input.
        if evidence.not_reached {
            record.input_returned = false;
            record.effect = EffectDisposition::NotPerformed;
            return Ok(());
        }
        if let Some(action_id) = evidence.action_id {
            record.input_action_id = Some(action_id);
        }
        if let Some(intent) = evidence.intent {
            record.input_intent = Some(intent);
        }
        if let Some(event) = evidence.event {
            record.input_event = Some(event);
        }
        if let Some(effect) = evidence.effect {
            record.effect = effect;
        }
        Ok(())
    }

    /// The native evidence of one input of a Lab operation of `identity`, after its input
    /// returned: its unique `InputIntent` recorded after `query_after` (later than
    /// `intent_floor`), the one `InputCommitted` or `InputFailed` of its physical action, and the
    /// check of the terminal the input returned. LR-10 (#412 B-3 S2): an attempt of a declared
    /// operation reads from after the previous attempt's events, as an element press reads the
    /// request's one input. #402 HS-5e: with `refused_unsent` (the input failed with a
    /// [`refused_before_intent`]), no intent and a returned terminal that is this action's own
    /// `command.rejected` with effect `not_performed`, the input never reached its input
    /// (`not_reached`).
    fn resolve_lab_input(
        &self,
        identity: &LabInputIdentity,
        (query_after, intent_floor): (u64, u64),
        returned_terminal: Option<TerminalEvent>,
        input_failed: bool,
        refused_unsent: bool,
    ) -> Result<LabInputEvidence, RequestFailure> {
        let identity_matches = |event: &PersistedEvent| {
            event.links().request_id() == Some(&identity.request_id)
                && event.links().correlation_id() == Some(&identity.correlation_id)
                && event.links().instance_id() == Some(&identity.instance_id)
                && event.links().lease_id() == identity.lease_id.as_ref()
        };
        let mut evidence = LabInputEvidence::default();
        // Incident 12-27 (`contracts/ledger-observer.md` §9.1): the input was sent, so its evidence
        // waits for a busy writer; this only reads.
        let _waits = self.ledger.waive_reply_limit_on_this_thread();
        // Input has returned. These bounded native queries never select by proximity or latest.
        let intents = self
            .ledger
            .query_page(
                EventQuery {
                    event_type: Some(EventType::InputIntent),
                    request_id: Some(identity.request_id),
                    correlation_id: Some(identity.correlation_id),
                    instance_id: Some(identity.instance_id),
                    lease_id: identity.lease_id,
                    ..EventQuery::default()
                },
                query_after,
                u64::MAX,
                2,
            )
            .map_err(|error| {
                RequestFailure::poison_without_terminal(
                    ledger_error(HostLocation::QueryLabInputIntent)
                        .with_native_detail(error.to_string()),
                )
            })?;
        if intents.len() > 1 {
            return Err(observation_integrity_failure(
                HostCode::LabInputIntentNotUnique,
            ));
        }
        let mut outcome = None;
        if let Some(intent) = intents.first() {
            let action_id = *intent
                .links()
                .action_id()
                .ok_or_else(|| observation_integrity_failure(HostCode::LabInputActionMissing))?;
            if !identity_matches(intent)
                || intent.sequence() <= intent_floor
                || Some(intent.payload().action()) != identity.action
            {
                return Err(observation_integrity_failure(
                    HostCode::LabInputIntentMismatch,
                ));
            }
            evidence.action_id = Some(action_id);
            evidence.intent = Some(terminal(intent));
            for event_type in [EventType::InputCommitted, EventType::InputFailed] {
                let events = self
                    .ledger
                    .query_page(
                        EventQuery {
                            event_type: Some(event_type),
                            action_id: Some(action_id),
                            ..EventQuery::default()
                        },
                        0,
                        u64::MAX,
                        2,
                    )
                    .map_err(|error| {
                        RequestFailure::poison_without_terminal(
                            ledger_error(HostLocation::QueryLabInputOutcome)
                                .with_native_detail(error.to_string()),
                        )
                    })?;
                if events.len() > 1 || (!events.is_empty() && outcome.is_some()) {
                    return Err(observation_integrity_failure(
                        HostCode::LabInputOutcomeConflict,
                    ));
                }
                if let Some(event) = events.into_iter().next() {
                    if !identity_matches(&event)
                        || event.sequence() <= intent.sequence()
                        || event.payload().action() != intent.payload().action()
                    {
                        return Err(observation_integrity_failure(
                            HostCode::LabInputOutcomeMismatch,
                        ));
                    }
                    outcome = Some(event);
                }
            }
        }
        if let Some(reference) = returned_terminal {
            let events = self
                .ledger
                .query_page(
                    EventQuery {
                        from_sequence: Some(reference.sequence),
                        to_sequence: Some(reference.sequence),
                        ..EventQuery::default()
                    },
                    0,
                    reference.sequence,
                    2,
                )
                .map_err(|error| {
                    RequestFailure::poison_without_terminal(
                        ledger_error(HostLocation::QueryLabReturnedInputTerminal)
                            .with_native_detail(error.to_string()),
                    )
                })?;
            let [event] = events.as_slice() else {
                return Err(observation_integrity_failure(
                    HostCode::LabReturnedInputTerminalMissing,
                ));
            };
            if terminal(event) != reference
                || !identity_matches(event)
                || (matches!(
                    event.event_type(),
                    EventType::InputCommitted | EventType::InputFailed
                ) && outcome
                    .as_ref()
                    .is_none_or(|outcome| terminal(outcome) != reference))
                || (!input_failed && event.event_type() != EventType::InputCommitted)
            {
                return Err(observation_integrity_failure(
                    HostCode::LabReturnedInputTerminalMismatch,
                ));
            }
            evidence.not_reached = refused_unsent
                && intents.is_empty()
                && event.event_type() == EventType::CommandRejected
                && Some(event.payload().action()) == identity.action
                && event.payload().effect_disposition() == Some(EffectDisposition::NotPerformed);
        }
        if let Some(outcome) = outcome {
            let effect = outcome
                .payload()
                .effect_disposition()
                .ok_or_else(|| observation_integrity_failure(HostCode::LabInputEffectMissing))?;
            if (outcome.event_type() == EventType::InputCommitted
                && effect != EffectDisposition::Performed)
                || (outcome.event_type() == EventType::InputFailed
                    && (!input_failed || effect == EffectDisposition::Performed))
            {
                return Err(observation_integrity_failure(
                    HostCode::LabInputOutcomeEffectMismatch,
                ));
            }
            evidence.event = Some(terminal(&outcome));
            evidence.effect = Some(effect);
        }
        Ok(evidence)
    }

    fn capture_lab_operation_frame(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        run_links: Option<RuntimeRunLinks>,
    ) -> Result<(CompletedReadonlyObservation, Result<(), RequestFailure>), RequestFailure> {
        let instance_guard = self.instance_guard(token.instance_id())?;
        let admission = lock(&instance_guard, HostLocation::LockLabOperationCapture)?;
        let instance = self.validated_instance(request, token, connection_id)?;
        let frame_id = self
            .events
            .issuer()
            .mint_frame_id()
            .map_err(|_| observation_integrity_failure(HostCode::LabFrameIdIssueFailed))?;
        let recognition_id =
            self.events.issuer().mint_recognition_id().map_err(|_| {
                observation_integrity_failure(HostCode::LabRecognitionIdIssueFailed)
            })?;
        let mut links = request
            .event_links(Some(token.instance_id()), Some(token.lease_id()), None)
            .with_frame_id(frame_id)
            .with_recognition_id(recognition_id);
        let mut artifact_links = request.artifact_links().with_frame_id(frame_id);
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
            artifact_links = artifact_links.with_run_id(run_links.run_id);
        }
        // #411 A49: the operation captures under its lease, as the lease holder.
        let completed = self.capture_observation_with_links(
            request,
            &instance.instance_alias,
            links,
            artifact_links,
            FrameOwner::Lease,
            &admission,
        )?;
        let fence = self
            .validated_instance(request, token, connection_id)
            .map(|_| ());
        Ok((completed, fence))
    }

    /// #411 Lab L5: one observation transaction of the operation under its lease: the plan's
    /// earlier frames, then the observation's frame, the plan's interval apart. Each capture is
    /// fenced before and after as a single frame is; no owner or instance lock is held while
    /// waiting. Answers the earlier frames, oldest first, the observation's frame and its
    /// fence; a fence that fails after an earlier frame ends the transaction. Realtime S3: each
    /// frame of a realtime judgement is one too.
    pub(super) fn capture_lab_operation_transaction(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        run_links: Option<RuntimeRunLinks>,
        plan: actingcommand_contract::ObservationFramePlan,
    ) -> Result<LabObservationTransaction, RequestFailure> {
        let mut samples = Vec::with_capacity(plan.frames() - 1);
        for _ in 1..plan.frames() {
            let (sample, fence) =
                self.capture_lab_operation_frame(request, token, connection_id, run_links)?;
            fence?;
            samples.push(sample);
            self.kernel_pause(Duration::from_millis(plan.interval_ms()));
        }
        let (frame, fence) =
            self.capture_lab_operation_frame(request, token, connection_id, run_links)?;
        Ok(LabObservationTransaction {
            samples,
            frame,
            fence,
        })
    }

    /// One observation of a Lab operation, its transaction's earlier frames `samples` and its frame
    /// `captured`, evaluated by `observer`. Workflow #522 S5 (`contracts/display-adapter.md`
    /// sections 9.3 and 11): what `by_frame` leaves to the frame (`LabDisplay::by_frame`) the
    /// observer takes first, by the display and the rotation the capture of `captured` recorded, as
    /// a run's frame takes it, and keeps for the input decided on it: the insets the declaration of
    /// the instance's device model gives it, or (section 15) the factor stored for its shape under
    /// a rule by `calibrated`. The refusal of the frame (the declaration's, `calibration_missing`)
    /// fails the observation, so nothing is resolved or pressed on it.
    fn evaluate_lab_operation_frame(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        observed: (&mut PreparedPageObservation, &LabByFrame),
        samples: &[CompletedReadonlyObservation],
        captured: &CompletedReadonlyObservation,
        instance_id: InstanceId,
    ) -> Result<ContainedPageObservation, RequestFailure> {
        self.evaluate_lab_frame_with_clicks(
            original,
            request,
            observed,
            (samples, captured),
            instance_id,
            &[],
        )
        .map(|evaluated| evaluated.observation)
    }

    /// Realtime S3: [`Self::evaluate_lab_operation_frame`], recorded the same way, that also
    /// resolves `clicks` on the frame (`PreparedPageObservation::evaluate_frames_with_clicks`) and
    /// answers the pages the observation matched beside it.
    pub(super) fn evaluate_lab_frame_with_clicks(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        (observer, by_frame): (&mut PreparedPageObservation, &LabByFrame),
        (samples, captured): (
            &[CompletedReadonlyObservation],
            &CompletedReadonlyObservation,
        ),
        instance_id: InstanceId,
        clicks: &[actingcommand_contract::RealtimeClick],
    ) -> Result<LabEvaluatedFrame, RequestFailure> {
        let mut pngs = Vec::with_capacity(samples.len() + 1);
        for frame in samples.iter().chain(std::iter::once(captured)) {
            pngs.push(
                read_projected_verified(self.artifacts.root(), frame.observation.artifact())
                    .map_err(observation_artifact_failure)?,
            );
        }
        let frames = pngs.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let recognition_id = self
            .events
            .issuer()
            .mint_recognition_id()
            .map_err(|_| observation_integrity_failure(HostCode::LabProjectionIdIssueFailed))?;
        let links = captured.links.clone().with_recognition_id(recognition_id);
        self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Recognition,
            EventActor::Runtime,
            links.clone(),
            RecognitionPayloadDraft::requested(EventAction::RecognitionObserve, AuditInput::new()),
        )?;
        let framed = self
            .lab_frame_rule(
                instance_id,
                by_frame,
                observer.display_layout(),
                (captured.observation.width(), captured.observation.height()),
                &captured.producer_geometry,
            )?
            .map_err(|refused| {
                self.observation_failure(refused, links.clone(), RuntimeReceiptState::Failed)
            })?;
        if let Some(rule) = framed {
            observer.set_display_layout(rule.layout, rule.safe_insets);
        }
        let evaluated = observer.evaluate_frames_with_clicks(
            &frames,
            FrameIdentity {
                kind: FrameKind::Artifact,
                sha256: captured
                    .observation
                    .artifact()
                    .sha256
                    .strip_prefix("sha256:")
                    .ok_or_else(|| observation_integrity_failure(HostCode::LabFrameHashInvalid))?
                    .to_string(),
                width: captured.observation.width(),
                height: captured.observation.height(),
            },
            // #411 Lab L5: a Lab operation's observations are page observations.
            ObservationMode::Page,
            clicks,
        );
        let mut evaluated = self.archive_online_ppocr_result(
            evaluated,
            links.clone(),
            captured.artifact_links.clone(),
            "lab_page",
        )?;
        let matched_pages = std::mem::take(&mut evaluated.matched_pages);
        let resolved_clicks = std::mem::take(&mut evaluated.clicks);
        let evidence = ContainedObservationEvidence {
            schema_version: ONLINE_OBSERVATION_SCHEMA.to_string(),
            request_id: original.request_id(),
            correlation_id: request.correlation_id(),
            instance_id,
            package_label: observer.package_label(),
            frame: captured.observation.clone(),
            rgb8_sha256: evaluated.rgb8_sha256,
            status: evaluated.status,
            projection: evaluated.projection,
            facts: evaluated.facts,
            private_facts: evaluated.private_facts,
        };
        let bytes = serde_json::to_vec(&evidence)
            .map_err(|_| observation_integrity_failure(HostCode::LabProjectionEncodeFailed))?;
        let (artifact, verified) = self.persist_observation_artifact(
            &bytes,
            captured.artifact_links.clone(),
            links.clone(),
        )?;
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
                if evidence.status == PageObservationStatus::Recognized {
                    RecognitionVerdict::PageMatched
                } else {
                    RecognitionVerdict::PageUnmatched
                },
                AuditInput::new(),
            )
        };
        self.append_event(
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
        Ok(LabEvaluatedFrame {
            observation: ContainedPageObservation {
                instance_id,
                package_label: evidence.package_label,
                frame: evidence.frame,
                status: evidence.status,
                projection: evidence.projection,
                facts: evidence.facts,
                artifact,
                projection_sequence: verified.sequence(),
                projection_event_id: *verified.event_id(),
            },
            matched_pages,
            clicks: resolved_clicks,
        })
    }
}

/// #411 Lab L5: one observation transaction of a Lab operation: its earlier frames, oldest first,
/// the observation's frame, and whether the token was still valid after that frame's capture.
pub(super) struct LabObservationTransaction {
    pub(super) samples: Vec<CompletedReadonlyObservation>,
    pub(super) frame: CompletedReadonlyObservation,
    pub(super) fence: Result<(), RequestFailure>,
}

/// Realtime S3: one observation of a Lab operation's kind
/// ([`HostShared::evaluate_lab_frame_with_clicks`]): the observation, the pages it matched as the
/// detector names them, and the clicks it was given, each resolved on its frame or not.
pub(super) struct LabEvaluatedFrame {
    pub(super) observation: ContainedPageObservation,
    pub(super) matched_pages: Vec<String>,
    pub(super) clicks: Vec<Option<Geometry>>,
}

/// The failure of a selection the before projection does not resolve. #411 A37: on a matched
/// projection, an element id that no element of the projection has and that is one of the
/// package's recognition target ids is a target of the wrong type, `lab_target_type_mismatch`
/// with the expected and the received type. An unmatched projection resolves no element id of
/// either type, so its selection, like any other, keeps the contract's code.
fn selection_failure(
    selection: &LabOperationSelection,
    code: Code,
    projection: &PageProjection,
    observer: &PreparedPageObservation,
) -> RuntimeHostError {
    match selection {
        LabOperationSelection::Element { id }
            if code == RuntimeContractCode::LabElementUnavailable.code()
                && projection.matched
                && !projection
                    .elements
                    .iter()
                    .any(|element| element["id"].as_str() == Some(id.as_str()))
                && observer.declares_target(id) =>
        {
            RuntimeHostError::request(
                SharedCode::LabTargetTypeMismatch,
                HostLocation::ResolveCurrentLabOperation,
                RuntimeErrorCode::RecognitionFailed,
            )
            .with_outcome_values(|outcome| {
                outcome
                    .expected_target_type(LabTargetType::ElementId)
                    .received_target_type(LabTargetType::TargetId)
            })
        }
        _ => RuntimeHostError::request(
            code,
            HostLocation::ResolveCurrentLabOperation,
            RuntimeErrorCode::RecognitionFailed,
        ),
    }
}

/// A failed stage of a Lab operation: its record entry, and the host's failure as the receipt
/// outcome that tops the operation's receipt when it is the operation's failure (Workflow #378
/// A4, coordinator ruling A-M2).
fn lab_operation_failure(
    stage: LabOperationStage,
    failure: RequestFailure,
) -> Result<(LabOperationFailure, Outcome), RequestFailure> {
    if failure.poison_runtime || failure.error.is_fatal() {
        return Err(failure);
    }
    Ok((
        LabOperationFailure {
            stage,
            code: failure.error.code().to_string(),
            error: failure.error.projection().clone(),
            event: failure.terminal,
        },
        failure.error.receipt_outcome(),
    ))
}

/// ISO-2b (#419, ISO-M row E45): an invariant of a Lab declared operation's own state broke (its
/// effect, its attempt or frame bookkeeping, the frame its input names). Only that operation fails,
/// non-fatal, with `code`: its record is written with the failure, the instance is sound and is not
/// fenced, and the Runtime goes on.
fn lab_declared_state_failure(code: impl Into<Code>) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            code,
            ContractLocation::RunContainedTask,
            RuntimeErrorCode::BackendOperationFailed,
        ),
        RuntimeReceiptState::Failed,
        None,
    )
}

/// Workflow #428 DIAG-SI (register §1.320): [`lab_declared_state_failure`] of
/// `contained_task_state_invalid`, naming its kind: the Lab operation's own attempt and frame
/// bookkeeping is the Runtime's, so a break of it is `state_problem` `runtime_invariant`.
fn lab_declared_state_invalid() -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            SharedCode::ContainedTaskStateInvalid,
            ContractLocation::RunContainedTask,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| outcome.state_problem(StateProblem::RuntimeInvariant)),
        RuntimeReceiptState::Failed,
        None,
    )
}

/// Workflow #392 DA-5ab (`contracts/display-adapter.md` section 11; it replaces DA-3 fix 1's
/// refusal): the input a Lab operation sends for `action`, made in its package's base `base`
/// (width, height) and decided on `frame`. On a frame of the base's size it is `action` itself,
/// byte for byte. On any other frame it leaves under that frame's map, built as the Lab's
/// observation built it (`lab_display_map`: no game declaration, no producer geometry), through
/// the run's own exit (`DisplayMap::send_input`): admitted, checked against the frame it was
/// decided on, and converted to device pixels, each point inside the device box of its box in
/// `boxes` (base pixels; Workflow #392 DA-NEAREST: a point that rounds outside its device box goes
/// to the box's nearest pixel). A map the input side does not send under, or a box with no whole
/// device pixel, is refused with the run's code for it (`display_map_unresolved` at
/// `display_input_map`), and nothing is sent; only that operation fails. Workflow #392 DA-2b-C1:
/// the map is built with `layout`, the display layout rule the operation's frames were read under
/// (`lab_display_map_under`; without one, as before), so the input leaves under the same rule; under
/// a map that is the plain identity it is `action` itself. Fix round 1: with `safe_insets`, the
/// insets the frames were read with under that rule. Workflow #522 S4c: each box with its anchor
/// in `anchors` (a declared operation's sampling regions carry them,
/// `actingcommand_display_adapter::sampled_input_boxes`), as a run's exit sends it; none, as
/// before.
fn lab_sent_action(
    base: (u32, u32),
    layout: Option<&actingcommand_contract::StandardPackDisplayLayout>,
    safe_insets: Option<actingcommand_contract::CaptureInsets>,
    frame: &LabOperationFrame,
    action: &InputAction,
    (boxes, anchors): (
        &[actingcommand_display_adapter::Rect],
        &[Option<actingcommand_display_adapter::Anchor>],
    ),
) -> Result<InputAction, RequestFailure> {
    let device = (frame.observation.width(), frame.observation.height());
    if layout.is_none() && device == base {
        return Ok(action.clone());
    }
    let map = lab_frame_map(base, layout, safe_insets, device)?;
    if map.is_plain_identity() {
        return Ok(action.clone());
    }
    map.send_input_anchored(
        action,
        boxes,
        anchors,
        actingcommand_contract::CaptureExtent::new(device.0, device.1),
    )
    .map_err(input_send_failure)
}

/// Workflow #392 DA-2b-C1: the map of a Lab operation's frame of `device` size for its package's
/// base `base` under `layout` with `safe_insets` (`lab_display_map_under`), or the run's refusal of
/// that frame.
fn lab_frame_map(
    base: (u32, u32),
    layout: Option<&actingcommand_contract::StandardPackDisplayLayout>,
    safe_insets: Option<actingcommand_contract::CaptureInsets>,
    device: (u32, u32),
) -> Result<actingcommand_display_adapter::DisplayMap, RequestFailure> {
    actingcommand_execution_kernel::lab_display_map_under(base, device, layout, safe_insets)
        .map_err(|error| lab_kernel_failure(&error))
}

/// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): the input an element or a
/// coordinate selection sends, `action` resolved from the before projection with its `geometry`,
/// decided on `frame`, under `layout`, the display layout rule the projection was read under.
/// Under every map but a translation it is [`lab_sent_action`] of the selection's input, as before.
/// Under a translation the projection is of the scale frame:
///
/// - an element's rectangle and point go back to the base as a run brings back the box a click
///   follows (`lab_found_box_on_base`: the base box placed there, a box no part of which has one
///   refused `display_map_unresolved` (`between_zones`) at `display_input_map`, and the tap at the
///   centre of the box it is placed at), and the input leaves from there through the run's exit
///   under the same map, drawn in those base boxes;
/// - a coordinate selection (`--tap`, `--swipe`, a recorded click) is refused before anything is
///   sent: `display_map_unresolved` (`translation_unsupported`) at `display_input_map`, its detail
///   naming the device commands, which press in device pixels.
///
/// Fix round 1: the map is built with `safe_insets`, the insets the projection was read with.
/// Workflow #522 S4c: `anchor` is the `display_anchor` of the recognition target the element follows
/// (none for any other element and for a coordinate selection); on a translation the element's box
/// goes back in that anchor's zones alone (`lab_found_box_on_base_anchored`) and leaves with it, as
/// a run's click that follows the target. Workflow #522 S4d: or the anchor the element's own click
/// declares (a target's `click_display_anchor`, a declared box's `display_anchor`), with which the
/// projection placed it. Realtime S3: a realtime judgement's click leaves as an element's does.
pub(super) fn lab_selection_input(
    base: (u32, u32),
    layout: Option<&actingcommand_contract::StandardPackDisplayLayout>,
    safe_insets: Option<actingcommand_contract::CaptureInsets>,
    frame: &LabOperationFrame,
    (selection, anchor): (
        &LabOperationSelection,
        Option<actingcommand_contract::DisplayAnchor>,
    ),
    action: &InputAction,
    geometry: Option<&Geometry>,
) -> Result<InputAction, RequestFailure> {
    let device = (frame.observation.width(), frame.observation.height());
    let translated = match layout {
        None => None,
        Some(_) => Some(lab_frame_map(base, layout, safe_insets, device)?)
            .filter(|map| map.kind() == actingcommand_contract::DisplayMapKind::Translate),
    };
    let Some(map) = translated else {
        return lab_sent_action(
            base,
            layout,
            safe_insets,
            frame,
            action,
            (&geometry.map_or_else(Vec::new, geometry_boxes), &[]),
        );
    };
    if !matches!(selection, LabOperationSelection::Element { .. }) {
        return Err(coordinates_refused_on_translation(&map));
    }
    let (on_base, boxes) = element_input_on_base(&map, action, geometry, anchor)?;
    let anchors = vec![anchor.map(actingcommand_display_adapter::Anchor::from); boxes.len()];
    map.send_input_anchored(
        &on_base,
        &boxes,
        &anchors,
        actingcommand_contract::CaptureExtent::new(device.0, device.1),
    )
    .map_err(input_send_failure)
}

/// Workflow #392 DA-2b-C1: an element's input `action` with its `geometry`, on the scale frame of
/// a translation `map`, in the base: each rectangle and its point brought back as a run brings back
/// a found box and its centre tap (`lab_found_box_on_base`), with the base boxes the input is then
/// drawn in (a tap's one, a long tap's one, a swipe's press and end).
fn element_input_on_base(
    map: &actingcommand_display_adapter::DisplayMap,
    action: &InputAction,
    geometry: Option<&Geometry>,
    anchor: Option<actingcommand_contract::DisplayAnchor>,
) -> Result<(InputAction, Vec<actingcommand_display_adapter::Rect>), RequestFailure> {
    // Workflow #522 S4c: in the anchor of the element's target when it declares one.
    let back = |rect: actingcommand_contract::page_projection::Rect| {
        actingcommand_execution_kernel::lab_found_box_on_base_anchored(
            map,
            adapter_rect(rect),
            anchor,
        )
        .map_err(|error| lab_kernel_failure(&error))
    };
    match (action, geometry) {
        (InputAction::Tap { .. }, Some(Geometry::Tap { rect, .. })) => {
            let (found, (x, y)) = back(*rect)?;
            Ok((InputAction::Tap { x, y }, vec![found]))
        }
        (InputAction::LongTap { duration_ms, .. }, Some(Geometry::Drag { from_rect, .. })) => {
            let (found, (x, y)) = back(*from_rect)?;
            Ok((
                InputAction::LongTap {
                    x,
                    y,
                    duration_ms: *duration_ms,
                },
                vec![found],
            ))
        }
        (
            InputAction::Swipe { duration_ms, .. },
            Some(Geometry::Drag {
                from_rect, to_rect, ..
            }),
        ) => {
            let (from, (x1, y1)) = back(*from_rect)?;
            let (to, (x2, y2)) = back(*to_rect)?;
            Ok((
                InputAction::Swipe {
                    x1,
                    y1,
                    x2,
                    y2,
                    duration_ms: *duration_ms,
                },
                vec![from, to],
            ))
        }
        // `LabOperationSelection::resolve` gives every element a tap with a tap geometry, a long
        // tap or a swipe with a drag geometry; anything else is the operation's own state broken.
        _ => Err(lab_declared_state_invalid()),
    }
}

/// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): a coordinate selection on a
/// translated frame, under `map`: its coordinates would be the scale frame's, which no run's input
/// takes, so it is refused before anything is sent with the token the input side gives a map it
/// does not send under, `display_map_unresolved` (`translation_unsupported`) at
/// `display_input_map`, with the frame's and the base's sizes; the detail names the device
/// commands, which press in device pixels.
fn coordinates_refused_on_translation(
    map: &actingcommand_display_adapter::DisplayMap,
) -> RequestFailure {
    use actingcommand_display_adapter::{DisplayCode, DisplayLocation, DisplayProblem};
    let (frame, base) = (map.frame(), map.base());
    RequestFailure::request(
        RuntimeHostError::request(
            DisplayCode::MapUnresolved,
            HostLocation::ValidateTaskGeometryInput,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| {
            outcome
                .display_problem(DisplayProblem::TranslationUnsupported)
                .stage(DisplayLocation::InputMap)
                .frame_width(frame.width())
                .frame_height(frame.height())
                .base_width(base.width())
                .base_height(base.height())
        })
        .with_native_detail(
            "a coordinate selection is not mapped on a translated display; press in device \
             pixels with the device commands (tap, swipe, long-tap) instead"
                .to_owned(),
        ),
        RuntimeReceiptState::Failed,
        None,
    )
}

/// Workflow #392 DA-5ab: the boxes (base pixels) a selection's input was drawn in, its geometry's
/// rectangles: a tap's one, a drag's press and end (a long tap reads the first).
fn geometry_boxes(geometry: &Geometry) -> Vec<actingcommand_display_adapter::Rect> {
    match geometry {
        Geometry::Tap { rect, .. } => vec![adapter_rect(*rect)],
        Geometry::Drag {
            from_rect, to_rect, ..
        } => vec![adapter_rect(*from_rect), adapter_rect(*to_rect)],
    }
}

/// A projection rectangle as the display adapter's box.
fn adapter_rect(
    rect: actingcommand_contract::page_projection::Rect,
) -> actingcommand_display_adapter::Rect {
    actingcommand_display_adapter::Rect::new(
        i64::from(rect.x),
        i64::from(rect.y),
        i64::from(rect.width),
        i64::from(rect.height),
    )
}

/// The request a Lab operation serves: its request, instance and connection.
#[derive(Clone, Copy)]
struct LabOperationContext<'a> {
    original: &'a RuntimeRequest,
    request: &'a ValidatedRuntimeRequest<'a>,
    instance_alias: &'a str,
    holder_id: actingcommand_contract::HolderId,
    connection_id: ConnectionId,
    run_links: Option<RuntimeRunLinks>,
    instance_id: InstanceId,
    provenance: ExecutionBackendProvenance,
}

/// Whose input a Lab operation's evidence reads: its request, correlation, instance and lease,
/// and the event action of the input it made.
struct LabInputIdentity {
    request_id: RequestId,
    correlation_id: CorrelationId,
    instance_id: InstanceId,
    lease_id: Option<LeaseId>,
    action: Option<EventAction>,
}

/// What the native events say of one input of a Lab operation; `None` where they say nothing.
#[derive(Default)]
struct LabInputEvidence {
    action_id: Option<ActionId>,
    intent: Option<TerminalEvent>,
    event: Option<TerminalEvent>,
    effect: Option<EffectDisposition>,
    /// #402 HS-5e: an iOS handset's own check refused the input before its intent was written: it
    /// never reached its input (`input_returned` false, effect `not_performed`).
    not_reached: bool,
}

/// #402 HS-5e (register §1.281): a refusal `HostShared::input` makes before it writes the input's
/// intent, with its terminal, the input's own `command.rejected` with effect `not_performed`. Since
/// 0.12.185 only an iOS handset's coordinate input has one ([`refused_by_gate`]); since 0.12.196 an
/// earlier press not known to have ended (`input_ios_press_unsettled`) is one too. A refusal whose
/// read fenced the instance fails with the fence's code and is not one; nor is any failure after the
/// intent.
fn refused_before_intent(failure: &RequestFailure) -> bool {
    failure.terminal.is_some() && refused_by_gate(failure)
}

/// The page a failed step attempt finished on when its last frame matched none (the kernel's
/// `finish_effect_attempt`): not a page, so the attempt states no `end_page`.
const UNRECOGNIZED_STEP_PAGE: &str = "<unrecognized>";

/// LR-10 (#412 B-3 S2, design §2.3): the runtime a declared operation's kernel run works over.
/// Its device is the Lab lease's capture and input, the handset keepalive before each input
/// (decision Q4); its draw is the instance's touch keys and landing history, shared with runs
/// (Q1); its clock is the Runtime clock at the factor 1000 (the Lab does not multiply by the
/// pacing factor). It handles no shared interrupt (Q3), application effect or selection state,
/// writes no task, fact or scheduling record and counts no designated effect (§2.5): the attempts
/// and frames it keeps are LR-10's records.
struct LabOperationRuntime<'a> {
    host: &'a HostShared,
    request: &'a ValidatedRuntimeRequest<'a>,
    token: &'a LeaseToken,
    instance_alias: &'a str,
    instance_id: InstanceId,
    connection_id: ConnectionId,
    provenance: ExecutionBackendProvenance,
    run_links: Option<RuntimeRunLinks>,
    /// The request's event and artifact links under its lease, which the prepared record has.
    links: EventLinksDraft,
    artifact_links: ArtifactLinksDraft,
    declared: &'a DeclaredOperation,
    request_id: RequestId,
    /// The request's seed: attempt 1 draws from it (decision Q9).
    seed: Option<u64>,
    /// Attempt 1's action seed, once drawn.
    first_seed: Option<u64>,
    prepared: LabOperationPrepared,
    /// The prepared record, persisted and verified at attempt 1's effect intent.
    prepared_artifact: Option<LabEvidenceReference>,
    /// The prepared record could not be persisted, which stopped the run before its input.
    prepared_unwritten: bool,
    /// Every frame the kernel captured, in order, at most `MAX_LAB_DECLARED_OPERATION_FRAMES`.
    frames: Vec<LabOperationFrameEntry>,
    /// The capture of the last frame, which the after projection evaluates.
    last_capture: Option<CompletedReadonlyObservation>,
    /// One per effect intent.
    attempts: Vec<LabOperationAttempt>,
    /// The attempts started (`StepStarted`); a frame belongs to the attempt started last.
    started_attempts: u32,
    /// The current attempt's input was made (`EffectCompleted`).
    after_input: bool,
    /// The frame count when attempt 1 started: the frames after it are its recheck's.
    recheck_from: Option<usize>,
    /// The stage of the first failure this runtime returned to the kernel.
    failure_stage: Option<LabOperationStage>,
    /// A failed read of the Runtime clock, reported at the next capture, input or record.
    clock_failure: Option<RuntimeHostError>,
    /// The package's base (its control resolution), `(width, height)`: Workflow #392 DA-5ab, an
    /// input on a frame of another size leaves under that frame's map.
    base: (u32, u32),
    /// Workflow #392 DA-2b-C1: the display layout rule a run of the instance maps its frames under,
    /// settled at the operation's admission; `None` without one. The kernel reads every frame under
    /// it and the input leaves under it. Workflow #522: that of the frame captured last where
    /// `by_frame` leaves it to the frame.
    display_layout: Option<actingcommand_contract::StandardPackDisplayLayout>,
    /// Workflow #392 DA-2b-C1 fix round 1: the safe area's insets its frames, read back from their
    /// pictures, take under that rule, as a run's frames of the instance take them; `None` without.
    /// Workflow #522 S5: those of the frame captured last where `by_frame` leaves them to it.
    safe_insets: Option<actingcommand_contract::CaptureInsets>,
    /// Workflow #522 S5 and section 15: what each frame the operation captures settles itself
    /// ([`Self::capture_frame`]).
    by_frame: &'a LabByFrame,
}

impl LabOperationRuntime<'_> {
    fn clock_read(&self) -> Result<(), RequestFailure> {
        match &self.clock_failure {
            Some(error) => Err(RequestFailure::poison_without_terminal(error.clone())),
            None => Ok(()),
        }
    }

    /// `result`, keeping the stage of the first failure this runtime returns for the record.
    fn staged<T>(
        &mut self,
        stage: LabOperationStage,
        result: Result<T, RequestFailure>,
    ) -> Result<T, RequestFailure> {
        if result.is_err() && self.failure_stage.is_none() {
            self.failure_stage = Some(stage);
        }
        result
    }

    /// The fresh frames of attempt 1's recheck: those captured after it started.
    fn recheck_frames(&self) -> Result<u32, RequestFailure> {
        let count = self
            .recheck_from
            .map_or(0, |from| self.frames.len().saturating_sub(from));
        u32::try_from(count)
            .map_err(|_| observation_integrity_failure(HostCode::LabOperationResultInvalid))
    }

    /// One frame under the lease, fenced before and after as an element operation's: its entry
    /// is listed whether or not its fence held, and a fence that failed ends the operation. The
    /// frame after the last one listed is refused, `lab_operation_frame_limit_reached`. Workflow
    /// #522 S5 (`contracts/display-adapter.md` sections 9.3 and 11): what `by_frame` leaves to the
    /// frame it takes here, by the display and the rotation its capture recorded, as a run's frame
    /// takes it when it is captured: the insets the instance's declaration gives it, or (section 15)
    /// the factor stored for its shape. The kernel's frame gate reads it with them
    /// (`display_layout`, `read_back_safe_insets`) and its input leaves under them
    /// ([`Self::press`]). The refusal of the frame (the declaration's, `calibration_missing`) ends
    /// the operation with its code.
    fn capture_frame(&mut self) -> Result<ObservedFrame, RequestFailure> {
        self.clock_read()?;
        if self.frames.len() >= MAX_LAB_DECLARED_OPERATION_FRAMES {
            let count = self.frames.len() + 1;
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::LabOperationFrameLimitReached,
                    HostLocation::LockLabOperationCapture,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| {
                    outcome
                        .count(count)
                        .limit_count(MAX_LAB_DECLARED_OPERATION_FRAMES)
                }),
                RuntimeReceiptState::Failed,
                None,
            ));
        }
        let (completed, fence) = self.host.capture_lab_operation_frame(
            self.request,
            self.token,
            self.connection_id,
            self.run_links,
        )?;
        let observation = completed.observation.clone();
        self.frames.push(LabOperationFrameEntry {
            frame: LabOperationFrame {
                observation: observation.clone(),
                verified: completed.verified,
                lease_valid_after_capture: fence.is_ok(),
            },
            attempt: self.started_attempts,
            after_input: self.after_input,
            page: None,
        });
        self.last_capture = Some(completed);
        fence?;
        let captured = self.last_capture.as_ref().expect("the frame captured");
        let framed = self
            .host
            .lab_frame_rule(
                self.instance_id,
                self.by_frame,
                self.display_layout.as_ref(),
                (observation.width(), observation.height()),
                &captured.producer_geometry,
            )?
            .map_err(|refused| {
                RequestFailure::request(refused, RuntimeReceiptState::Failed, None)
            })?;
        if let Some(rule) = framed {
            self.display_layout = rule.layout;
            self.safe_insets = rule.safe_insets;
        }
        let png = read_projected_verified(self.host.artifacts.root(), observation.artifact())
            .map_err(observation_artifact_failure)?;
        let frame = Frame::from_png(png, capture_backend_name(observation.capture_backend()))
            .map_err(|_| {
                RequestFailure::request(
                    RuntimeHostError::request(
                        SharedCode::CaptureFrameInvalid,
                        HostLocation::LockLabOperationCapture,
                        RuntimeErrorCode::CaptureFailed,
                    ),
                    RuntimeReceiptState::Failed,
                    None,
                )
            })?;
        Ok(ObservedFrame {
            input_reference: observation
                .artifact()
                .frame_id
                .map(|frame_id| InputFrameReference {
                    frame_id,
                    width: observation.width(),
                    height: observation.height(),
                }),
            frame,
        })
    }

    /// An attempt's effect intent: the input binds to the frame the kernel captured last (the
    /// step's frame or its recheck's last), which becomes the attempt's input frame. Attempt 1's
    /// persists and verifies the prepared record before it returns, so before the kernel's input.
    fn effect_intent(
        &mut self,
        action: InputAction,
        sampling: Option<InputSamplingEvidence>,
        guard: ContainedTaskGuardOutcome,
    ) -> Result<(), RequestFailure> {
        action
            .validate()
            .map_err(|_| lab_declared_state_failure(HostCode::ContainedTaskEffectInvalid))?;
        let invalid = lab_declared_state_invalid;
        let attempt = u32::try_from(self.attempts.len())
            .ok()
            .and_then(|count| count.checked_add(1))
            .ok_or_else(invalid)?;
        let index = self.frames.len().checked_sub(1).ok_or_else(invalid)?;
        let input_frame_index = u32::try_from(index).map_err(|_| invalid())?;
        let entry = &mut self.frames[index];
        entry.attempt = attempt;
        entry.after_input = false;
        let input_frame = entry.frame.clone();
        let guard = lab_guard_outcome(guard);
        if attempt == 1 {
            self.prepared.operation = Some(LabDeclaredOperation {
                phase_id: self.declared.phase_id.clone(),
                from_page: self.declared.from_page.clone(),
                destination_pages: self.declared.destination_pages.clone(),
                max_attempts: self.declared.max_attempts,
                recheck_frames: self.recheck_frames()?,
                guard: guard.clone(),
                sampling: sampling.clone(),
            });
            self.prepared.before_frame = Some(input_frame);
            self.prepared.action = Some(action.clone());
            match self.host.persist_lab_prepared(
                &self.prepared,
                (self.links.clone(), self.artifact_links.clone()),
            ) {
                Ok(reference) => self.prepared_artifact = Some(reference),
                Err(failure) => {
                    self.prepared_unwritten = true;
                    return Err(failure);
                }
            }
        }
        self.attempts.push(LabOperationAttempt {
            attempt,
            input_frame_index,
            guard,
            action,
            sampling,
            input_returned: false,
            input_action_id: None,
            input_intent: None,
            input_event: None,
            effect: EffectDisposition::NotPerformed,
            end_page: None,
        });
        Ok(())
    }

    /// The current attempt's input through the Lab lease, as an element operation presses: the
    /// handset keepalive first (decision Q4), then `HostShared::input` with the frame the kernel
    /// bound it to. Its intent and outcome are read from after the previous attempt's events
    /// (after the prepared record for attempt 1). A frame other than the one captured last fails
    /// the operation with `contained_task_effect_frame_identity_mismatch` (ISO-2b: non-fatal).
    /// Workflow #392 DA-5ab (it replaces DA-3 fix 1's refusal): an input on a frame of another
    /// size than the package's base leaves under that frame's map ([`lab_sent_action`]). Workflow
    /// #392 DA-2b-C1: the map built with the rule the kernel read the frame under.
    fn press(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), RequestFailure> {
        self.clock_read()?;
        let invalid = lab_declared_state_invalid;
        let index = self.attempts.len().checked_sub(1).ok_or_else(invalid)?;
        let prepared_sequence = self
            .prepared_artifact
            .as_ref()
            .map(|prepared| prepared.verified.sequence)
            .ok_or_else(invalid)?;
        let reference = frame.map(|frame| frame.reference());
        let last_frame = self
            .frames
            .last()
            .and_then(|entry| entry.frame.observation.artifact().frame_id);
        if reference.is_some_and(|reference| Some(reference.frame_id) != last_frame) {
            return Err(lab_declared_state_failure(
                HostCode::ContainedTaskEffectFrameIdentityMismatch,
            ));
        }
        // Workflow #392 DA-5ab: the kernel made the input in the package's base; on a frame of
        // another size it leaves through the run's own exit, its points inside the device boxes
        // of the boxes the attempt drew them in, or the operation fails with nothing sent.
        // Workflow #522 S4c: with the anchor each sampling region carries, as a run's exit reads it.
        let (boxes, anchors) = actingcommand_display_adapter::sampled_input_boxes(
            self.attempts[index].sampling.as_ref(),
        );
        let sent = lab_sent_action(
            self.base,
            self.display_layout.as_ref(),
            self.safe_insets,
            &self.frames.last().ok_or_else(invalid)?.frame,
            &action,
            (&boxes, &anchors),
        )?;
        self.host.device_state_keepalive(
            self.instance_id,
            self.instance_alias,
            self.token,
            self.connection_id,
            false,
        )?;
        let (returned, input_failure) = match self.host.input(
            self.request,
            self.token,
            &sent,
            self.connection_id,
            self.provenance,
            RuntimeInputContext {
                run_links: self.run_links,
                source_step_action_id: None,
                before_frame_id: reference.map(|reference| reference.frame_id),
                input_frame: reference,
                input_control: None,
                live: None,
            },
        ) {
            Ok((success, _)) => (success.terminal, None),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                return Err(failure);
            }
            Err(failure) => (failure.terminal, Some(failure)),
        };
        let floor = index
            .checked_sub(1)
            .and_then(|previous| self.attempts.get(previous))
            .and_then(|previous| previous.input_event.or(previous.input_intent))
            .map_or(prepared_sequence, |event| event.sequence);
        let refused_unsent = input_failure.as_ref().is_some_and(refused_before_intent);
        let evidence = self.host.resolve_lab_input(
            &LabInputIdentity {
                request_id: self.prepared.request_id,
                correlation_id: self.prepared.correlation_id,
                instance_id: self.prepared.instance_id,
                lease_id: self.prepared.lease_id,
                action: Some(action.event_action()),
            },
            (floor, floor),
            returned,
            input_failure.is_some(),
            refused_unsent,
        );
        let attempt = &mut self.attempts[index];
        attempt.input_returned = true;
        attempt.effect = EffectDisposition::Indeterminate;
        let evidence = match evidence {
            Ok(evidence) => evidence,
            Err(mut evidence_failure) => {
                if let Some(original_failure) = input_failure {
                    evidence_failure.error =
                        Box::new(evidence_failure.error.as_ref().clone().with_native_detail(
                            format!(
                                "input_failure={}; evidence_failure={}",
                                original_failure.error.code(),
                                evidence_failure.error.code(),
                            ),
                        ));
                    evidence_failure.terminal = original_failure.terminal;
                }
                return Err(evidence_failure);
            }
        };
        // #402 HS-5e: an attempt whose input an iOS handset's own check refused before its intent
        // never reached its input.
        if evidence.not_reached {
            attempt.input_returned = false;
            attempt.effect = EffectDisposition::NotPerformed;
        }
        attempt.input_action_id = evidence.action_id;
        attempt.input_intent = evidence.intent;
        attempt.input_event = evidence.event;
        if let Some(effect) = evidence.effect {
            attempt.effect = effect;
        }
        if let Some(failure) = input_failure {
            return Err(failure);
        }
        if attempt.input_event.is_none() {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::LabInputOutcomeMissing,
                    HostLocation::ResolveLabInputEvidence,
                    RuntimeErrorCode::BackendOperationFailed,
                ),
                RuntimeReceiptState::Failed,
                None,
            ));
        }
        Ok(())
    }
}

// STORE-FG-2 (review L5): a declared operation's run never asks a store's admission (the kernel
// asks only a package's own run), so this runtime does not override `admit_store_foreground`.
impl ContainedTaskRuntime for LabOperationRuntime<'_> {
    type Error = RequestFailure;

    fn classify_error(error: &Self::Error) -> ContainedTaskRuntimeErrorClass {
        if error.poison_runtime || error.error.is_fatal() {
            ContainedTaskRuntimeErrorClass::Fatal
        } else {
            ContainedTaskRuntimeErrorClass::Nonfatal
        }
    }

    /// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): the display layout rule
    /// a run of the instance maps its frames under, settled at the operation's admission (section
    /// 15: under a rule by `calibrated`, by the frame the kernel captured last): the
    /// kernel's frame gate reads every frame of the operation under it, as a run's, and draws its
    /// input in the base; the input leaves under the same rule ([`Self::press`]).
    fn display_layout(&self) -> Option<&actingcommand_contract::StandardPackDisplayLayout> {
        self.display_layout.as_ref()
    }

    /// Workflow #392 DA-2b-C1 fix round 1 (`contracts/display-adapter.md` section 11): the safe
    /// area's insets the operation's frames, read back from their pictures, take under that rule,
    /// settled with it: the insets a run's frames of the instance take (an emulator that declares
    /// no device model: 0). Workflow #522 S5: an instance that declares a model, those its
    /// declaration gives the frame the kernel captured last ([`Self::capture_frame`]), which the
    /// kernel reads at once.
    fn read_back_safe_insets(&self) -> Option<actingcommand_contract::CaptureInsets> {
        self.safe_insets
    }

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        let stage = if self.after_input {
            LabOperationStage::AfterFrame
        } else {
            LabOperationStage::BeforeFrame
        };
        let captured = self.capture_frame();
        self.staged(stage, captured)
    }

    fn committed_input_frame(
        &mut self,
        reference: InputFrameReference,
    ) -> Result<Option<InputFrameContext>, Self::Error> {
        self.host
            .execution()?
            .resolve_input_frame(self.instance_alias, reference)
            .map(Some)
            // ISO-2 (#419, ISO-M rows A05, E16): a resolve refused by the instance's session
            // fails only this operation.
            .map_err(|error| {
                RequestFailure::frame_handoff(
                    HostLocation::ResolveCommittedInputFrame,
                    &error,
                    Some(self.instance_id),
                )
            })
    }

    /// Decision Q9: attempt 1 draws from the request's seed, or from one derived from the
    /// request; attempt k > 1 from (that seed, k).
    fn action_seed(
        &mut self,
        _step_index: u32,
        _operation_label: &str,
    ) -> Result<Option<u64>, Self::Error> {
        let first = match self.first_seed {
            Some(first) => first,
            None => {
                let first = match self.seed {
                    Some(seed) => seed,
                    None => {
                        contained_task_sampling_seed(&("lab_operation/action", self.request_id))
                            .map_err(RequestFailure::poison_without_terminal)?
                    }
                };
                self.first_seed = Some(first);
                first
            }
        };
        if self.started_attempts <= 1 {
            return Ok(Some(first));
        }
        contained_task_sampling_seed(&("lab_operation/attempt", first, self.started_attempts))
            .map(Some)
            .map_err(RequestFailure::poison_without_terminal)
    }

    /// The `touch.sampling` keys in effect, as a run's step reads them.
    fn touch_sampling(&mut self) -> Result<Option<TouchSampling>, Self::Error> {
        let touch = self
            .host
            .touch_config()
            .map_err(RequestFailure::poison_without_terminal)?;
        Ok(Some(TouchSampling {
            sigma_ratio_milli: touch.sigma_ratio_milli,
            max_redraws: touch.max_redraws,
            candidate_count: touch.candidate_count,
        }))
    }

    /// Decision Q1: the instance's landing history, shared with runs, chooses where the press
    /// lands and records it.
    fn choose_touch_candidate(
        &mut self,
        region: &InputSamplingRegion,
        candidates: &[(i32, i32)],
    ) -> Result<usize, Self::Error> {
        self.host
            .choose_touch_candidate(self.instance_alias, region, candidates)
            .map_err(RequestFailure::poison_without_terminal)
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        let pressed = self.press(action, frame);
        self.staged(LabOperationStage::Input, pressed)
    }

    /// The page the kernel matched on the frame it captured last, that frame's entry's `page`.
    fn record_page_evaluations(
        &mut self,
        _phase: &'static str,
        results: &actingcommand_page_detector::PageBatchResult,
        _timing: Option<ContainedTaskEvaluationTiming>,
    ) -> Result<(), Self::Error> {
        if let Ok(outcomes) = results {
            let mut matched = outcomes
                .iter()
                .filter_map(|outcome| outcome.result.as_ref().ok())
                .filter(|evaluation| evaluation.matched);
            if let (Some(page), None) = (matched.next(), matched.next())
                && let Some(entry) = self.frames.last_mut()
            {
                entry.page = Some(page.page_id.clone());
            }
        }
        Ok(())
    }

    fn sampling_supported(&self) -> bool {
        true
    }

    /// A cancellation of the operation (a fatal, a shutdown, a lost lease) under its own code.
    fn candidate_sampling_checkpoint(&mut self) -> Result<(), Self::Error> {
        self.host
            .validate_lab_arrival_token(self.request, self.token, self.connection_id)
    }

    /// The configured observe-only retries at the factor 1000, without extra rounds or a
    /// pre-input wait. SCAN-MEASURED: with the scan margin in effect, as a run's step takes it
    /// ([`lab_step_pacing`]).
    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        self.host
            .lab_step_pacing()
            .map_err(RequestFailure::poison_without_terminal)
    }

    fn monotonic_now(&mut self) -> Instant {
        match self.host.kernel_instant() {
            Ok(now) => now,
            Err(error) => {
                if self.clock_failure.is_none() {
                    self.clock_failure = Some(error);
                }
                self.host.clock_origin_instant
            }
        }
    }

    /// No owner or instance lock is held while the kernel waits.
    fn pause(&mut self, duration: Duration) {
        self.host.kernel_pause(duration);
    }

    /// Design §2.3 "Traces": `StepStarted` begins an attempt, `EffectIntent` records it (attempt
    /// 1's persists the prepared record), `EffectCompleted` marks the frames after its input,
    /// `StepFinished` gives its end page; no other trace writes anything.
    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        self.clock_read()?;
        match trace {
            ContainedTaskTrace::StepStarted { .. } => {
                self.started_attempts = self
                    .started_attempts
                    .checked_add(1)
                    .ok_or_else(lab_declared_state_invalid)?;
                self.after_input = false;
                if self.started_attempts == 1 {
                    self.recheck_from = Some(self.frames.len());
                }
                Ok(())
            }
            ContainedTaskTrace::EffectIntent {
                action,
                sampling,
                guard,
                ..
            } => self.effect_intent(action, sampling, guard),
            ContainedTaskTrace::EffectCompleted { .. } => {
                self.after_input = true;
                Ok(())
            }
            ContainedTaskTrace::StepFinished { page_label, .. } => {
                if usize::try_from(self.started_attempts)
                    .is_ok_and(|started| started == self.attempts.len())
                    && let Some(attempt) = self.attempts.last_mut()
                {
                    attempt.end_page = (page_label != UNRECOGNIZED_STEP_PAGE).then_some(page_label);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// The kernel's guard decision as LR-10 records it.
fn lab_guard_outcome(guard: ContainedTaskGuardOutcome) -> LabGuardOutcome {
    match guard {
        ContainedTaskGuardOutcome::TrustedCoordinate => LabGuardOutcome::TrustedCoordinate,
        ContainedTaskGuardOutcome::Passed {
            page_label,
            target_id,
            target_kind,
        } => LabGuardOutcome::Passed {
            page_id: page_label,
            target_id,
            target_kind,
        },
    }
}

/// LR-10 (design §3.2): `performed` if an attempt performed, else `indeterminate` if one was,
/// else `not_performed`.
fn aggregate_effect(attempts: &[LabOperationAttempt]) -> EffectDisposition {
    let any = |effect: EffectDisposition| attempts.iter().any(|attempt| attempt.effect == effect);
    if any(EffectDisposition::Performed) {
        EffectDisposition::Performed
    } else if any(EffectDisposition::Indeterminate) {
        EffectDisposition::Indeterminate
    } else {
        EffectDisposition::NotPerformed
    }
}

/// The device's name of the capture backend the Runtime recorded a frame from (#411 A56: also
/// the recovery ladder's, for the frame its recheck reads back).
pub(super) fn capture_backend_name(backend: RuntimeCaptureBackend) -> CaptureBackendName {
    match backend {
        RuntimeCaptureBackend::AdbScreencap => CaptureBackendName::AdbScreencap,
        RuntimeCaptureBackend::AdbScreencapEncode => CaptureBackendName::AdbScreencapEncode,
        RuntimeCaptureBackend::AdbScreencapRawGzip => CaptureBackendName::AdbScreencapRawGzip,
        RuntimeCaptureBackend::DroidcastRaw => CaptureBackendName::DroidcastRaw,
        RuntimeCaptureBackend::NemuIpc => CaptureBackendName::NemuIpc,
        RuntimeCaptureBackend::Scrcpy => CaptureBackendName::Scrcpy,
        RuntimeCaptureBackend::AcibScreenCapture => CaptureBackendName::AcibScreenCapture,
        RuntimeCaptureBackend::Acipb => CaptureBackendName::Acipb,
    }
}

/// The kernel's refusal of a declared operation's package or id at admission, before any lease:
/// its code and the values it carries.
fn lab_declared_admission_error(error: ContainedTaskError) -> RuntimeHostError {
    let mut refused = RuntimeHostError::relayed_request(
        error.code().as_str(),
        HostLocation::AdmitLabOperation.as_str(),
        RuntimeErrorCode::InvalidRequest,
    );
    if error.has_values() {
        let values = error.outcome();
        refused =
            refused.with_outcome_values(|_| values.operation(HostLocation::AdmitLabOperation));
    }
    refused
}

/// The kernel's failure of a declared operation's run, as the Lab operation's failure: its code
/// and the values it carries.
fn lab_kernel_failure(error: &ContainedTaskError) -> RequestFailure {
    let mut failed = RuntimeHostError::relayed_request(
        error.code().as_str(),
        ContractLocation::RunContainedTask.as_str(),
        RuntimeErrorCode::BackendOperationFailed,
    );
    if error.has_values() {
        let values = error.outcome();
        failed =
            failed.with_outcome_values(|_| values.operation(ContractLocation::RunContainedTask));
    }
    if let Some(detail) = error.detail() {
        failed = failed.with_native_detail(detail.to_owned());
    }
    RequestFailure::request(failed, RuntimeReceiptState::Failed, None)
}

/// Design §4: an operation whose failure decision asked for recovery, which the Lab does not run,
/// answers that failure's code.
fn lab_recovery_failure(reason: ContainedTaskCode) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::relayed_request(
            reason.as_str(),
            ContractLocation::RunContainedTask.as_str(),
            RuntimeErrorCode::BackendOperationFailed,
        ),
        RuntimeReceiptState::Failed,
        None,
    )
}

/// SCAN-MEASURED (`contracts/runtime-config.md`, "A scan's need from what it measured", "When it
/// takes effect"): the pacing of each step of a Lab operation under `config`, the configuration in
/// effect: its observe-only retries at the factor 1000, without extra rounds or a pre-input wait,
/// and `execution.scan.measured_margin_milli`, read as a run's step reads it, so that the Lab
/// checks a scan's later viewports as the instance's runs do. A value that does not read is the
/// configuration's refusal, never read as no margin.
pub(super) fn lab_step_pacing(
    config: &actingcommand_runtime_config::EffectiveConfig,
) -> Result<StepPacing, actingcommand_runtime_config::ConfigFailure> {
    Ok(StepPacing::new(config.sample_timeout_retries()?)
        .with_scan_margin_milli(config.scan_measured_margin_milli()?))
}

#[cfg(test)]
mod tests {
    use super::lab_step_pacing;
    use actingcommand_contract::{
        ConfigParameter, ConfigParameterSource, FactScalar, RuntimeConfigManifest,
    };
    use actingcommand_runtime_config::EffectiveConfig;
    use actingcommand_runtime_config::execution::SCAN_MEASURED_MARGIN_MILLI;

    // SCAN-MEASURED (`contracts/runtime-config.md`, "A scan's need from what it measured", "When
    // it takes effect"): each step of a Lab operation is paced with the scan margin in effect, as a
    // run's step is: the defaults file's 1500 under the shipped configuration, 3000 where the
    // configuration sets it; its observe-only retries stay the configuration's.
    #[test]
    fn scan_measured_a_lab_operations_step_takes_the_margin_in_effect() {
        let shipped = EffectiveConfig::default();
        let pacing = lab_step_pacing(&shipped).expect("the shipped configuration reads");
        assert_eq!(pacing.scan_margin_milli, Some(1_500));
        assert_eq!(
            Ok(pacing.sample_timeout_retries),
            shipped.sample_timeout_retries()
        );

        let set = EffectiveConfig::from_manifest(&RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters: vec![ConfigParameter {
                key: SCAN_MEASURED_MARGIN_MILLI.to_owned(),
                value: FactScalar::Integer(3_000),
                source: ConfigParameterSource::Explicit,
                settable: true,
            }],
        })
        .expect("the key is in the key table");
        assert_eq!(
            lab_step_pacing(&set).map(|pacing| pacing.scan_margin_milli),
            Ok(Some(3_000))
        );
    }
}
