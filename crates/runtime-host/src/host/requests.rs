// SPDX-License-Identifier: AGPL-3.0-only

use super::facts::FactPublicationPurpose;
use super::failure_scope::Contained;
use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::ipc::{FrameRead, FrameStart, encode_frame_body, read_started_frame, wait_frame_start};
use actingcommand_contract::outcome::{Code, Location};
use actingcommand_contract::{
    ChannelBinding, InterfaceBlock, InterfaceClass, RuntimeChannel, RuntimeEventBatch,
    SubscriptionCursor,
};
use actingcommand_scheduler::codes::SchedulerCode;
use std::net::TcpStream;
use std::panic::{AssertUnwindSafe, catch_unwind};

impl HostShared {
    #[cfg(test)]
    pub(super) fn process_request(
        &self,
        request: &RuntimeRequest,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<RuntimeReceipt> {
        let receipt = self.process_request_observed(
            request,
            connection_id,
            None,
            MaterialReadContext::for_request(request, DEFAULT_RUNTIME_MAX_FRAME_BYTES)?,
        )?;
        if matches!(
            request.operation(),
            RuntimeOperation::LiveViewControl {
                action: actingcommand_contract::LiveViewControlAction::TakeOver {}
                    | actingcommand_contract::LiveViewControlAction::TakeOverVideo {},
                ..
            }
        ) && receipt.state() == RuntimeReceiptState::Completed
        {
            self.direct_control_for_test(connection_id, request.request_id())?;
        }
        Ok(receipt)
    }

    pub(super) fn process_request_observed(
        &self,
        request: &RuntimeRequest,
        connection_id: ConnectionId,
        timing: Option<&mut ConnectionTiming>,
        material: Option<MaterialReadContext>,
    ) -> RuntimeHostResult<RuntimeReceipt> {
        // Workflow #389 U-2 (model section 3.1): the door knows the connection's channel, tags
        // the request and its receipt with it and hands the request on. It refuses by channel
        // only on `ui`, by the UI list (Workflow #434 LAB-6S3, `ui_gate`), and never by Lab
        // option.
        let channel = self.door_channel(request, connection_id)?;
        // Workflow #434 LAB-6S2-M (contracts/lab-two-entries.md §2.4, the map M): on a `lab`
        // binding that declares a word, everything that reads the request's channel (the command
        // record's channel and `via`, the package debug record's, the settings row's channel)
        // reads the binding that program had on 0.12.58, by the request's envelope; every other
        // binding is its own. The envelope itself is untouched. M leaves `ui` as it is and never
        // yields it, so the UI gate judges exactly the connections bound to `ui`.
        let recorded = channel.map(|binding| binding.recorded(request.source()));
        let receipt =
            self.process_request_at_door(request, recorded, connection_id, timing, material)?;
        // A BindChannel's receipt carries the binding it made. Workflow #434 LAB-6S2-M (§4.3, the
        // receipt rule R): every other request's receipt carries, for an envelope from the Lab,
        // the connection's binding with its word (LAB-6S1a), and for any other client envelope the
        // recorded binding, without a word; both are the connection's binding when it declared
        // none.
        let answered = if matches!(request.operation(), RuntimeOperation::BindChannel { .. }) {
            self.connection_channel(connection_id)?
        } else if request.source() == EventSource::Lab {
            channel
        } else {
            recorded
        };
        Ok(receipt.with_channel(answered))
    }

    /// The channel the door tags `request` with: its connection's binding. Until U-6 a
    /// connection that has not bound is bound at its first request other than the handshake,
    /// from that request's envelope source (model section 3.2, transition): `Ui` → `ui`, `Lab` →
    /// `lab`, `Cli` and `Adapter` → `cli`. The recorded value is always one of the four; the
    /// handshake of a connection not bound yet has none.
    fn door_channel(
        &self,
        request: &RuntimeRequest,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<Option<ChannelBinding>> {
        let mut channels = lock(
            &self.connection_channels,
            HostLocation::ReadConnectionChannel,
        )?;
        if let Some(binding) = channels.get(&connection_id) {
            return Ok(Some(*binding));
        }
        if request.operation().kind().interface_class().block == InterfaceBlock::Handshake {
            return Ok(None);
        }
        let channel = match request.source() {
            EventSource::Ui => RuntimeChannel::Ui,
            EventSource::Lab => RuntimeChannel::Lab,
            EventSource::Cli | EventSource::Adapter => RuntimeChannel::Cli,
            // The envelope check refuses every other source before any handler runs.
            EventSource::Runtime
            | EventSource::Scheduler
            | EventSource::Device
            | EventSource::System => return Ok(None),
        };
        let binding = ChannelBinding::new(channel);
        channels.insert(connection_id, binding);
        Ok(Some(binding))
    }

    /// The channel `connection_id` is bound to, if it is (Workflow #389 U-2).
    pub(super) fn connection_channel(
        &self,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<Option<ChannelBinding>> {
        Ok(lock(
            &self.connection_channels,
            HostLocation::ReadConnectionChannel,
        )?
        .get(&connection_id)
        .copied())
    }

    pub(super) fn process_request_at_door(
        &self,
        request: &RuntimeRequest,
        channel: Option<ChannelBinding>,
        connection_id: ConnectionId,
        mut timing: Option<&mut ConnectionTiming>,
        material: Option<MaterialReadContext>,
    ) -> RuntimeHostResult<RuntimeReceipt> {
        // Workflow #378 A6a (model section 2.3): a latched host answers every later request by
        // the latching condition, under `runtime_halted` unless the condition is fatal.
        if let Some(error) = self.fatal.answer()? {
            return runtime_failure_receipt(
                request,
                RuntimeReceiptState::Failed,
                None,
                error.receipt_outcome_latched(true),
            );
        }
        let validated = match request.validate() {
            Ok(validated) => validated.with_channel(channel),
            Err(error) => {
                // Workflow #378 A4 (model section 7.2, L3): the denied receipt carries its
                // refusal, the contract's validation code, over `invalid_request`.
                return runtime_failure_receipt(
                    request,
                    RuntimeReceiptState::Denied,
                    None,
                    RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                        .receipt_outcome(Some(error.code()), None),
                );
            }
        };
        // Workflow #434 LAB-6S3 (contracts/lab-two-entries.md §2.3 step 5): the gate's decision
        // on a connection bound to `ui`, before any work begins; every other connection passes.
        let refusal = super::ui_gate::ui_refusal(request.operation(), validated.channel());
        let _work = if refusal.is_some() || Self::request_is_lifecycle_control(request.operation())
        {
            None
        } else {
            match self.begin_request(request.operation())? {
                Some(work) => Some(work),
                None => {
                    return runtime_error_receipt(
                        request,
                        RuntimeReceiptState::Denied,
                        None,
                        RuntimeErrorProjection::new(RuntimeErrorCode::RuntimeUnavailable, false),
                    );
                }
            }
        };
        let dispatched = match refusal {
            Some(refusal) => Err(self.refuse_on_ui(request, &validated, &refusal)),
            None => {
                if let Some(timing) = timing.as_deref_mut() {
                    // What this thread waited for before this request is none of its own.
                    super::request_timing::take_lock_waited();
                    timing.validated_dispatch.begin();
                }
                let dispatched = self.process_validated(
                    request,
                    &validated,
                    connection_id,
                    timing.as_deref_mut(),
                    material,
                );
                if let Some(timing) = timing {
                    timing.validated_dispatch.finish(dispatched.is_ok());
                    timing.lock_waited_micros = super::request_timing::take_lock_waited();
                }
                dispatched
            }
        };
        match dispatched {
            Ok(success) => success.into_receipt(request),
            Err(mut failure) => {
                // ISO-M (#419) R0.5: the request door, also the direct run's boundary. A failure
                // that would stop the Runtime goes to the one decision point, against the instance
                // the request is bound to: only a `Global` failure latches; an `Instance` one
                // fences that instance and the request fails with the fence's failure.
                if failure.poison_runtime {
                    let boundary_instance = self.request_instance(request.operation())?;
                    let links = validated.event_links(None, None, None);
                    match self.contain_failure(
                        (*failure.error).clone(),
                        boundary_instance,
                        links,
                    )? {
                        Contained::Latched(error) => *failure.error = error,
                        Contained::Fenced(error) | Contained::Failed(error) => {
                            *failure.error = error;
                            failure.poison_runtime = false;
                        }
                    }
                }
                #[cfg(test)]
                {
                    lock(
                        &self.failure_outcomes_for_test,
                        crate::codes::test_spellings::TestLocation::RecordFailureDetailForTest,
                    )?
                    .insert(request.request_id(), failure.error.outcome());
                    lock(
                        &self.failure_details_for_test,
                        crate::codes::test_spellings::TestLocation::RecordFailureDetailForTest,
                    )?
                    .insert(
                        request.request_id(),
                        failure.error.native_detail().map(str::to_owned),
                    );
                }
                // #411 A54: `host_halted` is true only when the Runtime latched, not because the
                // failure was severe for this request. A direct contained run's receipt keeps its
                // failure's severity: the client reads it to know whether the run kept its fields
                // report, which the host aborts for a fatal failure. ISO-2: a capture of its
                // instance's dead session (ISO-M row A01) and a failed geometry read (A03) fail
                // the run non-fatally; a fatal input failure (E02) keeps its severity and
                // latches nothing.
                let outcome = if matches!(
                    request.operation(),
                    RuntimeOperation::RunContainedTask { .. }
                ) {
                    failure.error.receipt_outcome()
                } else {
                    failure
                        .error
                        .receipt_outcome_latched(self.fatal.current()?.is_some())
                };
                if let Some(rejection) = failure.error.resource_declaration().cloned() {
                    let rejected = if let Some(event) =
                        failure.error.lifecycle.resource_declaration_event
                    {
                        event
                    } else {
                        let links = validated.event_links(None, None, None);
                        let event = self.append_event_raw(
                            EventSeverity::Warning,
                            EventSource::Runtime,
                            OriginModule::Runtime,
                            EventActor::Runtime,
                            links.clone(),
                            RuntimePayloadDraft::resource_declaration_rejected(rejection.clone()),
                        )?;
                        self.record_required_failure(&failure.error, &event, links)?;
                        terminal(&event)
                    };
                    failure.terminal.get_or_insert(rejected);
                    return runtime_failure_receipt(
                        request,
                        failure.state,
                        failure.terminal,
                        outcome,
                    )?
                    .with_resource_declaration(rejection, rejected)
                    .map_err(|_| receipt_error());
                }
                // Workflow #308 RT-S1a: a refused resource target document is answered with
                // its field position and records nothing.
                if let Some(rejection) = failure.error.resource_targets_rejection().cloned() {
                    return runtime_failure_receipt(
                        request,
                        failure.state,
                        failure.terminal,
                        outcome,
                    )?
                    .with_resource_targets_rejection(rejection)
                    .map_err(|_| receipt_error());
                }
                runtime_failure_receipt(request, failure.state, failure.terminal, outcome)
            }
        }
    }

    fn process_validated(
        &self,
        request: &RuntimeRequest,
        validated: &ValidatedRuntimeRequest<'_>,
        connection_id: ConnectionId,
        timing: Option<&mut ConnectionTiming>,
        material: Option<MaterialReadContext>,
    ) -> Result<OperationSuccess, RequestFailure> {
        match request.operation() {
            RuntimeOperation::ReadMaterial { request } => self.read_material(
                validated,
                request,
                material.ok_or_else(|| {
                    RequestFailure::poison_without_terminal(protocol_error(
                        HostLocation::MaterialReadContextMissing,
                    ))
                })?,
            ),
            RuntimeOperation::RequestShutdown { target } => {
                self.request_shutdown(validated, *target)
            }
            RuntimeOperation::Health => Ok(OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: None,
                result: RuntimeResult::Health {
                    owner_epoch: self.owner_epoch,
                },
                failure_outcome: None,
            }),
            RuntimeOperation::Status {
                with_pending_move,
                with_pause_expiry,
                with_handset_bindings,
                with_standby,
            } => self.control_plane_status(
                validated.channel(),
                *with_pending_move,
                *with_pause_expiry,
                *with_handset_bindings,
                *with_standby,
            ),
            RuntimeOperation::DiscoverInstances => self.discover_instances(validated),
            RuntimeOperation::ProjectInterface { request } => self.project_interface(request),
            RuntimeOperation::ProjectPolicyInputIdentity {
                as_of_ledger_position,
            } => {
                if let Some(timing) = timing {
                    timing.policy_identity_projection.begin();
                    let projected = self.project_policy_input_identity(*as_of_ledger_position);
                    timing.policy_identity_projection.finish(projected.is_ok());
                    projected
                } else {
                    self.project_policy_input_identity(*as_of_ledger_position)
                }
            }
            RuntimeOperation::MonitorStatus => self.monitor_status(),
            // Workflow #385 P-m (register §1.61 W15): the shadow measurement's status, a general
            // read from memory that records nothing.
            RuntimeOperation::PerformanceStatus { with_ledger_check } => {
                self.performance_status_read(*with_ledger_check)
            }
            // Workflow #384 D2-S5 (register §1.68): the fact refresh's waiting keys, a general
            // read from memory that records nothing.
            RuntimeOperation::FactRefreshStatus => self.fact_refresh_status_read(request),
            // Workflow #386 SR-6b, MCP-19a (register §1.143): the latest evaluation's not-run
            // explanation, a general read from the policy host's memory that records nothing.
            RuntimeOperation::ScheduleExplanation {
                instance,
                candidates,
                with_paused_tasks,
            } => self.schedule_explanation_read(
                request,
                instance.as_deref(),
                *candidates,
                *with_paused_tasks,
            ),
            // Workflow #421 INST-2 (#421 deploy design §4): the Runtime's report of its own
            // start, a general read from memory that records nothing.
            RuntimeOperation::StartReport { with_timings } => self.start_report_read(*with_timings),
            RuntimeOperation::RuntimeFactSnapshot { key_prefixes } => {
                // Workflow #429 R-4 (register §1.239): with the settings' version now, read with
                // the snapshot under the settings' gate. FACT-PREFIX (`runtime-client` 27): with
                // `key_prefixes`, only the records whose key starts with one of them, kept under
                // the fact write gate, and the store's count before them as `records_total`.
                let (snapshot, config_version, total) = self
                    .runtime_fact_snapshot_versioned(key_prefixes.as_deref())
                    .map_err(|error| {
                        if error.is_fatal() {
                            RequestFailure::poison_without_terminal(error)
                        } else {
                            RequestFailure::request(error, RuntimeReceiptState::Denied, None)
                        }
                    })?;
                let result = RuntimeResult::RuntimeFactSnapshot {
                    snapshot,
                    config_version: Some(config_version),
                    records_total: key_prefixes
                        .as_ref()
                        .map(|_| u32::try_from(total).unwrap_or(u32::MAX)),
                };
                // Workflow #308 5d-1: a store whose reply exceeds one IPC frame is refused
                // here instead of failing the frame write; paged reads are a follow-up. FACT-PREFIX:
                // a read by prefixes is measured after the prefixes kept their records, and refused
                // alike when it still passes the frame.
                let reply_bytes = RuntimeReceipt::success(
                    request,
                    RuntimeReceiptState::Completed,
                    None,
                    result.clone(),
                )
                .ok()
                .and_then(|receipt| serde_json::to_vec(&receipt).ok())
                .ok_or_else(|| RequestFailure::poison_without_terminal(receipt_error()))?
                .len();
                if reply_bytes > self.maximum_frame_bytes {
                    return Err(RequestFailure::request(
                        RuntimeHostError::request(
                            HostCode::RuntimeFactSnapshotTooLargeForFrame,
                            HostLocation::ReadRuntimeFactSnapshot,
                            RuntimeErrorCode::InvalidRequest,
                        )
                        .with_native_detail(format!(
                            "reply is {reply_bytes} bytes; one frame carries at most {} bytes",
                            self.maximum_frame_bytes
                        )),
                        RuntimeReceiptState::Denied,
                        None,
                    ));
                }
                Ok(OperationSuccess {
                    state: RuntimeReceiptState::Completed,
                    terminal: None,
                    result,
                    failure_outcome: None,
                })
            }
            // Workflow #389 MCP-4 (register W2): one instance's facts, a general read that
            // records nothing.
            // Workflow #503 FACT-P: with one page of the view when the request asks for it.
            RuntimeOperation::InstanceFactSnapshot {
                instance,
                key_prefix,
                page,
            } => self.instance_fact_snapshot_read(
                request,
                instance,
                key_prefix.as_deref(),
                page.as_ref(),
            ),
            RuntimeOperation::ConfigureMonitor {
                instance_alias,
                policy,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.configure_monitor(request, validated, instance_alias, policy.clone())
            }
            RuntimeOperation::ClearMonitor { instance_alias } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.clear_monitor(request, validated, instance_alias)
            }
            RuntimeOperation::AcquireLease {
                instance_alias,
                holder_id,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.acquire_lease(RuntimeLeaseAcquisition {
                    request: validated,
                    request_id: request.request_id(),
                    instance_alias,
                    named: None,
                    holder_id: *holder_id,
                    connection_id,
                    run_links: None,
                    lease_ttl_ms: None,
                    kind: ClaimKind::ClientLease,
                })
            }
            RuntimeOperation::QueueLease {
                instance_alias,
                holder_id,
                policy,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.queue_lease(
                    (request, validated),
                    instance_alias,
                    *holder_id,
                    *policy,
                    connection_id,
                    None,
                )
            }
            RuntimeOperation::PollQueuedLease { queued_request_id } => {
                self.poll_queued_lease(validated, *queued_request_id, connection_id)
            }
            RuntimeOperation::CancelQueuedLease { queued_request_id } => {
                self.cancel_queued_lease(validated, *queued_request_id, connection_id)
            }
            RuntimeOperation::CancelContainedTask { task_request_id } => {
                self.cancel_contained_task(*task_request_id)
            }
            RuntimeOperation::RenewLease { token } => {
                self.require_physical_instance_id(token.instance_id())?;
                self.renew_lease(validated, request.request_id(), token, connection_id)
            }
            RuntimeOperation::ReleaseLease { token } => {
                self.require_physical_instance_id(token.instance_id())?;
                self.release_lease(validated, request.request_id(), token, connection_id, None)
            }
            RuntimeOperation::ObserveReadonly { instance_alias } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.observe_readonly(request, validated, instance_alias)
            }
            RuntimeOperation::RecognizeArtifact {
                request: recognition,
            } => self.recognize_artifact(validated, recognition),
            RuntimeOperation::ObserveContainedPage {
                instance_alias,
                request: observation,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.observe_contained_page(request, validated, instance_alias, observation)
            }
            RuntimeOperation::RunContainedLabOperation {
                instance_alias,
                holder_id,
                request: operation,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.run_contained_lab_operation(
                    request,
                    validated,
                    instance_alias,
                    *holder_id,
                    operation,
                    connection_id,
                )
            }
            RuntimeOperation::CaptureSequence {
                instance_alias,
                spec,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.capture_sequence(request, validated, instance_alias, *spec)
            }
            RuntimeOperation::SafeReset {
                instance_alias,
                holder_id,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                let reset = self.safe_reset(
                    request,
                    validated,
                    instance_alias,
                    *holder_id,
                    connection_id,
                );
                // Workflow #191 ps2: the reset this connection owed after a cancelled contained
                // run has finished; an instance pause may now hand the device back.
                match self.settle_client_reset(instance_alias, connection_id) {
                    Ok(()) => reset,
                    Err(error) => Err(match reset {
                        Ok(_) => RequestFailure::poison_without_terminal(error),
                        Err(failure) => failure.replace_with_poison(error),
                    }),
                }
            }
            RuntimeOperation::ApplicationLifecycle {
                instance_alias,
                holder_id,
                action,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.application_lifecycle(
                    request,
                    validated,
                    instance_alias,
                    *holder_id,
                    *action,
                    connection_id,
                )
            }
            RuntimeOperation::ControlEmulatorInstance {
                instance_alias,
                action,
            } => {
                // Workflow #437 MAPP-1b: a member of a device group of several is refused first.
                self.refuse_emulator_control_of_group(instance_alias)?;
                self.require_physical_instance_alias(instance_alias)?;
                self.control_emulator_instance(
                    request,
                    validated,
                    instance_alias,
                    *action,
                    connection_id,
                )
            }
            // Workflow #191 ps1: an instance pause applies to physical instances only.
            RuntimeOperation::PauseScheduling {
                scope,
                pause_reason,
                drain_timeout_ms,
                pause_mode,
                expires_at_unix_ms,
            } => {
                if let Some(instance_alias) = scope.instance_alias() {
                    self.require_physical_instance_alias(instance_alias)?;
                }
                let paused = self.pause_scheduling(
                    validated,
                    scope,
                    pause_reason,
                    *drain_timeout_ms,
                    *pause_mode,
                    *expires_at_unix_ms,
                );
                // Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): a client's
                // pause of one instance takes it over from the scheduler, so whatever is done on
                // it next is no run's: its book stops (`takeover`) and no reading before the
                // pause ends opens a row. Nothing of it changes the pause's answer.
                if paused.is_ok()
                    && let Some(instance_alias) = scope.instance_alias()
                {
                    // Workflow #526 standby: whoever took it over may move its screen.
                    let taken = self.resolve_instance(instance_alias)?.instance_id();
                    self.note_device_acted(taken)
                        .map_err(RequestFailure::poison_without_terminal)?;
                    self.book_takeover(instance_alias, *expires_at_unix_ms, request.request_id());
                }
                paused
            }
            RuntimeOperation::ResumeScheduling {
                scope,
                expected,
                person_dealt_with,
            } => {
                if let Some(instance_alias) = scope.instance_alias() {
                    self.require_physical_instance_alias(instance_alias)?;
                }
                // SWITCH-ALERT (0.12.147): the resume ends the series of failed switches of the
                // instance it resumes (of every instance for the global scope). Fix round 1:
                // before the pause is lifted, so that no lease sweep tick between the lift and the
                // end finds the instance free and its series due; a resume refused below leaves
                // the series ended, the instance still paused.
                self.end_switch_failing_at_resume(scope)
                    .map_err(RequestFailure::poison_without_terminal)?;
                // #479 PERSON fix round 1: with `person_dealt_with` the resume also ends the
                // instance's wait for a person (`resume_scheduling`); without it no wait ends.
                let resumed = self.resume_scheduling(
                    request,
                    validated,
                    scope,
                    expected.as_ref(),
                    *person_dealt_with,
                    connection_id,
                )?;
                // Workflow #490 ENTRY-A: a pause set and lifted by a resume ends the entry block of
                // the instance it resumed (of every instance for the global scope).
                self.end_entry_blocks_at_resume(scope)
                    .map_err(RequestFailure::poison_without_terminal)?;
                // Workflow #526 rest quiet, fix round 1: whoever held the instance may have put an
                // application in front by hand, so a front the Runtime left down is not known now.
                let member = scope
                    .instance_alias()
                    .map(|instance_alias| self.resolve_instance(instance_alias))
                    .transpose()?
                    .map(|resumed| resumed.instance_id());
                self.front_after_pause(member)
                    .map_err(RequestFailure::poison_without_terminal)?;
                // Workflow #526 standby: nor is what a standby package left on its screen.
                self.note_acted_after_pause(member)
                    .map_err(RequestFailure::poison_without_terminal)?;
                // Workflow #522 BOOK-B2: a resume of one instance ends its takeover; no reading
                // before it opens a row of its book.
                if let Some(instance_alias) = scope.instance_alias() {
                    self.book_takeover_ended(instance_alias);
                }
                Ok(resumed)
            }
            // Workflow #317 sc3 (d): a manual reconnect and self-check of a physical instance.
            RuntimeOperation::SelfCheckInstance {
                instance_alias,
                accept_name,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.self_check_instance(
                    request,
                    validated,
                    instance_alias,
                    accept_name.as_deref(),
                    connection_id,
                )
            }
            // Workflow #390 DRILL-1: a person's drill of a physical instance's ladder.
            RuntimeOperation::DrillRecoveryLadder {
                instance_alias,
                mode,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.drill_recovery_ladder(request, validated, instance_alias, *mode)
            }
            // Workflow #432 AGT-1b: a person's test of the delivery to a registered channel. The
            // alias only names an instance in the message.
            RuntimeOperation::AgentWakeTest { to, instance_alias } => {
                if let Some(instance_alias) = instance_alias {
                    self.require_physical_instance_alias(instance_alias)?;
                }
                self.agent_wake_test(request, validated, to, instance_alias.as_deref())
            }
            RuntimeOperation::RunContainedTask {
                instance_alias,
                holder_id,
                request: task_request,
            } => {
                self.require_physical_instance_alias(instance_alias)?;
                self.run_contained_task(
                    request,
                    validated,
                    instance_alias,
                    *holder_id,
                    task_request,
                    connection_id,
                )
            }
            RuntimeOperation::Input {
                token,
                action,
                frame,
            } => self
                .input(
                    validated,
                    token,
                    action,
                    connection_id,
                    ExecutionBackendProvenance::PhysicalDevice,
                    RuntimeInputContext {
                        input_frame: *frame,
                        ..RuntimeInputContext::default()
                    },
                )
                .map(|(success, _)| success),
            RuntimeOperation::PublishFact { record } => {
                let event_id = self
                    .publish_facts(
                        actingcommand_contract::FactObservation {
                            records: vec![record.clone()],
                        },
                        Some(validated),
                        FactPublicationPurpose::Ordinary,
                    )
                    .map(|publication| publication.event_id)
                    .map_err(|error| {
                        if error.is_fatal() {
                            RequestFailure::poison_without_terminal(error)
                        } else {
                            RequestFailure::request(error, RuntimeReceiptState::Denied, None)
                        }
                    })?;
                Ok(OperationSuccess {
                    state: RuntimeReceiptState::Completed,
                    terminal: None,
                    result: RuntimeResult::FactPublished { event_id },
                    failure_outcome: None,
                })
            }
            RuntimeOperation::PublishFacts { observation } => {
                let event_id = self
                    .publish_facts(
                        observation.clone(),
                        Some(validated),
                        FactPublicationPurpose::Ordinary,
                    )
                    .map(|publication| publication.event_id)
                    .map_err(|error| {
                        if error.is_fatal() {
                            RequestFailure::poison_without_terminal(error)
                        } else {
                            RequestFailure::request(error, RuntimeReceiptState::Denied, None)
                        }
                    })?;
                Ok(OperationSuccess {
                    state: RuntimeReceiptState::Completed,
                    terminal: None,
                    result: RuntimeResult::FactPublished { event_id },
                    failure_outcome: None,
                })
            }
            RuntimeOperation::QueryEvents {
                query,
                profile,
                page,
            } => self.query_events(query, *profile, page),
            // Workflow #468 S4b (`runtime-client` 32; `read_events.rs`): one page of a window's
            // runs, read by the ledger's run index on its reader pool as a `QueryEvents` page is;
            // it records nothing.
            RuntimeOperation::QueryRuns { request } => self.query_runs(request),
            RuntimeOperation::SubscribeEvents { request } => self.subscribe_events(request),
            RuntimeOperation::RegisterDiagnosticSignature { definition } => {
                self.register_signature(validated, definition)
            }
            RuntimeOperation::MatchDiagnosticSignatures { request } => {
                self.match_signatures(validated, request)
            }
            RuntimeOperation::RetireDiagnosticSignature { registration } => {
                self.retire_signature(validated, registration)
            }
            RuntimeOperation::DebugPackage { request } => self.debug_package(validated, request),
            RuntimeOperation::ExportEvidence { request } => {
                self.export_evidence(validated, request)
            }
            RuntimeOperation::RecordAuthoringEvent { event } => {
                self.record_authoring_event(validated, event)
            }
            RuntimeOperation::RecordDebugEvent { event } => {
                self.record_debug_event(validated, event)
            }
            RuntimeOperation::ReleaseLabPin { target } => self.release_lab_pin(validated, *target),
            RuntimeOperation::RecordClientAction { action } => {
                self.record_client_action(request, validated, action)
            }
            RuntimeOperation::PrepareStrategicReport { request } => {
                self.prepare_strategic_report_ipc(validated, request.report(), request.evidence())
            }
            RuntimeOperation::ProjectPolicyForward { request } => {
                self.project_policy_forward_ipc(validated, request)
            }
            RuntimeOperation::AssessPredictiveMaintenance { query } => {
                self.assess_predictive_maintenance_ipc(query)
            }
            RuntimeOperation::CompileProposal { proposal } => self.compile_proposal(proposal),
            RuntimeOperation::PromoteProposal { proposal } => self.promote_proposal(proposal),
            // Workflow #455 T1-R: with `expected_version` the document is written only while the
            // instance's record is of that version (R-13c's check of this member; register
            // §1.213 R0-3 had it refused `not_implemented` until then); without it as before.
            RuntimeOperation::ApplyResourceTargets {
                document_json,
                expected_version,
            } => self.apply_resource_targets(
                validated,
                document_json,
                *expected_version,
                connection_id,
            ),
            RuntimeOperation::ResourceTargetView { instance_alias } => {
                self.resource_target_view(instance_alias)
            }
            // Workflow #387 D1b: a general instruction of the three counters. Workflow #429 R-4
            // (register §1.239): with `expected_version`, a compare-and-swap of the settings.
            RuntimeOperation::ConfigureSettings {
                changes,
                expected_version,
            } => self.configure_settings(
                request,
                validated,
                changes,
                *expected_version,
                connection_id,
            ),
            // Workflow #389 U-1: the contract has these shapes and later slices add the
            // behaviour (LoadPack and UnloadPack U-3; the upgrade state's two kinds went with
            // Workflow #434 LAB-6S4a). Until then each is refused and records nothing.
            // Workflow #389 U-2; Workflow #434 LAB-6S1a: the initiator a `lab` connection
            // declares is kept with its channel.
            RuntimeOperation::BindChannel {
                channel,
                via,
                initiator,
            } => self.bind_channel(
                connection_id,
                ChannelBinding::requested(*channel, *via, initiator.as_ref()),
            ),
            RuntimeOperation::LoadPack { .. } => Err(not_implemented(HostLocation::LoadPack)),
            RuntimeOperation::UnloadPack { .. } => Err(not_implemented(HostLocation::UnloadPack)),
            // Workflow #429 R-0 (register §1.213): the player workbench's kinds have their wire
            // shapes; R-5 and R-13c add the behaviour. Until then each is refused and records
            // nothing.
            RuntimeOperation::RunInstanceTask { .. } => {
                Err(not_implemented(HostLocation::RunInstanceTask))
            }
            // Workflow #429 R-6, first slice (register §1.302), and R-6b2 (§1.316): a client's
            // direct run and a policy run are stopped and the Runtime resets the device itself;
            // a host run is refused with `run_origin` `host`.
            RuntimeOperation::StopInstanceRun {
                instance_alias,
                request_id: run_request_id,
                wait_ms,
            } => self.stop_instance_run(
                request,
                validated,
                instance_alias,
                *run_request_id,
                *wait_ms,
            ),
            // Workflow #429 R-8 (register §1.308): one package's rows of one scope's pack schedule
            // list replaced under the fact write gate, compared with `expected_version` when the
            // request names one.
            RuntimeOperation::EditPackSchedule {
                scope,
                package_id,
                rows,
                expected_version,
            } => self.edit_pack_schedule(validated, scope, package_id, rows, *expected_version),
            RuntimeOperation::EditResourceTarget { .. } => {
                Err(not_implemented(HostLocation::EditResourceTarget))
            }
            // Workflow #429 R-12 (register §1.264): the routine summary from the host's memory;
            // an unknown instance is Denied `instance_unknown` and records nothing. Workflow #432
            // AGT-2b: the daily summary reads each instance through the same function, so its body
            // holds what this read answers.
            RuntimeOperation::RoutineSummary {
                instance,
                granularity,
                since_revision,
            } => self
                .routine_summary(instance.as_deref(), *granularity, *since_revision)
                .map(|summary| OperationSuccess {
                    state: RuntimeReceiptState::Completed,
                    terminal: None,
                    result: RuntimeResult::RoutineSummary {
                        summary: Box::new(summary),
                    },
                    failure_outcome: None,
                })
                .map_err(|error| RequestFailure::request(error, RuntimeReceiptState::Denied, None)),
            // Workflow #429 R-8 (register §1.308): one instance's pack schedule per package, read
            // from memory; it records nothing.
            RuntimeOperation::PackScheduleView { instance_alias } => {
                self.pack_schedule_view(instance_alias)
            }
            // Workflow #429 R-7a (register §1.233): the player hold's two kinds have their wire
            // shapes; R-7b adds the behaviour. Until then each is refused on every channel,
            // records nothing and checks only what the contract checks (the instance alias, the
            // drain bounds or the expectation, the source gate), as R-0's kinds.
            RuntimeOperation::AcquirePlayerHold { .. } => Err(not_implemented(
                actingcommand_contract::codes::ContractLocation::AcquirePlayerHold,
            )),
            RuntimeOperation::ReleasePlayerHold { .. } => Err(not_implemented(
                actingcommand_contract::codes::ContractLocation::ReleasePlayerHold,
            )),
            // Workflow #463 V3 (register §1.383): one application's goal page, read from memory,
            // and one value of it set or cleared under the fact write gate.
            RuntimeOperation::GoalView { instance_alias } => self.goal_view(instance_alias),
            RuntimeOperation::EditGoal {
                instance_alias,
                expected_version,
                op,
            } => self.edit_goal(
                validated,
                instance_alias,
                *expected_version,
                op,
                connection_id,
            ),
            // Workflow #455 RR4b-1 (register §1.557): one page of one part of an application's
            // goal page, read from memory and the fact store under the evaluation's gates.
            RuntimeOperation::GoalPageView {
                instance_alias,
                part,
                cursor,
                limit,
                with_book,
            } => self.goal_page_view(instance_alias, part, cursor.as_ref(), *limit, *with_book),
            // Workflow #513 B1-1a (`instance_change.rs`): the dry run of a change of one
            // instance's entry, which records nothing. Workflow #513 B1-1b (`instance_add.rs`):
            // the apply of one instance added, recorded as a general instruction is.
            RuntimeOperation::ApplyInstanceChange {
                config_sha256,
                dry_run,
                expected_group_binding: Some(expected),
                ..
            } => self.guarded_group_binding(
                request,
                validated,
                self.connection_channel(connection_id)?,
                config_sha256,
                expected,
                *dry_run,
            ),
            RuntimeOperation::ApplyInstanceChange {
                config_sha256,
                dry_run,
                expected_binding: Some(expected),
                expected_group_binding: None,
                ..
            } => self.guarded_binding(
                request,
                validated,
                self.connection_channel(connection_id)?,
                config_sha256,
                expected,
                *dry_run,
            ),
            RuntimeOperation::ApplyInstanceChange {
                config_sha256,
                part,
                dry_run,
                with_paused_tasks,
                with_device,
                expected_binding: None,
                expected_group_binding: None,
            } => self.apply_instance_change(
                request,
                validated,
                config_sha256,
                part.as_deref(),
                *dry_run,
                super::instance_change::AskedBeside {
                    paused_tasks: *with_paused_tasks,
                    device: *with_device,
                },
            ),
            // Workflow #392 (`runtime-client` 22; `standard_pack.rs`): how the frame gate judges a
            // frame of a size on an instance, read from the configuration and the game root's
            // declaration; it touches no device and records nothing.
            RuntimeOperation::DisplayRuleView {
                instance_alias,
                game,
                frame_width,
                frame_height,
                base_width,
                base_height,
                rotation,
                frame_id,
            } => self.display_rule_view(
                instance_alias,
                game,
                (*frame_width, *frame_height),
                base_width.zip(*base_height),
                *rotation,
                *frame_id,
            ),
            // POOL-VIEW (`runtime-client` 23; `pool_view.rs`): an application's pools read now
            // under the evaluation's gates; it records nothing and stores nothing. Workflow #522
            // BOOK-B5-1 (`runtime-client` 39): with what the resource book says, when it is asked.
            RuntimeOperation::PoolView {
                instance_alias,
                with_book,
            } => self.pool_view(instance_alias, *with_book),
            // Workflow #515 FOCUS-READ (`runtime-client` 31; `foreground_view.rs`): the resumed
            // activity and each display's window focus, read through adb now; it records nothing
            // and writes or invalidates no fact.
            RuntimeOperation::ForegroundView { instance_alias } => {
                self.foreground_view(validated, instance_alias)
            }
            // Realtime S2 (`runtime-client` 33; `realtime.rs`): a takeover's realtime state under
            // its hold: a declaration written to `host.realtime_holds`, an after-press answer of a
            // normal takeover. Realtime S3: under a realtime takeover the judgement after a press,
            // at the declaration, on a resume and on a step, under the request's own lease. Since
            // `runtime-client` 42 also the agent's press between a resume and a pause, and since 44 the
            // hand-over of the takeover with its battle on.
            RuntimeOperation::RealtimeControl {
                instance_alias,
                holder_id,
                hold_reason,
                action,
            } => {
                let named = self.resolve_instance(instance_alias)?;
                self.realtime_control(
                    super::realtime::RealtimeRequest {
                        original: request,
                        request: validated,
                        named: Some(&named),
                        holder_id: *holder_id,
                        connection_id,
                    },
                    instance_alias,
                    hold_reason,
                    action,
                )
            }
            // The console's live view, S0 (`runtime-client` 34; the coordinator's rulings of
            // 12-20) gave the four requests of a view their wire shapes; S2 (`live_view.rs`) serves
            // them: general reads, a view owned by the request's connection, which alone renews and
            // closes it. S5 (`live_view_record.rs`): a view's open and its end are recorded.
            RuntimeOperation::OpenLiveView {
                instance_alias,
                request,
            } => self.open_live_view(connection_id, validated, instance_alias, request),
            RuntimeOperation::RenewLiveView { view_id } => {
                self.renew_live_view(connection_id, *view_id)
            }
            RuntimeOperation::CloseLiveView { view_id } => {
                let closed = self.close_live_view(connection_id, *view_id);
                match (closed, self.return_closed_window(connection_id, *view_id)) {
                    (closed, Ok(())) => closed,
                    (Ok(_), Err(cleanup)) => Err(cleanup),
                    (Err(first), Err(cleanup)) if cleanup.poison_runtime => {
                        Err(first.replace_with_poison(*cleanup.error))
                    }
                    (Err(first), Err(cleanup)) => Err(first.with_cleanup_failure(*cleanup.error)),
                }
            }
            RuntimeOperation::LiveViewStatus { view_id } => {
                self.live_view_status(connection_id, *view_id)
            }
            RuntimeOperation::LiveViewControl {
                instance_alias,
                view_id,
                action,
            } => self.live_view_control(
                request,
                validated,
                connection_id,
                instance_alias,
                *view_id,
                *action,
            ),
            // A pause lifted by hand (`runtime-client` 36; `task_lift.rs`): the pair's pause, the
            // one the request names, recorded once as lifted and lifted in memory.
            RuntimeOperation::LiftTaskPause {
                instance_alias,
                task_id,
                decision_id,
                reason,
            } => self.lift_task_pause(instance_alias, task_id, decision_id.as_deref(), *reason),
            // Workflow #285 (`runtime-client` 56; `ledger_holds.rs`): what is to be left where it is,
            // marked, let go or taken in, written as the fact `host.ledger_holds`; and every hold read
            // from memory, recording nothing.
            RuntimeOperation::LedgerHold { action } => {
                self.ledger_hold(validated, action, connection_id)
            }
            RuntimeOperation::LedgerHoldView => self.ledger_hold_view(),
            // Workflow #285 (`runtime-client` 58; `read_events.rs`): what the ledger says of the
            // reclaiming of some runs' records, recording nothing.
            RuntimeOperation::ReclaimedRuns { runs } => self.reclaimed_runs(runs),
        }
    }
}

/// A request kind (or member) whose behaviour a later slice adds: Denied with the shared code
/// `not_implemented` (Workflow #389 U-1; Workflow #429 R-0).
fn not_implemented(operation: impl Into<Location>) -> RequestFailure {
    RequestFailure::request(
        not_implemented_error(operation),
        RuntimeReceiptState::Denied,
        None,
    )
}

fn not_implemented_error(operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::request(
        actingcommand_contract::codes::SharedCode::NotImplemented,
        operation,
        RuntimeErrorCode::InvalidRequest,
    )
}

pub(super) struct RequestFailure {
    pub(super) state: RuntimeReceiptState,
    pub(super) terminal: Option<TerminalEvent>,
    pub(super) error: Box<RuntimeHostError>,
    pub(super) poison_runtime: bool,
    pub(super) task_failure: Option<TaskFailureEvidence>,
}

/// The original task failure of a run, kept while a cleanup failure replaces its error: its
/// outcome is the run's terminal outcome (ledger revision 3), and `severe` is the verdict where
/// it arose that it must pause the task (its error was fatal there; the terminal's
/// `failure_severe`, which the policy class follows; Workflow #378 A3 ruling 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TaskFailureEvidence {
    pub(super) outcome: actingcommand_contract::outcome::Outcome,
    pub(super) severe: bool,
}

pub(super) struct ActionFailure {
    pub(super) error: RuntimeHostError,
    pub(super) diagnostic: DiagnosticCode,
    pub(super) effect: EffectDisposition,
    pub(super) poison_runtime: bool,
    pub(super) release_after: bool,
    pub(super) destructive_started: bool,
    pub(super) transfer_after: bool,
    pub(super) task_failure: Option<Box<TaskFailureEvidence>>,
}

impl RuntimeRunLinks {
    pub(super) const fn new(task_id: IssuedTaskId, run_id: IssuedRunId) -> Self {
        Self { task_id, run_id }
    }

    pub(super) fn apply(self, links: EventLinksDraft) -> EventLinksDraft {
        links.with_task_id(self.task_id).with_run_id(self.run_id)
    }
}

impl OperationSuccess {
    fn into_receipt(self, request: &RuntimeRequest) -> RuntimeHostResult<RuntimeReceipt> {
        match self.result {
            RuntimeResult::MaterialRead { result } => {
                RuntimeReceipt::material_read(request, self.terminal, result, self.failure_outcome)
            }
            RuntimeResult::ContainedLabOperation { operation } => {
                RuntimeReceipt::contained_lab_operation(
                    request,
                    self.terminal.ok_or_else(receipt_error)?,
                    operation,
                    self.failure_outcome,
                )
            }
            // Workflow #429 R-6: a failed reset's failure is the success code's cause.
            RuntimeResult::InstanceRunStopped { stopped } => RuntimeReceipt::instance_run_stopped(
                request,
                self.terminal,
                stopped,
                self.failure_outcome,
            ),
            // #480 PG-2c: a person's instance pause that answered before its instance was quiet,
            // or whose stages a shutdown or a resume ended, carries why as the cause.
            result @ RuntimeResult::SchedulingPaused { .. } => {
                RuntimeReceipt::scheduling_paused(request, result, self.failure_outcome)
            }
            // #480 PG-2c fix round 3: a person's resume that ran no reconnect says so as the cause.
            result @ RuntimeResult::SchedulingResumed { .. } => {
                RuntimeReceipt::scheduling_resumed(request, result, self.failure_outcome)
            }
            // Realtime S3: a judgement that fell short fails, its answer on the receipt.
            RuntimeResult::RealtimeControlled { answer } => RuntimeReceipt::realtime_controlled(
                request,
                self.terminal,
                answer,
                self.failure_outcome,
            ),
            result => RuntimeReceipt::success(request, self.state, self.terminal, result),
        }
        .map_err(|_| receipt_error())
    }
}

impl RequestFailure {
    pub(super) fn request(
        error: RuntimeHostError,
        state: RuntimeReceiptState,
        terminal: Option<TerminalEvent>,
    ) -> Self {
        Self {
            state,
            terminal,
            error: Box::new(error),
            poison_runtime: false,
            task_failure: None,
        }
    }

    pub(super) fn poison(error: RuntimeHostError, terminal: Option<TerminalEvent>) -> Self {
        Self {
            state: RuntimeReceiptState::Failed,
            terminal,
            error: Box::new(error.into_fatal()),
            poison_runtime: true,
            task_failure: None,
        }
    }

    pub(super) fn poison_without_terminal(error: RuntimeHostError) -> Self {
        Self::poison(error, None)
    }

    /// ISO-2 (#419 R1; ISO-M rows A05, E14, E15, E16): the kernel refused a frame commit or
    /// resolve on the instance's own session (`RuntimeHostError::instance_operation`). Only the
    /// operation fails, non-fatal, with the kernel's code (a run's as its task failure); a
    /// refusal that keeps its severity poisons as before, and its boundary contains it.
    pub(super) fn frame_handoff(
        operation: HostLocation,
        error: &ExecutionKernelError,
        instance: Option<InstanceId>,
    ) -> Self {
        let error = RuntimeHostError::instance_operation(operation, error, instance);
        if error.is_fatal() {
            return Self::poison_without_terminal(error);
        }
        Self {
            state: RuntimeReceiptState::Failed,
            terminal: None,
            task_failure: Some(TaskFailureEvidence {
                outcome: error.outcome(),
                severe: false,
            }),
            error: Box::new(error),
            poison_runtime: false,
        }
    }

    /// ISO-5a (#419, ISO-M row B22): the lease-end cleanup after this failure failed with
    /// `error`. A fatal cleanup failure replaces this failure and poisons as before
    /// ([`Self::replace_with_poison`]); its boundary contains it, and only a `Global` one latches
    /// the Runtime. A cleanup failure that is not fatal (a scheduler refusal of the lease end, such
    /// as a connection mismatch or a stale owner epoch) was recorded by the lease end's own
    /// failure record: this failure is kept, without poison, and carries it as its `cleanup` link,
    /// so only the work that met it fails.
    pub(super) fn with_cleanup_failure(self, error: RuntimeHostError) -> Self {
        if error.is_fatal() {
            return self.replace_with_poison(error);
        }
        let mut failure = self;
        failure.error = Box::new(
            failure
                .error
                .as_ref()
                .clone()
                .with_related_failure("cleanup", &error),
        );
        failure
    }

    pub(super) fn replace_with_poison(self, error: RuntimeHostError) -> Self {
        let mut error = if self.error.has_ppocr_diagnostics() {
            self.error.as_ref().clone().with_complete_failure(
                crate::error::RuntimeFailureRelation::DiagnosticArchive,
                error,
            )
        } else if self.error.lifecycle.capacity.is_some() {
            error.with_related_failure("prior_capacity_admission", &self.error)
        } else {
            error
        };
        if error.lifecycle.task_timing.is_none() {
            error.lifecycle.task_timing = self.error.lifecycle.task_timing.clone();
        }
        Self {
            state: RuntimeReceiptState::Failed,
            terminal: self.terminal,
            error: Box::new(error.into_fatal()),
            poison_runtime: true,
            task_failure: self.task_failure,
        }
    }
}

impl From<RuntimeHostError> for RequestFailure {
    fn from(error: RuntimeHostError) -> Self {
        Self::poison_without_terminal(error)
    }
}

impl ActionFailure {
    pub(super) fn scheduler(error: RuntimeHostError) -> Self {
        Self {
            diagnostic: diagnostic_for_projection(error.projection()),
            effect: EffectDisposition::NotPerformed,
            poison_runtime: error.is_fatal(),
            release_after: false,
            destructive_started: false,
            transfer_after: error.code() == SchedulerCode::LeaseTransferNotSafe.as_str(),
            task_failure: None,
            error,
        }
    }

    pub(super) fn backend(error: RuntimeHostError) -> Self {
        let task_failure = Some(Box::new(TaskFailureEvidence {
            outcome: error.outcome(),
            severe: error.is_fatal(),
        }));
        Self {
            diagnostic: DiagnosticCode::BackendOperationFailed,
            effect: EffectDisposition::Indeterminate,
            poison_runtime: false,
            release_after: true,
            destructive_started: true,
            transfer_after: false,
            task_failure,
            error,
        }
    }

    pub(super) fn poison(error: RuntimeHostError) -> Self {
        let error = error.into_fatal();
        Self {
            diagnostic: DiagnosticCode::RuntimeDiagnostic,
            effect: EffectDisposition::Indeterminate,
            poison_runtime: true,
            release_after: false,
            destructive_started: false,
            transfer_after: false,
            task_failure: None,
            error,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ConnectionFailureStage {
    RequestRead,
    RequestDecode,
    RequestCache,
    Dispatch,
    ReceiptBuild,
    ReceiptWrite,
    ConnectionPanic,
}

impl ConnectionFailureStage {
    /// The stage's registered location, the stage of the connection failure's diagnostic
    /// detail (Workflow #378 A2-P; it was a dotted `runtime.ipc.*` token).
    pub(super) const fn location(self) -> HostLocation {
        match self {
            Self::RequestRead => HostLocation::RuntimeIpcRequestRead,
            Self::RequestDecode => HostLocation::RuntimeIpcRequestDecode,
            Self::RequestCache => HostLocation::RuntimeIpcRequestCache,
            Self::Dispatch => HostLocation::RuntimeIpcDispatch,
            Self::ReceiptBuild => HostLocation::RuntimeIpcReceiptBuild,
            Self::ReceiptWrite => HostLocation::RuntimeIpcReceiptWrite,
            Self::ConnectionPanic => HostLocation::RuntimeIpcConnectionPanic,
        }
    }

    pub(super) const fn effect(self) -> EffectDisposition {
        match self {
            Self::RequestRead | Self::RequestDecode | Self::RequestCache => {
                EffectDisposition::NotPerformed
            }
            Self::Dispatch | Self::ReceiptBuild | Self::ReceiptWrite | Self::ConnectionPanic => {
                EffectDisposition::Indeterminate
            }
        }
    }
}

/// A connection's failure context. Ledger revision 3 records its failure as the record's
/// outcome; the former connection serial, decode flag and timing summary were Runtime text and
/// are not recorded (the timings are still taken per request).
pub(super) struct ConnectionFailureContext {
    stage: Option<ConnectionFailureStage>,
    pub(super) links: EventLinksDraft,
    pub(super) timing: ConnectionTiming,
}

#[derive(Default, serde::Serialize)]
pub(super) struct ConnectionTiming {
    receive: ConnectionCallTiming,
    validated_dispatch: ConnectionCallTiming,
    policy_identity_projection: ConnectionCallTiming,
    receipt_write: ConnectionCallTiming,
    /// What of `validated_dispatch` the request waited for the locks `request_timing::lock_for_read`
    /// takes, in microseconds.
    #[serde(skip)]
    lock_waited_micros: u64,
}

impl ConnectionTiming {
    /// The time from the request's dispatch to its answer, in microseconds; none for a request that
    /// was not dispatched.
    pub(super) fn dispatch_micros(&self) -> Option<u64> {
        match self.validated_dispatch.elapsed_us {
            Some(ObservedMicroseconds::Measured { value }) => Some(value),
            Some(ObservedMicroseconds::Unavailable { .. }) | None => None,
        }
    }

    /// What of that time the request waited for the locks its read timed.
    pub(super) const fn lock_waited_micros(&self) -> u64 {
        self.lock_waited_micros
    }
}

#[derive(serde::Serialize)]
struct ConnectionCallTiming {
    status: TaskTimingObservationState,
    elapsed_us: Option<ObservedMicroseconds>,
    result: Option<TaskTimingResult>,
    #[serde(skip)]
    started: Option<Instant>,
}

impl Default for ConnectionCallTiming {
    fn default() -> Self {
        Self {
            status: TaskTimingObservationState::Unobserved,
            elapsed_us: None,
            result: None,
            started: None,
        }
    }
}

impl ConnectionCallTiming {
    // Both ends on the clock a lock's wait is timed by (`policy_host::lap_instant`, the process's
    // monotonic clock).
    fn begin(&mut self) {
        self.started = Some(crate::policy_host::lap_instant());
        self.status = TaskTimingObservationState::Incomplete {
            reason: TimingObservationIssue::CallIncomplete,
        };
    }

    fn finish(&mut self, succeeded: bool) {
        let ended = crate::policy_host::lap_instant();
        self.result = Some(if succeeded {
            TaskTimingResult::Ok
        } else {
            TaskTimingResult::Err
        });
        if let Some(started) = self.started {
            let elapsed = actingcommand_execution_kernel::observe_instant_span(started, ended);
            self.status = match elapsed {
                ObservedMicroseconds::Measured { .. } => TaskTimingObservationState::Observed,
                ObservedMicroseconds::Unavailable { reason } => {
                    TaskTimingObservationState::Incomplete { reason }
                }
            };
            self.elapsed_us = Some(elapsed);
        }
    }
}

pub(super) fn connection_boundary(
    mut stream: TcpStream,
    shared: Arc<HostShared>,
    connection_id: ConnectionId,
    maximum_frame_bytes: usize,
    io_timeout: Duration,
) -> RuntimeHostResult<()> {
    let mut context = ConnectionFailureContext {
        stage: None,
        links: EventLinksDraft::default(),
        timing: ConnectionTiming::default(),
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        connection_loop(
            &mut stream,
            &shared,
            connection_id,
            maximum_frame_bytes,
            io_timeout,
            &mut context,
        )
    }));
    let mut failure = match result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error),
        Err(_) => {
            context.stage = Some(ConnectionFailureStage::ConnectionPanic);
            Some(RuntimeHostError::fatal(
                HostCode::RuntimeConnectionPanicked,
                HostLocation::ServeRuntimeConnection,
                RuntimeErrorCode::RuntimeHalted,
            ))
        }
    };
    if let (Some(error), Some(stage)) = (&failure, context.stage)
        && let Err(append_error) = shared.append_connection_failure(&context, stage, error)
    {
        record_failure(&mut failure, Err(append_error));
    }
    drop(stream);
    end_connection(&shared, connection_id, failure)
}

/// The end of the client connection `connection_id` once its stream is gone
/// (`connection_boundary`; Workflow #461's gate runs it through
/// `RuntimeHost::end_connection_for_test`): the connection's queued claims and leases are cleaned
/// up (`cleanup_connection`, a disconnect, or a shutdown's end while the Runtime stops), the
/// clean-up's failure is recorded beside `failure`, the connection's own failure, and a fatal one
/// is latched and returned.
pub(super) fn end_connection(
    shared: &HostShared,
    connection_id: ConnectionId,
    mut failure: Option<RuntimeHostError>,
) -> RuntimeHostResult<()> {
    let reason = if shared.fatal.is_shutdown_requested() {
        LeaseReleaseReason::HostShutdown
    } else {
        LeaseReleaseReason::Disconnect
    };
    let cleanup = (|| {
        let _work = shared.work_guard()?;
        shared.cleanup_connection(connection_id, reason)
    })();
    #[cfg(feature = "test-observation")]
    crate::test_observation::emit_connection(
        crate::test_observation::HostTestObservationPoint::ConnectionCleanupResult,
        if cleanup.is_ok() {
            crate::test_observation::HostTestObservationOutcome::Success
        } else {
            crate::test_observation::HostTestObservationOutcome::Error
        },
    );
    shared.record_lifecycle_result(
        RuntimeLifecycleFailureStage::ConnectionCleanup,
        &mut failure,
        cleanup,
    );
    if let Some(error) = failure {
        if error.is_fatal() {
            match shared.fatal.mark(error.clone()) {
                Ok(()) => Err(error),
                Err(mark) => Err(error.with_complete_failure(
                    crate::error::RuntimeFailureRelation::LifecycleRecord,
                    mark,
                )),
            }
        } else {
            Ok(())
        }
    } else {
        Ok(())
    }
}

fn connection_loop(
    stream: &mut TcpStream,
    shared: &HostShared,
    connection_id: ConnectionId,
    maximum_frame_bytes: usize,
    io_timeout: Duration,
    context: &mut ConnectionFailureContext,
) -> RuntimeHostResult<()> {
    // Every read of a started frame is bounded by io_timeout; the idle wait before a frame is a
    // non-blocking poll (ipc::wait_frame_start), so no receive timeout expires on an idle socket.
    stream
        .set_read_timeout(Some(io_timeout))
        .map_err(|_| protocol_error(HostLocation::SetReadTimeout))?;
    stream
        .set_write_timeout(Some(io_timeout))
        .map_err(|_| protocol_error(HostLocation::SetWriteTimeout))?;
    stream
        .set_nodelay(true)
        .map_err(|_| protocol_error(HostLocation::SetTcpNodelay))?;
    let mut cache = RequestCache::default();
    let mut controls = live_control::ControlWatch::new();
    while !shared.fatal.is_shutdown_requested() {
        context.links = EventLinksDraft::default();
        context.timing = ConnectionTiming::default();
        if controls.due() {
            context.stage = Some(ConnectionFailureStage::Dispatch);
            controls.check(shared, connection_id)?;
        }
        context.stage = Some(ConnectionFailureStage::RequestRead);
        context.timing.receive.begin();
        let received = match wait_frame_start(stream, || {
            shared.fatal.is_shutdown_requested() || controls.due()
        }) {
            Ok(FrameStart::Ready) => {
                // Time the frame itself, not the idle wait before it.
                context.timing.receive.begin();
                read_started_frame(stream, maximum_frame_bytes)
            }
            Ok(FrameStart::Stopped) => Ok(FrameRead::Idle),
            Ok(FrameStart::Closed) => Ok(FrameRead::Closed),
            Err(error) => Err(error),
        };
        context.timing.receive.finish(received.is_ok());
        let frame = match received {
            Ok(FrameRead::Data(frame)) => frame,
            // A control return runs on this connection before the next frame.
            Ok(FrameRead::Idle) => continue,
            Ok(FrameRead::Closed) => {
                #[cfg(feature = "test-observation")]
                crate::test_observation::emit_connection(
                    crate::test_observation::HostTestObservationPoint::ConnectionExit,
                    crate::test_observation::HostTestObservationOutcome::Closed,
                );
                return Ok(());
            }
            Err(error) => {
                #[cfg(feature = "test-observation")]
                crate::test_observation::emit_connection(
                    crate::test_observation::HostTestObservationPoint::ConnectionExit,
                    crate::test_observation::HostTestObservationOutcome::Error,
                );
                return Err(error);
            }
        };
        context.stage = Some(ConnectionFailureStage::RequestDecode);
        let request = match serde_json::from_slice::<RuntimeRequest>(&frame) {
            Ok(request) => request,
            Err(_) => {
                #[cfg(feature = "test-observation")]
                crate::test_observation::emit_connection(
                    crate::test_observation::HostTestObservationPoint::ConnectionExit,
                    crate::test_observation::HostTestObservationOutcome::Error,
                );
                return Err(protocol_error(HostLocation::RuntimeRequestDecodeFailed));
            }
        };
        let material_context = MaterialReadContext::for_request(&request, maximum_frame_bytes)?;
        // Idle sockets hold no admission. A decoded request remains in flight through its reply.
        let _work = shared.begin_request(request.operation())?;
        if let Ok(validated) = request.validate() {
            context.links = validated.event_links(None, None, None);
        }
        #[cfg(feature = "test-observation")]
        crate::test_observation::emit_request(
            crate::test_observation::HostTestObservationPoint::FrameReceived,
            crate::test_observation::HostTestObservationOutcome::Success,
            &request,
        );
        #[cfg(feature = "test-observation")]
        crate::test_observation::emit_request(
            crate::test_observation::HostTestObservationPoint::DispatchStart,
            crate::test_observation::HostTestObservationOutcome::Started,
            &request,
        );
        context.stage = Some(ConnectionFailureStage::RequestCache);
        let receipt = match cache.get(&request) {
            Ok(_) if material_context.is_some() => {
                context.stage = Some(ConnectionFailureStage::Dispatch);
                shared.process_request_observed(
                    &request,
                    connection_id,
                    Some(&mut context.timing),
                    material_context,
                )
            }
            Ok(Some(receipt)) => Ok(receipt),
            Ok(None) => {
                context.stage = Some(ConnectionFailureStage::Dispatch);
                controls
                    .dispatch(&request, connection_id, stream, || {
                        shared.process_request_observed(
                            &request,
                            connection_id,
                            Some(&mut context.timing),
                            None,
                        )
                    })
                    .inspect(|receipt| {
                        cache.insert(request.clone(), receipt.clone());
                    })
            }
            Err(error) => Err(error),
        };
        if matches!(
            request.operation(),
            RuntimeOperation::LiveViewControl { .. } | RuntimeOperation::CloseLiveView { .. }
        ) {
            controls.track(shared, connection_id)?;
        }
        // The line of the requests' times (`request_timing.rs`): counted whatever its answer, once
        // every lock of its handling is let go.
        shared
            .request_timings
            .note(request.operation().kind(), &context.timing);
        // Workflow #378 A4 (model section 7.1): the receipt leaves with the detail its request
        // asks for, filtered once, here; the request cache keeps the full receipt.
        let receipt = receipt.map(|receipt| receipt.for_request_detail(&request));
        let receipt = match receipt {
            Ok(receipt) => {
                #[cfg(feature = "test-observation")]
                crate::test_observation::emit_receipt(
                    crate::test_observation::HostTestObservationPoint::DispatchResult,
                    crate::test_observation::HostTestObservationOutcome::Success,
                    &request,
                    &receipt,
                );
                receipt
            }
            Err(error) => {
                if error.operation() == HostLocation::BuildRuntimeReceipt.as_str() {
                    context.stage = Some(ConnectionFailureStage::ReceiptBuild);
                }
                #[cfg(feature = "test-observation")]
                crate::test_observation::emit_request(
                    crate::test_observation::HostTestObservationPoint::DispatchResult,
                    crate::test_observation::HostTestObservationOutcome::Error,
                    &request,
                );
                #[cfg(feature = "test-observation")]
                crate::test_observation::emit_connection(
                    crate::test_observation::HostTestObservationPoint::ConnectionExit,
                    crate::test_observation::HostTestObservationOutcome::Error,
                );
                return Err(error);
            }
        };
        let (receipt, material_body) = if let Some(material) = material_context {
            let (receipt, body) = shared.prepare_material_reply(&request, receipt, material)?;
            (receipt, Some(body))
        } else {
            (receipt, None)
        };
        #[cfg(feature = "test-observation")]
        crate::test_observation::emit_receipt(
            crate::test_observation::HostTestObservationPoint::ReceiptWriteStart,
            crate::test_observation::HostTestObservationOutcome::Started,
            &request,
            &receipt,
        );
        context.stage = Some(ConnectionFailureStage::ReceiptWrite);
        context.timing.receipt_write.begin();
        // Workflow #503 FACT-P (ruling 3): every other receipt is encoded once, before anything is
        // written, and a read whose answer passes the frame is answered within it
        // (`receipt_within_frame`) instead of ending the connection without a receipt.
        let (receipt, written) = match (&material_body, material_context) {
            (Some(body), Some(material)) => {
                let written =
                    crate::ipc::write_encoded_frame(stream, body, material.max_reply_bytes);
                (receipt, written)
            }
            _ => {
                let (receipt, body) =
                    receipt_within_frame(shared, &request, receipt, maximum_frame_bytes);
                let written = body.and_then(|body| {
                    crate::ipc::write_encoded_frame(stream, &body, maximum_frame_bytes)
                });
                (receipt, written)
            }
        };
        // The receipt written is read only by the observation points below, which only a build
        // with the feature `test-observation` compiles.
        #[cfg(not(feature = "test-observation"))]
        let _ = &receipt;
        context.timing.receipt_write.finish(written.is_ok());
        match written {
            Ok(()) => {
                #[cfg(feature = "test-observation")]
                crate::test_observation::emit_receipt(
                    crate::test_observation::HostTestObservationPoint::ReceiptWriteResult,
                    crate::test_observation::HostTestObservationOutcome::Success,
                    &request,
                    &receipt,
                );
            }
            Err(error) => {
                #[cfg(feature = "test-observation")]
                crate::test_observation::emit_receipt(
                    crate::test_observation::HostTestObservationPoint::ReceiptWriteResult,
                    crate::test_observation::HostTestObservationOutcome::Error,
                    &request,
                    &receipt,
                );
                #[cfg(feature = "test-observation")]
                crate::test_observation::emit_connection(
                    crate::test_observation::HostTestObservationPoint::ConnectionExit,
                    crate::test_observation::HostTestObservationOutcome::Error,
                );
                return Err(error);
            }
        }
    }
    #[cfg(feature = "test-observation")]
    crate::test_observation::emit_connection(
        crate::test_observation::HostTestObservationPoint::ConnectionExit,
        crate::test_observation::HostTestObservationOutcome::Shutdown,
    );
    Ok(())
}

#[derive(Default)]
struct RequestCache {
    entries: BTreeMap<RequestId, (RuntimeRequest, RuntimeReceipt)>,
    order: VecDeque<RequestId>,
}

impl RequestCache {
    fn get(&self, request: &RuntimeRequest) -> RuntimeHostResult<Option<RuntimeReceipt>> {
        let Some((original, receipt)) = self.entries.get(&request.request_id()) else {
            return Ok(None);
        };
        if original != request {
            return Err(protocol_error(HostLocation::RuntimeRequestIdReused));
        }
        Ok(Some(receipt.clone()))
    }

    fn insert(&mut self, request: RuntimeRequest, receipt: RuntimeReceipt) {
        let request_id = request.request_id();
        self.entries.insert(request_id, (request, receipt));
        self.order.push_back(request_id);
        while self.order.len() > MAX_REQUEST_CACHE_ENTRIES {
            if let Some(expired) = self.order.pop_front() {
                self.entries.remove(&expired);
            }
        }
    }
}

impl HostShared {
    pub(super) fn append_request_lifecycle(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: InstanceId,
        action: EventAction,
        run_links: Option<RuntimeRunLinks>,
    ) -> Result<(), RequestFailure> {
        let links =
            self.append_client_command_intent(original, request, instance_id, action, run_links)?;
        self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::validated(
                action,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            ),
        )?;
        Ok(())
    }

    pub(super) fn append_scheduled_request_lifecycle(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: InstanceId,
        run_links: RuntimeRunLinks,
        execution_provenance: ExecutionBackendProvenance,
    ) -> Result<(), RequestFailure> {
        let expected_origin = scheduled_request_transport_origin(execution_provenance);
        if (original.actor(), original.source()) != expected_origin {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::PolicyTaskRequestOriginMismatch,
                    HostLocation::AppendScheduledRequestLifecycle,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        if execution_provenance == ExecutionBackendProvenance::FixtureSimulation {
            return self.append_request_lifecycle(
                original,
                request,
                instance_id,
                EventAction::RuntimeTaskRun,
                Some(run_links),
            );
        }
        let links =
            run_links.apply(
                self.events
                    .request_links(request, Some(instance_id), None, None),
            );
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links.clone(),
            CommandPayloadDraft::received(EventAction::RuntimeTaskRun, AuditInput::new()),
        )?;
        self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::validated(
                EventAction::RuntimeTaskRun,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            ),
        )?;
        Ok(())
    }

    pub(super) fn append_client_command_intent(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: InstanceId,
        action: EventAction,
        run_links: Option<RuntimeRunLinks>,
    ) -> Result<EventLinksDraft, RequestFailure> {
        self.append_scoped_client_command_intent(
            original,
            request,
            Some(instance_id),
            action,
            run_links,
        )
    }

    /// [`Self::append_client_command_intent`] of a request that may concern no instance
    /// (Workflow #387 D1b: `ConfigureSettings` is Runtime-wide).
    pub(super) fn append_scoped_client_command_intent(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: Option<InstanceId>,
        action: EventAction,
        run_links: Option<RuntimeRunLinks>,
    ) -> Result<EventLinksDraft, RequestFailure> {
        self.validate_c4_client_source(original)?;
        let (source, module, payload) = match original.source() {
            EventSource::Cli => (
                EventSource::Cli,
                OriginModule::Actingctl,
                ClientPayloadDraft::cli_command(action, AuditInput::new()),
            ),
            EventSource::Lab => (
                EventSource::Lab,
                OriginModule::Actinglab,
                ClientPayloadDraft::lab_request(action, AuditInput::new()),
            ),
            EventSource::Ui => (
                EventSource::Ui,
                OriginModule::Runtime,
                ClientPayloadDraft::ui_action(action, AuditInput::new()),
            ),
            EventSource::Adapter
            | EventSource::Runtime
            | EventSource::Scheduler
            | EventSource::Device
            | EventSource::System => {
                return Err(RequestFailure::request(
                    RuntimeHostError::request(
                        HostCode::C4ClientSourceUnsupported,
                        HostLocation::AppendRequestLifecycle,
                        RuntimeErrorCode::InvalidRequest,
                    ),
                    RuntimeReceiptState::Denied,
                    None,
                ));
            }
        };
        let mut links = self.events.request_links(request, instance_id, None, None);
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
        }
        self.append_event(
            EventSeverity::Info,
            source,
            module,
            original.actor(),
            links.clone(),
            payload,
        )?;
        // Workflow #389 U-2 (model section 5.2): the `command.received` the C4 path writes
        // carries the channel the door tagged the request with.
        self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            CommandPayloadDraft::received_on_channel(action, request.channel(), AuditInput::new()),
        )?;
        Ok(links)
    }

    pub(super) fn validate_c4_client_source(
        &self,
        request: &RuntimeRequest,
    ) -> Result<(), RequestFailure> {
        if matches!(
            request.source(),
            EventSource::Cli | EventSource::Lab | EventSource::Ui
        ) {
            return Ok(());
        }
        Err(RequestFailure::request(
            RuntimeHostError::request(
                HostCode::C4ClientSourceUnsupported,
                HostLocation::AppendRequestLifecycle,
                RuntimeErrorCode::InvalidRequest,
            ),
            RuntimeReceiptState::Denied,
            None,
        ))
    }
}

fn runtime_error_receipt(
    request: &RuntimeRequest,
    state: RuntimeReceiptState,
    terminal: Option<TerminalEvent>,
    error: RuntimeErrorProjection,
) -> RuntimeHostResult<RuntimeReceipt> {
    RuntimeReceipt::error(request, state, terminal, error).map_err(|_| receipt_error())
}

/// A denied or failed receipt carrying its refusal or failure as `outcome` (Workflow #378 A4).
fn runtime_failure_receipt(
    request: &RuntimeRequest,
    state: RuntimeReceiptState,
    terminal: Option<TerminalEvent>,
    outcome: actingcommand_contract::outcome::Outcome,
) -> RuntimeHostResult<RuntimeReceipt> {
    RuntimeReceipt::failure(request, state, terminal, outcome).map_err(|_| receipt_error())
}

/// Workflow #503 FACT-P (`contracts/runtime-interface.md`, "An answer larger than one frame"):
/// `receipt` as its connection writes it, encoded once before anything is written, with the
/// receipt that body carries. A read that changes nothing (class read, no G14 copy) whose body
/// passes `maximum_frame_bytes` no longer fails the frame write, which ended the connection
/// without a receipt: a subscription batch is cut to fit ([`batch_within_frame`]) and the cut is
/// measured once more; any other answer, a batch whose first event alone passes the frame (the
/// refusal then names that event's sequence) and a cut that still passes it are replaced by a
/// Denied receipt `runtime_read_too_large_for_frame` with `actual_bytes` and `limit_bytes`, which
/// answers nothing of the read ([`read_too_large_receipt`]). Every other receipt is its own body,
/// and one past the frame is refused by the frame write as before: an instruction's receipt is
/// never replaced, since a refusal would say its effect did not happen. Nothing is recorded.
fn receipt_within_frame(
    shared: &HostShared,
    request: &RuntimeRequest,
    receipt: RuntimeReceipt,
    maximum_frame_bytes: usize,
) -> (RuntimeReceipt, RuntimeHostResult<Vec<u8>>) {
    let body = match encode_frame_body(&receipt) {
        Ok(body) => body,
        Err(error) => return (receipt, Err(error)),
    };
    let class = request.operation().interface_class();
    if body.len() <= maximum_frame_bytes
        || class.class != Some(InterfaceClass::Read)
        || class.g14_copied
    {
        return (receipt, Ok(body));
    }
    // Workflow #503 FACT-P fix round 1 (ruling 3): a cut batch is measured once more, so that a
    // miscount answers the refusal and never the dropped connection the cut is there to end.
    let (actual_bytes, event_sequence) =
        match batch_within_frame(request, &receipt, body.len(), maximum_frame_bytes) {
            Ok(BatchCut::Within(cut)) => {
                let cut = *cut;
                match encode_frame_body(&cut) {
                    Ok(cut_body) if cut_body.len() <= maximum_frame_bytes => {
                        return (cut, Ok(cut_body));
                    }
                    Ok(cut_body) => (cut_body.len(), None),
                    Err(error) => return (receipt, Err(error)),
                }
            }
            Ok(BatchCut::EventPasses(sequence)) => (body.len(), Some(sequence)),
            Ok(BatchCut::NotABatch) => (body.len(), None),
            Err(error) => return (receipt, Err(error)),
        };
    match read_too_large_receipt(
        shared,
        request,
        &receipt,
        actual_bytes,
        maximum_frame_bytes,
        event_sequence,
    ) {
        Ok(answered) => {
            let body = encode_frame_body(&answered);
            (answered, body)
        }
        Err(error) => (receipt, Err(error)),
    }
}

/// What [`batch_within_frame`] made of a receipt whose body passes the frame.
enum BatchCut {
    /// Not a completed subscription batch, or a batch of no event: nothing to cut.
    NotABatch,
    /// The batch cut through its own cursor, to be measured once more before it is written.
    Within(Box<RuntimeReceipt>),
    /// The batch's first event passes the frame by itself: its sequence, which the refusal names.
    EventPasses(u64),
}

/// Workflow #503 FACT-P (ruling 2; `contracts/runtime-interface.md`, "A batch larger than one
/// frame"): the completed `SubscribeEvents` receipt whose body (`body_bytes`) passes
/// `maximum_frame_bytes`, cut through the batch's own cursor: it keeps its first events, as many as
/// keep the body within the frame, and its `next_cursor` is the sequence before the first event it
/// leaves out, so the next subscription from it reads that event first and none is lost or
/// answered twice. In a body of compact JSON each event left out takes its bytes and its separator
/// with it, and the cursor's sequence only grows shorter, so the bytes counted bound the cut body;
/// its caller measures the cut once more all the same. A batch whose first event alone passes the
/// frame answers that event's sequence; any other receipt is no batch to cut.
fn batch_within_frame(
    request: &RuntimeRequest,
    receipt: &RuntimeReceipt,
    body_bytes: usize,
    maximum_frame_bytes: usize,
) -> RuntimeHostResult<BatchCut> {
    let Some(RuntimeResult::EventBatch { batch }) = receipt.result() else {
        return Ok(BatchCut::NotABatch);
    };
    if receipt.state() != RuntimeReceiptState::Completed || receipt.terminal().is_some() {
        return Ok(BatchCut::NotABatch);
    }
    let events = batch.events();
    let mut over = body_bytes.saturating_sub(maximum_frame_bytes);
    let mut kept = events.len();
    while over > 0 && kept > 1 {
        kept -= 1;
        let left_out = encode_frame_body(&events[kept])?.len().saturating_add(1);
        over = over.saturating_sub(left_out);
    }
    if over > 0 {
        return Ok(events.first().map_or(BatchCut::NotABatch, |event| {
            BatchCut::EventPasses(event.sequence)
        }));
    }
    let cut = RuntimeEventBatch::new(
        events[..kept].to_vec(),
        SubscriptionCursor {
            after_sequence: events[kept].sequence.saturating_sub(1),
        },
        false,
    )
    .map_err(|_| protocol_error(HostLocation::BuildRuntimeEventBatch))?;
    Ok(BatchCut::Within(Box::new(
        RuntimeReceipt::success(
            request,
            RuntimeReceiptState::Completed,
            None,
            RuntimeResult::EventBatch { batch: cut },
        )
        .map_err(|_| receipt_error())?
        .with_channel(receipt_binding(receipt))
        .for_request_detail(request),
    )))
}

/// Workflow #503 FACT-P (ruling 3): the Denied receipt of `request` whose answer `receipt` took
/// `actual_bytes`, more than the frame's `limit_bytes`: `runtime_read_too_large_for_frame` with
/// both and, for a subscription batch whose first event alone passes the frame, that event's
/// sequence (`ledger_sequence`; fix round 1), tagged with `receipt`'s channel, in its request's
/// detail.
fn read_too_large_receipt(
    shared: &HostShared,
    request: &RuntimeRequest,
    receipt: &RuntimeReceipt,
    actual_bytes: usize,
    limit_bytes: usize,
    event_sequence: Option<u64>,
) -> RuntimeHostResult<RuntimeReceipt> {
    let refusal = RuntimeHostError::request(
        HostCode::RuntimeReadTooLargeForFrame,
        HostLocation::ServeRuntimeConnection,
        RuntimeErrorCode::InvalidRequest,
    )
    .with_outcome_values(move |outcome| {
        let outcome = outcome.actual_bytes(actual_bytes).limit_bytes(limit_bytes);
        match event_sequence {
            Some(sequence) => outcome.ledger_sequence(sequence),
            None => outcome,
        }
    });
    let outcome = refusal.receipt_outcome_latched(shared.fatal.current()?.is_some());
    Ok(
        runtime_failure_receipt(request, RuntimeReceiptState::Denied, None, outcome)?
            .with_channel(receipt_binding(receipt))
            .for_request_detail(request),
    )
}

/// The channel `receipt` is tagged with, to tag the receipt that replaces it.
fn receipt_binding(receipt: &RuntimeReceipt) -> Option<ChannelBinding> {
    receipt.channel().map(|channel| ChannelBinding {
        channel,
        via: receipt.via(),
        initiator: receipt.initiator(),
    })
}

pub(super) fn terminal(event: &PersistedEvent) -> TerminalEvent {
    TerminalEvent {
        sequence: event.sequence(),
        event_id: *event.event_id(),
    }
}

pub(super) fn diagnostic_for_projection(projection: &RuntimeErrorProjection) -> DiagnosticCode {
    match projection.code {
        RuntimeErrorCode::LeaseBusy => DiagnosticCode::LeaseBusy,
        RuntimeErrorCode::LeaseCooldown => DiagnosticCode::LeaseCooldown,
        RuntimeErrorCode::LeaseExpired => DiagnosticCode::LeaseExpired,
        RuntimeErrorCode::BackendOpenFailed => DiagnosticCode::BackendOpenFailed,
        RuntimeErrorCode::BackendOperationFailed => DiagnosticCode::BackendOperationFailed,
        _ => DiagnosticCode::LeaseFencingDenied,
    }
}

pub(super) fn policy_id_error(operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::PolicyIdentifierIssueFailed,
        operation,
        RuntimeErrorCode::RuntimeHalted,
    )
}

pub(super) fn policy_contract_error(operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::PolicyRuntimeContractInvalid,
        operation,
        RuntimeErrorCode::RuntimeHalted,
    )
}

pub(super) fn policy_admission_request(
    code: impl Into<Code>,
    operation: impl Into<Location>,
) -> RuntimeHostError {
    RuntimeHostError::request(code, operation, RuntimeErrorCode::InvalidRequest)
}

pub(super) fn policy_admission_fatal(
    code: impl Into<Code>,
    operation: impl Into<Location>,
) -> RuntimeHostError {
    RuntimeHostError::fatal(code, operation, RuntimeErrorCode::RuntimeHalted)
}

pub(super) fn critical_execution_error<E>(error: &CriticalExecutionError<E>) -> RuntimeHostError {
    match error {
        CriticalExecutionError::IntentAppend(_) => ledger_error(HostLocation::AppendCriticalIntent),
        CriticalExecutionError::OutcomeUndurable { .. } => {
            ledger_error(HostLocation::AppendCriticalOutcome)
        }
        CriticalExecutionError::Action { .. } => RuntimeHostError::fatal(
            HostCode::CriticalActionMappingInvalid,
            HostLocation::MapCriticalResult,
            RuntimeErrorCode::RuntimeHalted,
        ),
    }
}

pub(super) fn critical_plan_error() -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::CriticalEventPlanInvalid,
        HostLocation::BuildCriticalEvent,
        RuntimeErrorCode::RuntimeHalted,
    )
}

pub(super) fn client_fact_conflict(
    code: impl Into<Code>,
    operation: impl Into<Location>,
) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(code, operation, RuntimeErrorCode::InvalidRequest),
        RuntimeReceiptState::Denied,
        None,
    )
}

/// The host could not build a receipt: its own code `runtime_receipt_build_failed` (Workflow #378
/// A2-P; it was the runtime client's `runtime_receipt_invalid`, a receipt the client cannot
/// read, one spelling with two meanings, M378:90).
pub(super) fn receipt_error() -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::RuntimeReceiptBuildFailed,
        HostLocation::BuildRuntimeReceipt,
        RuntimeErrorCode::RuntimeHalted,
    )
}

pub(super) fn protocol_error(operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::request(
        HostCode::RuntimeProtocolInvalid,
        operation,
        RuntimeErrorCode::ProtocolInvalid,
    )
}

#[cfg(test)]
mod request_failure_tests {
    use super::*;

    #[test]
    fn cleanup_escalation_preserves_the_original_task_failure_classification() {
        let original = RequestFailure {
            state: RuntimeReceiptState::Failed,
            terminal: None,
            error: Box::new(RuntimeHostError::request(
                actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed,
                crate::codes::HostLocation::RunContainedTaskCapture,
                RuntimeErrorCode::CaptureFailed,
            )),
            poison_runtime: false,
            task_failure: Some(TaskFailureEvidence {
                outcome: actingcommand_contract::outcome::Outcome::new(
                    actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed,
                )
                .operation(crate::codes::HostLocation::RunContainedTaskCapture),
                severe: false,
            }),
        };

        let escalated = original.replace_with_poison(RuntimeHostError::fatal(
            crate::codes::test_spellings::TestCode::LeaseCleanupFailed,
            crate::codes::HostLocation::ReleaseFailedPolicyRun,
            RuntimeErrorCode::RuntimeHalted,
        ));

        assert_eq!(escalated.error.code(), "lease_cleanup_failed");
        assert!(escalated.poison_runtime);
        assert_eq!(
            escalated.task_failure,
            Some(TaskFailureEvidence {
                outcome: actingcommand_contract::outcome::Outcome::new(
                    actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed,
                )
                .operation(crate::codes::HostLocation::RunContainedTaskCapture),
                severe: false,
            })
        );
    }

    /// ISO-5a (#419, ISO-M row B22): a lease-end cleanup that the scheduler refused without a
    /// fatal error (here `connection_mismatch`) keeps the run's own failure, unpoisoned and with
    /// its classification, and carries the refusal as its `cleanup` link; the boundary then has
    /// nothing to latch. A fatal cleanup failure still replaces it and poisons, as before.
    #[test]
    fn iso5a_b22_a_cleanup_refusal_that_is_not_fatal_fails_only_the_work() {
        let original = || RequestFailure {
            state: RuntimeReceiptState::Failed,
            terminal: None,
            error: Box::new(RuntimeHostError::request(
                actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed,
                crate::codes::HostLocation::RunContainedTaskCapture,
                RuntimeErrorCode::CaptureFailed,
            )),
            poison_runtime: false,
            task_failure: Some(TaskFailureEvidence {
                outcome: actingcommand_contract::outcome::Outcome::new(
                    actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed,
                )
                .operation(crate::codes::HostLocation::RunContainedTaskCapture),
                severe: false,
            }),
        };
        let refusal = RuntimeHostError::scheduler(
            crate::codes::HostLocation::CleanupRuntimeLease,
            &actingcommand_scheduler::SchedulerError::ConnectionMismatch,
        );
        assert!(!refusal.is_fatal());

        let kept = original().with_cleanup_failure(refusal);

        assert!(!kept.poison_runtime);
        assert!(!kept.error.is_fatal());
        assert!(!kept.error.halts_runtime());
        assert_eq!(kept.error.code(), "capture_backend_operation_failed");
        assert_eq!(kept.task_failure, original().task_failure);
        assert!(
            kept.error
                .native_detail()
                .is_some_and(|detail| detail.contains("cleanup connection_mismatch")),
            "the refusal is kept as the failure's cleanup link: {:?}",
            kept.error.native_detail()
        );

        let replaced = original().with_cleanup_failure(RuntimeHostError::fatal(
            crate::codes::test_spellings::TestCode::LeaseCleanupFailed,
            crate::codes::HostLocation::ReleaseFailedPolicyRun,
            RuntimeErrorCode::RuntimeHalted,
        ));
        assert!(replaced.poison_runtime);
        assert_eq!(replaced.error.code(), "lease_cleanup_failed");
    }
}
