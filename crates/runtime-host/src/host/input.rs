// SPDX-License-Identifier: AGPL-3.0-only

use super::lease::HostClaim;
use super::live_input::{LiveBasis, LiveInput};
use super::resource_fence::UnconfirmedResources;
use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::INPUT_LIFECYCLE_CLAIM_WAIT_MS;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;

/// #411 A47: whose key an application command runs on, which decides what a backend failure
/// does to that key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ApplicationKey<'a> {
    /// The command's own lease (an `ApplicationLifecycle` request's claim) or a run's: a backend
    /// failure ends a command's own lease as every failed device step does; a run's lease ends
    /// with the run.
    Own,
    /// A recovery ladder's key (`stop_assigned_application`, Workflow #369 H-3): it stays with
    /// the ladder whatever the command's result, so the climb goes on to its next configured
    /// rung and the ladder releases its key at its end.
    Ladder,
    /// The idle close or application-restart rung already checked the name on this key,
    /// before querying the foreground or probing ADB. The idle close also needs to know
    /// whether the command actually reached the backend.
    CheckedStop(Option<&'a std::cell::Cell<bool>>),
}

/// The refusal of an input the instance's input does not perform, nothing sent
/// (`nemu_input_capability_unsupported`): HS-4's for the Nemu input before any intent, and
/// (Workflow #463 KB-1 fix round 1, the coordinator's ruling R2 of 11-16) for the Nemu input's own
/// refusal made before it sent anything. Since 0.12.190 it refuses only a key that is not spelled
/// as Android's key code and a text `adb shell input text` cannot type as it is.
fn input_capability_refusal() -> RuntimeHostError {
    RuntimeHostError::request(
        HostCode::NemuInputCapabilityUnsupported,
        HostLocation::ExecuteInput,
        RuntimeErrorCode::InvalidRequest,
    )
}

/// Workflow #463, the key train (register §1.447, "Train"; KB-1 fix round 1's ruling R3, whose
/// code the coordinator corrected): the refusal of a key the instance's input backend does not
/// send, on an input other than the Nemu input that sends the key vocabulary alone
/// (`adb_shell_input`), before anything is sent and before an intent is written
/// (`input_key_unsupported`). The Nemu input keeps its own refusal ([`input_capability_refusal`]).
fn input_key_refusal() -> RuntimeHostError {
    RuntimeHostError::request(
        HostCode::InputKeyUnsupported,
        HostLocation::ExecuteInput,
        RuntimeErrorCode::InvalidRequest,
    )
}

/// Workflow #515 ACIPB-WIRE fix round 1 (`contracts/device-binding.md`, "The ACIPB backends"):
/// whether a handset's ACIPB touch refuses an input for `problem` before anything is sent, as an
/// input it does not perform (`input_acipb_frame_required`, `input_acipb_unsupported`).
fn acipb_refuses_unsent(problem: actingcommand_device::AcipbProblem) -> bool {
    matches!(
        problem.landing(),
        actingcommand_device::AcipbLanding::FrameRequired
            | actingcommand_device::AcipbLanding::Unsupported
    )
}

/// Workflow #515 ACIPB-WIRE fix round 1: the refusal of an input of the instance `instance_id`,
/// whose touch is ACIPB, for `problem`, nothing sent: `input_acipb_frame_required` for a coordinate
/// input that rests on no committed frame, `input_acipb_unsupported` for every other input it does
/// not perform, each with its cause `acipb_problem` and of no ladder class. The same at the
/// input's admission and when the session refuses it after the admission.
fn acipb_input_refusal(
    problem: actingcommand_device::AcipbProblem,
    instance_id: InstanceId,
) -> RuntimeHostError {
    let code = match problem.landing() {
        actingcommand_device::AcipbLanding::FrameRequired => HostCode::InputAcipbFrameRequired,
        _ => HostCode::InputAcipbUnsupported,
    };
    let mut refused = RuntimeHostError::request(
        code,
        HostLocation::ExecuteInput,
        RuntimeErrorCode::InvalidRequest,
    )
    .with_outcome_values(|outcome| outcome.acipb_problem(problem));
    refused.lifecycle.instance_id = Some(instance_id);
    refused
}

/// Since 0.12.205 (`contracts/device-binding.md`, "Unbound handset"): the refusal of an application
/// command of `instance` when it is a handset the private binding file binds no device to; `None`
/// for every other instance. It names where it arose as the registry's own refusal does
/// (`device_endpoint_unbound`) and is not fatal, so it fences nothing: nothing was asked of a device.
/// A handset is not bound anew while a lease holds it, so what its registration says stands for the
/// whole command.
fn unbound_application_refusal(instance: &RegisteredInstance) -> Option<RuntimeHostError> {
    let (_, bound) = super::instance_rebind::handset_of(instance)?;
    if bound {
        return None;
    }
    let mut refused = RuntimeHostError::request(
        SharedCode::ApplicationBackendOperationFailed,
        HostLocation::ControlApplication,
        RuntimeErrorCode::BackendOperationFailed,
    )
    .with_diagnostic_detail(DiagnosticDetailDraft::new(
        "protocol",
        HostLocation::DeviceEndpointUnbound,
        "runtime_host",
        HostLocation::ControlApplication.as_str(),
    ));
    refused.lifecycle.instance_id = Some(instance.instance_id());
    Some(refused)
}

/// What a committed input answers ([`HostShared::input_answer`]): the request's success and the
/// backend's input selection, as [`HostShared::input`] answers them, and, since 0.12.181 (the
/// coordinator's ruling of 12-19), the backend's span of the input, the one its `input.committed`
/// records (`touch_response_us`; none where it was not measured).
pub(super) struct InputAnswer {
    pub(super) success: OperationSuccess,
    pub(super) selection: Option<actingcommand_device::InputSelectionContext>,
    pub(super) touch_response_us: Option<u64>,
}

/// Workflow #437 MAPP-2a: whose application an application command drives.
#[derive(Clone, Copy)]
enum ApplicationOf<'a> {
    /// The instance the key's token names, on the key `ApplicationKey` says (every command
    /// before MAPP-2a).
    KeyHolder(ApplicationKey<'a>),
    /// Another member of the key holder's device group (`contracts/device-group.md`, "The switch
    /// before a run", step 2): its application, its registration and its links, on the key of
    /// the holder's run, which stays with that run whatever the command's result.
    Member(&'a RegisteredInstance),
}

impl HostShared {
    pub(super) fn input(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        action: &InputAction,
        connection_id: ConnectionId,
        execution_provenance: ExecutionBackendProvenance,
        context: RuntimeInputContext,
    ) -> Result<
        (
            OperationSuccess,
            Option<actingcommand_device::InputSelectionContext>,
        ),
        RequestFailure,
    > {
        self.input_answer(
            request,
            token,
            action,
            connection_id,
            execution_provenance,
            context,
        )
        .map(|answer| (answer.success, answer.selection))
    }

    /// The input of [`Self::input`], answered with the backend's span of the input beside its
    /// success and its selection ([`InputAnswer`]). Since 0.12.181 (the coordinator's ruling of
    /// 12-19) a contained run takes it, so that a step it does not confirm names the span of its
    /// last committed input; every record of the input is as [`Self::input`] writes it.
    ///
    /// Every input of the host passes here: a run's (its control in `context`), a client's
    /// `Input`, a Lab operation's, a reset. Workflow #522 BOOK-B2 (the coordinator's rulings of
    /// 12-20, ruling 7): an input no run sent that was not denied before its device moved the
    /// instance outside any run: its resource book stops (`outside_input`,
    /// `HostShared::book_outside_input`). Nothing of the book changes the input's answer. Workflow
    /// #526 standby: such an input is noted on its device whether books are in use or not
    /// (`HostShared::note_device_acted`).
    pub(super) fn input_answer(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        action: &InputAction,
        connection_id: ConnectionId,
        execution_provenance: ExecutionBackendProvenance,
        context: RuntimeInputContext,
    ) -> Result<InputAnswer, RequestFailure> {
        let outside_run = context.input_control.is_none();
        let answered = self.send_input(
            request,
            token,
            action,
            connection_id,
            execution_provenance,
            context,
        );
        if outside_run
            && !answered
                .as_ref()
                .is_err_and(|failure| failure.state == RuntimeReceiptState::Denied)
        {
            self.note_device_acted(token.instance_id())
                .map_err(RequestFailure::poison_without_terminal)?;
            self.book_outside_input(token.instance_id(), request.request_id());
        }
        answered
    }

    /// [`Self::input_answer`] before the book of an input no run sent.
    fn send_input(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        action: &InputAction,
        connection_id: ConnectionId,
        execution_provenance: ExecutionBackendProvenance,
        context: RuntimeInputContext,
    ) -> Result<InputAnswer, RequestFailure> {
        let RuntimeInputContext {
            run_links,
            source_step_action_id,
            before_frame_id,
            input_frame,
            input_control,
            live,
        } = context;
        let (resolved, transferred) = {
            let instance_guard = self.instance_guard(token.instance_id())?;
            let admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
            let resolved = self.validated_instance(request, token, connection_id)?;
            if let Some(window) = &live {
                window.validate(self, token, &resolved)?;
            }
            let transferred =
                self.transfer_preempted_while_guarded(token, connection_id, &admission)?;
            (resolved, transferred)
        };
        if resolved.provenance() != execution_provenance {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ExecutionBackendProvenanceMismatch,
                    HostLocation::ExecuteInput,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        if transferred {
            return Err(self.scheduler_denied_error(
                request,
                Some(token.instance_id()),
                Some(token.lease_id()),
                resolved.audit_endpoint(),
                RuntimeHostError::scheduler(
                    HostLocation::InputPreemptedAtSafeBoundary,
                    &SchedulerError::TransferNotSafe,
                ),
            )?);
        }
        // Workflow #479 F-2 fix round 1 (`contracts/device-binding.md`, "An iOS handset"): an
        // instance whose device system has no backend in this build is refused here, before the
        // Nemu input's check, the key table, the frame, the read of its screen or any backend of its
        // stand-in registration is looked at: `input_backend_open_failed`
        // caused by `device_system_backend_missing`, denied; nothing is recorded or changed.
        // Workflow #479 IOS-RUN: an iOS handset's coordinate inputs and reset pass, its key and
        // text are refused here as before (`acib` sends neither).
        if let Some(refused) = super::lease::device_system_refusal(
            &resolved,
            super::lease::DeviceOperation::of_input(action),
            HostLocation::ExecuteInput,
        ) {
            return Err(RequestFailure::request(
                refused,
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        // Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The input"): an
        // iOS handset's touch presses only on the frame the input was decided on, whose size and
        // orientation it sends: a coordinate input that names none is denied here, before the
        // orientation is read and before its intent (`input_ios_frame_required`); nothing is sent.
        if resolved.handset_system() == Some(actingcommand_contract::DeviceSystem::Ios)
            && super::foreground::coordinate_input(action)
            && input_frame.is_none()
        {
            let mut refused = RuntimeHostError::request(
                HostCode::InputIosFrameRequired,
                HostLocation::ExecuteInput,
                RuntimeErrorCode::InvalidRequest,
            );
            refused.lifecycle.instance_id = Some(resolved.instance_id());
            return Err(RequestFailure::request(
                refused,
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        // Workflow #515 ACIPB-WIRE fix round 1 (`contracts/device-binding.md`, "The ACIPB
        // backends"): a handset whose touch is ACIPB presses only on the screen of a frame the
        // Runtime committed, and only what its session takes. An input it does not perform is
        // denied here, before its intent, nothing sent, on a code of no ladder class
        // (`acipb_admission`). Since 0.12.206 a press on a window's live video rests on no frame but on
        // the screen its touch read, which bounds its points and its plan the same way.
        let on_screen = live.as_ref().and_then(LiveInput::video_press).is_some();
        let screen = live
            .as_ref()
            .and_then(LiveInput::video_press)
            .map(|press| (press.screen().width, press.screen().height))
            .or(input_frame.map(|frame| (frame.width, frame.height)));
        if self.touch_is_acipb(&resolved.instance_alias)?
            && let Some(problem) = self.acipb_admission(&resolved.instance_alias, action, screen)?
        {
            return Err(RequestFailure::request(
                acipb_input_refusal(problem, resolved.instance_id()),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        // ISO-2b (#419 R1, ISO-M row E08): the run whose stop a stopped input reports.
        let stop_control = input_control.clone();
        let input_check = self
            .nemu_input_check(
                &resolved.instance_alias,
                token,
                connection_id,
                input_control,
                false,
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        // Workflow #308 SEL-L3b: the drag with a pause and a brake is a segmented plan too, which
        // the Nemu input performs as it performs the vertical-brake drag; Workflow #406 T3: and
        // the path drag. HS-4 (#402, design §4.4): and the long tap and the swipe, on their
        // step's frame as the tap; the reset needs no frame. Workflow #463 KB-1: and the back key,
        // on its step's frame as the tap. Since 0.12.190 every key given by Android's code and a
        // text of printable ASCII go out through the instance's adb and need no frame, as on the
        // other inputs that send them; any other key or text stays refused.
        let nemu_support = input_check
            .as_ref()
            .map(|_| actingcommand_device::NemuInputSupport::of(action));
        // Workflow #463 KB-1 fix round 1 (the coordinator's ruling R3 of 11-16): an input that
        // sends the keys of the key vocabulary alone (`DeviceKey::sent_alone_by`:
        // `adb_shell_input`) refuses every other key here, before anything is sent and before an
        // intent is written, with `input_key_unsupported` (the key train).
        let key_outside_vocabulary = match action {
            InputAction::Key { key } if actingcommand_device::DeviceKey::named(key).is_none() => {
                self.sends_key_vocabulary_alone(&resolved.instance_alias)?
            }
            _ => false,
        };
        let refusal = if nemu_support == Some(actingcommand_device::NemuInputSupport::Unsupported) {
            Some(input_capability_refusal())
        } else if key_outside_vocabulary {
            Some(input_key_refusal())
        } else {
            None
        };
        if let Some(refusal) = refusal {
            return Err(RequestFailure::request(
                refusal,
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        if nemu_support == Some(actingcommand_device::NemuInputSupport::InFrame)
            && input_frame.is_none()
            && !on_screen
        {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    SharedCode::NemuInputFrameRequired,
                    HostLocation::ExecuteInput,
                    RuntimeErrorCode::InvalidRequest,
                ),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        if let Some(reference) = input_frame {
            self.execution()?
                .resolve_input_frame(&resolved.instance_alias, reference)
                .map_err(|error| {
                    RequestFailure::request(
                        RuntimeHostError::request(
                            HostCode::InputFrameUnavailable,
                            HostLocation::ResolveInputFrame,
                            RuntimeErrorCode::InvalidRequest,
                        )
                        .with_native_detail(error.to_string()),
                        RuntimeReceiptState::Denied,
                        None,
                    )
                })?;
        }
        // Since 0.12.185 (the owner's decision of 12-24; the coordinator's rulings of 12-25 on the
        // foreground gate) no input of an emulator or an Android handset asks which application is
        // in front, and since 0.12.196 none of an iOS handset does. Its coordinate input reads the
        // interface's orientation for the frame it was decided on (above: one that names none was
        // denied), after the frame is resolved and before the input is prepared
        // (`contracts/device-binding.md`, "An iOS handset", "The orientation before an input").
        if resolved.provenance() == ExecutionBackendProvenance::PhysicalDevice
            && resolved.handset_system() == Some(actingcommand_contract::DeviceSystem::Ios)
            && super::foreground::coordinate_input(action)
            && let Some(frame) = input_frame
        {
            self.require_ios_orientation(
                request,
                token,
                &resolved,
                action,
                run_links,
                (frame, live.is_some()),
            )?;
        }
        let before_frame_id = input_frame.map(|frame| frame.frame_id).or(before_frame_id);
        // Workflow #387 D1c-F: every producer refused an invalid action before this point (a
        // request by its contract check, a pack's action at admission and when it was built), so
        // a plan that still cannot be prepared is a Runtime-internal defect of this one action.
        // It ends this work as an error before any device input; the Runtime goes on.
        let prepared_action = self
            .execution()?
            .prepare_input(action.clone())
            .map_err(|error| {
                RequestFailure::request(
                    RuntimeHostError::request(
                        error.code(),
                        HostLocation::PrepareInput,
                        RuntimeErrorCode::InvalidRequest,
                    ),
                    RuntimeReceiptState::Failed,
                    None,
                )
            })?;
        let execution_plan = input_execution_plan_record(&prepared_action)
            .map_err(RequestFailure::poison_without_terminal)?;
        self.append_scheduler_admitted_for_token(request, token, resolved.audit_endpoint())?;
        let action_id = self
            .events
            .action_id()
            .map_err(RequestFailure::poison_without_terminal)?;
        let mut links = self.events.request_links(
            request,
            Some(token.instance_id()),
            Some(token.lease_id()),
            Some(action_id),
        );
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
        }
        let (source, module, success_effect, backend_failure_effect) = match execution_provenance {
            ExecutionBackendProvenance::PhysicalDevice => (
                EventSource::Device,
                OriginModule::DeviceProxy,
                DefiniteEffectDisposition::Performed,
                EffectDisposition::Indeterminate,
            ),
            ExecutionBackendProvenance::FixtureSimulation => (
                EventSource::Lab,
                OriginModule::Actinglab,
                DefiniteEffectDisposition::NotPerformed,
                EffectDisposition::NotPerformed,
            ),
        };
        let event_action = action.event_action();
        let intent_payload = InputPayloadDraft::intent_with_provenance(
            action.clone(),
            execution_plan,
            source_step_action_id,
            before_frame_id,
            execution_audit(execution_provenance, resolved.audit_endpoint()),
        );
        let intent = self
            .events
            .draft(
                EventSeverity::Info,
                source,
                module,
                EventActor::Runtime,
                links.clone(),
                intent_payload,
            )
            .and_then(|draft| self.events.sanitize(draft))
            .map_err(RequestFailure::poison_without_terminal)?;
        let plan = CriticalEventPlan::new(CriticalOperation::DeviceWrite, intent)
            .map_err(|_| RequestFailure::poison_without_terminal(critical_plan_error()))?;
        let endpoint = resolved.audit_endpoint.clone();
        let instance_alias = resolved.instance_alias.clone();
        let outcome_links = links.clone();
        let lifecycle_links = links.clone();
        let close_links = links.clone();
        let failure_links = links;
        let action_for_worker = prepared_action;
        let mut destructive_step = None;
        // Workflow #463 KB-1 fix round 1 (R2): the backend refused the input as its capability's
        // refusal, before it sent anything; the input is then denied.
        let mut capability_refused = false;
        // The outcome and its fact invalidations precede the next admission's intent freeze.
        // Acquire only after the device action: its lifecycle writes take this gate too.
        let outcome_fact_gate = RefCell::new(None);
        let outcome_gate_error = RefCell::new(None);
        let lock_outcome_facts =
            || match lock(&self.fact_write_gate, HostLocation::CommitInputOutcome) {
                Ok(gate) => {
                    *outcome_fact_gate.borrow_mut() = Some(gate);
                    Ok(())
                }
                Err(error) => {
                    *outcome_gate_error.borrow_mut() = Some(error);
                    Err(actingcommand_contract::SanitizationError::fingerprinter_failure())
                }
            };
        let execution = self.execution()?;
        let result = execute_critical(
            &self.ledger,
            self.events.fingerprinter(),
            plan,
            || {
                // Since 0.12.206: the intent of a press on a window's video names a picture. It is
                // stored whatever comes of the press, and what the press was made on is recorded.
                if let Some(press) = live.as_ref().and_then(LiveInput::video_press)
                    && let Err(error) = press.intent_written(self, lifecycle_links.clone())
                {
                    return CriticalActionReport::Failed {
                        error: ActionFailure::poison(error),
                        effect: EffectDisposition::NotPerformed,
                    };
                }
                // The ledger may have taken time to commit the intent. A revoked
                // window cannot start a write even if its lease still exists.
                if let Some(window) = &live
                    && let Err(refusal) = window.validate(self, token, &resolved)
                {
                    capability_refused = refusal.state == RuntimeReceiptState::Denied;
                    return CriticalActionReport::Failed {
                        error: if refusal.poison_runtime {
                            ActionFailure::poison(*refusal.error)
                        } else {
                            ActionFailure::scheduler(*refusal.error)
                        },
                        effect: EffectDisposition::NotPerformed,
                    };
                }
                let destructive = lock(&self.scheduler, HostLocation::BeginDestructiveInput)
                    .and_then(|mut scheduler| {
                        scheduler
                            .begin_destructive_step(token, connection_id, self.monotonic_ms()?)
                            .map_err(|error| {
                                RuntimeHostError::scheduler(
                                    HostLocation::BeginDestructiveInput,
                                    &error,
                                )
                                .naming_lease(token.lease_id())
                            })
                    });
                let witness = match destructive {
                    Ok(witness) => Arc::new(witness),
                    Err(error) => {
                        return CriticalActionReport::Failed {
                            error: ActionFailure::scheduler(error),
                            effect: EffectDisposition::NotPerformed,
                        };
                    }
                };
                destructive_step = Some(Arc::clone(&witness));
                let registration = match self.mark_resources_in_use() {
                    Ok(registration) => registration,
                    Err(error) => {
                        return CriticalActionReport::Failed {
                            error: ActionFailure::poison(error),
                            effect: EffectDisposition::NotPerformed,
                        };
                    }
                };
                let check = input_check.map(|check| check.fenced(Arc::clone(&witness)));
                let backend_result = match live.as_ref().map(|window| (window, &window.basis)) {
                    Some((window, LiveBasis::Picture(frame))) => execution.input_on_control_frame(
                        &frame.producer,
                        action_for_worker,
                        frame.reference,
                        window.fenced(Arc::clone(&witness), check),
                        witness,
                        registration,
                    ),
                    Some((window, LiveBasis::Screen(press))) => execution.input_on_screen(
                        press.reader(),
                        action_for_worker,
                        press.screen(),
                        window.fenced(Arc::clone(&witness), check),
                        witness,
                        registration,
                    ),
                    None => execution.input_prepared_in_frame(
                        &instance_alias,
                        action_for_worker,
                        input_frame,
                        check,
                        witness,
                        registration,
                    ),
                };
                match backend_result {
                    Ok(outcome) => {
                        if let Err(error) = self.append_session_opens(
                            Ok(&outcome.backend_open_observations),
                            lifecycle_links.clone(),
                            source,
                            module,
                            live.is_some(),
                        ) {
                            return CriticalActionReport::Failed {
                                error: ActionFailure::poison(error),
                                effect: success_effect.into(),
                            };
                        }
                        if let Some(recovery) = outcome.recovery
                            && let Err(error) = self.append_event_raw(
                                EventSeverity::Warning,
                                EventSource::Runtime,
                                OriginModule::Runtime,
                                EventActor::Runtime,
                                lifecycle_links.clone(),
                                RuntimePayloadDraft::adb_target_recovery(
                                    self.owner_epoch,
                                    recovery,
                                ),
                            )
                        {
                            return CriticalActionReport::Failed {
                                error: ActionFailure::poison(error),
                                effect: backend_failure_effect,
                            };
                        }
                        CriticalActionReport::Succeeded {
                            value: (
                                outcome.selection,
                                self.committed_touch_response(outcome.touch_response_us),
                            ),
                            effect: success_effect,
                        }
                    }
                    Err(error) => {
                        // A confirmed open refusal has no gesture. Preserve the
                        // opener's own report, cause and cleanup, just as for a
                        // refusal of Down. No such inference on a move or lift.
                        let no_press = live
                            .as_ref()
                            .and_then(|window| window.no_press(action, &error));
                        let backend_failure_effect = if no_press.is_some() {
                            EffectDisposition::NotPerformed
                        } else {
                            backend_failure_effect
                        };
                        if let Err(writer) = self.append_session_opens(
                            Err(&error),
                            lifecycle_links.clone(),
                            source,
                            module,
                            live.is_some(),
                        ) {
                            return CriticalActionReport::Failed {
                                error: ActionFailure::poison(writer),
                                effect: backend_failure_effect,
                            };
                        }
                        if let Some(recovery) =
                            error.adb_recovery().filter(|report| report.recovered)
                            && let Err(failure) = self.append_event_raw(
                                EventSeverity::Warning,
                                EventSource::Runtime,
                                OriginModule::Runtime,
                                EventActor::Runtime,
                                lifecycle_links.clone(),
                                RuntimePayloadDraft::adb_target_recovery(
                                    self.owner_epoch,
                                    recovery.clone(),
                                ),
                            )
                        {
                            return CriticalActionReport::Failed {
                                error: ActionFailure::poison(failure),
                                effect: backend_failure_effect,
                            };
                        }
                        CriticalActionReport::Failed {
                            error: match self.finish_input_failure(
                                error,
                                token,
                                destructive_step.take(),
                                connection_id,
                                close_links,
                            ) {
                                Ok(error) => {
                                    // Workflow #463 KB-1 fix round 1 (the coordinator's ruling R2
                                    // of 11-16): an input its backend refused before it sent
                                    // anything, because it does not perform it (the Nemu input's
                                    // refusal of a key or a text it does not send), its
                                    // resources not left unconfirmed and nothing merged into it,
                                    // is the input capability's refusal, as the host's own before
                                    // an intent: denied, its effect not performed, the lease kept.
                                    // Workflow #515 ACIPB-WIRE fix round 1: an input a handset's
                                    // ACIPB touch refused before it pressed anything because it
                                    // does not perform it (no committed frame, a point outside
                                    // it, a plan its session does not take, another key, a text)
                                    // is refused so too, on the code its admission refuses it
                                    // with, its record saying its effect not performed.
                                    let refused_unsent = error.resource_quiescence()
                                        != Some(ResourceQuiescence::Unconfirmed)
                                        && error.secondary_code().is_none()
                                        && error.lifecycle_causes().is_empty()
                                        && error.cleanup_cause().is_none();
                                    let refusal = match error.failure_context().acipb_failure() {
                                        Some(failure) if refused_unsent
                                            && no_press == Some(actingcommand_device::AcipbNoPress::Gesture)
                                            && failure.problem.landing() == actingcommand_device::AcipbLanding::FrameStale =>
                                        {
                                            live.as_ref().map(|window| window.refusal(&error))
                                        }
                                        Some(failure)
                                            if refused_unsent
                                                && acipb_refuses_unsent(failure.problem) =>
                                        {
                                            Some(acipb_input_refusal(
                                                failure.problem,
                                                token.instance_id(),
                                            ))
                                        }
                                        _ if refused_unsent
                                            && error.failure_context().input_unsupported() =>
                                        {
                                            Some(match &live {
                                                Some(window) => window.refusal(&error),
                                                None => input_capability_refusal(),
                                            })
                                        }
                                        _ => None,
                                    };
                                    if let Some(refusal) = refusal {
                                        capability_refused = true;
                                        return CriticalActionReport::Failed {
                                            error: ActionFailure {
                                                diagnostic: DiagnosticCode::CommandRejected,
                                                effect: EffectDisposition::NotPerformed,
                                                release_after: false,
                                                destructive_started: false,
                                                ..ActionFailure::backend(refusal)
                                            },
                                            effect: EffectDisposition::NotPerformed,
                                        };
                                    }
                                    // ISO-2b (#419 R1, ISO-M row E08): an input that its
                                    // operation check stopped, its resources not left
                                    // unconfirmed, fails only its operation with the run's or
                                    // the lease's own code; the device is not at fault. A failure
                                    // that carries a second one (a close that failed with its
                                    // resources confirmed, merged as its cleanup) stays the
                                    // kernel's, so that failure is recorded too (Fail Loud).
                                    let stopped = match error.failure_context().input_check_stop() {
                                        Some(stop)
                                            if error.resource_quiescence()
                                                != Some(ResourceQuiescence::Unconfirmed)
                                                && error.secondary_code().is_none()
                                                && error.lifecycle_causes().is_empty()
                                                && error.cleanup_cause().is_none() =>
                                        {
                                            match self.input_check_stop_failure(
                                                stop,
                                                stop_control.as_deref(),
                                                token,
                                                connection_id,
                                            ) {
                                                Ok(stopped) => stopped,
                                                Err(error) => {
                                                    return CriticalActionReport::Failed {
                                                        error: ActionFailure::poison(error),
                                                        effect: backend_failure_effect,
                                                    };
                                                }
                                            }
                                        }
                                        _ => None,
                                    };
                                    // W2-E (#419 R1, ISO-M rows E13, A05): an input that met its
                                    // session closing, its endpoint changed or its frame no
                                    // longer committed fails only the input, as at a capture;
                                    // a device fault (E02) keeps the kernel's severity.
                                    let mut failure =
                                        ActionFailure::backend(stopped.unwrap_or_else(|| {
                                            RuntimeHostError::input_backend(
                                                HostLocation::ExecuteInputBackend,
                                                &error,
                                                token.instance_id(),
                                            )
                                        }));
                                    failure.destructive_started = false;
                                    if no_press.is_some() {
                                        failure.effect = EffectDisposition::NotPerformed;
                                    }
                                    failure
                                }
                                Err(error) => ActionFailure::poison(error),
                            },
                            effect: backend_failure_effect,
                        }
                    }
                }
            },
            |(_, touch_response_us), effect| {
                lock_outcome_facts()?;
                self.events
                    .draft(
                        EventSeverity::Info,
                        source,
                        module,
                        EventActor::Runtime,
                        outcome_links,
                        InputPayloadDraft::committed_with_touch_response(
                            event_action,
                            effect.into(),
                            *touch_response_us,
                            execution_audit(execution_provenance, &endpoint),
                        ),
                    )
                    .map_err(|_| actingcommand_contract::SanitizationError::fingerprinter_failure())
            },
            |error, effect| {
                lock_outcome_facts()?;
                let audit = execution_audit(execution_provenance, &endpoint);
                let payload = InputPayloadDraft::failed_with_causes(
                    event_action,
                    error.diagnostic,
                    effect,
                    error.error.record_outcome(),
                    error.error.diagnostic_detail().cloned(),
                    error.error.cleanup_cause().cloned(),
                    audit,
                );
                self.events
                    .draft(
                        EventSeverity::Error,
                        source,
                        module,
                        EventActor::Runtime,
                        failure_links,
                        payload,
                    )
                    .map_err(|_| actingcommand_contract::SanitizationError::fingerprinter_failure())
            },
        );
        let outcome_fact_gate = outcome_fact_gate.into_inner();
        if let Some(error) = outcome_gate_error.into_inner() {
            return Err(RequestFailure::poison_without_terminal(error));
        }
        if matches!(&result, Ok(_) | Err(CriticalExecutionError::Action { .. })) {
            self.synchronize_fact_store_under_gate()
                .map_err(RequestFailure::poison_without_terminal)?;
        }
        // Cleanup and pipeline observation may append events and must run outside this gate.
        drop(outcome_fact_gate);
        match result {
            Ok(receipt) => {
                self.finish_destructive_input(destructive_step.take(), connection_id)?;
                self.transfer_preempted_if_ready(token, connection_id)?;
                self.observe_pipeline_event(receipt.outcome())
                    .map_err(RequestFailure::poison_without_terminal)?;
                let (selection, touch_response_us) = receipt.value().clone();
                Ok(InputAnswer {
                    success: OperationSuccess {
                        state: RuntimeReceiptState::Completed,
                        terminal: Some(terminal(receipt.outcome())),
                        result: RuntimeResult::InputCommitted { action_id },
                        failure_outcome: None,
                    },
                    selection,
                    touch_response_us,
                })
            }
            Err(CriticalExecutionError::Action {
                mut error, outcome, ..
            }) => {
                self.record_required_failure(&error.error, &outcome, lifecycle_links.clone())?;
                match self
                    .settle_unconfirmed_resources(
                        &error.error,
                        Some(token.instance_id()),
                        lifecycle_links,
                    )
                    .map_err(RequestFailure::poison_without_terminal)?
                {
                    UnconfirmedResources::Confirmed => {}
                    UnconfirmedResources::Retained => {
                        return Err(RequestFailure {
                            state: RuntimeReceiptState::Failed,
                            terminal: None,
                            error: Box::new(error.error.into_fatal()),
                            poison_runtime: true,
                            task_failure: error.task_failure.map(|evidence| *evidence),
                        });
                    }
                    // Workflow #403: the instance is fenced; the input fails non-fatally and
                    // ends as any backend failure does.
                    UnconfirmedResources::Fenced(fence) => {
                        fence_action_failure(&mut error, fence);
                        // The action's own step ends once its write authority is back.
                        error.destructive_started = destructive_step.is_some();
                    }
                }
                if error.destructive_started {
                    self.finish_destructive_input(destructive_step.take(), connection_id)?;
                }
                if error.transfer_after {
                    self.transfer_preempted_if_ready(token, connection_id)?;
                }
                let release_after = error.release_after;
                let failure = RequestFailure {
                    // Workflow #463 KB-1 fix round 1 (R2): a capability's refusal is a denial.
                    state: if capability_refused {
                        RuntimeReceiptState::Denied
                    } else {
                        RuntimeReceiptState::Failed
                    },
                    terminal: Some(terminal(&outcome)),
                    error: Box::new(error.error),
                    poison_runtime: error.poison_runtime,
                    task_failure: error.task_failure.map(|evidence| *evidence),
                };
                if release_after
                    && run_links.is_none()
                    && let Err(error) =
                        self.cleanup_token(token, connection_id, LeaseReleaseReason::BackendFailure)
                {
                    return Err(failure.replace_with_poison(error));
                }
                Err(failure)
            }
            Err(error) => Err(RequestFailure::poison_without_terminal(
                critical_execution_error(&error),
            )),
        }
    }

    /// The backend's span of a committed input as the host takes it: the kernel's measurement of
    /// the backend's action (`ExecutionInputOutcome::touch_response_us`), which its
    /// `input.committed` records and, since 0.12.181, a contained run's step keeps. Tests only:
    /// the next span a test scripted in its place, while one is left
    /// (`RuntimeHost::script_touch_responses_for_test`); the record and the run take that one.
    fn committed_touch_response(&self, measured: Option<u64>) -> Option<u64> {
        #[cfg(test)]
        if let Some(scripted) = self
            .touch_responses_for_test
            .lock()
            .ok()
            .and_then(|mut scripted| scripted.pop_front())
        {
            return Some(scripted);
        }
        measured
    }

    /// Workflow #463 KB-1 fix round 1 (the coordinator's ruling R3 of 11-16): whether the touch
    /// backend the instance `alias` is configured with sends the keys of the key vocabulary alone
    /// (`DeviceKey::sent_alone_by`); `false` for an instance whose configuration names none.
    fn sends_key_vocabulary_alone(&self, alias: &str) -> Result<bool, RequestFailure> {
        let resolved = self.execution()?.resolve(alias).map_err(|error| {
            RequestFailure::poison_without_terminal(RuntimeHostError::execution(
                HostLocation::ExecuteInput,
                &error,
            ))
        })?;
        Ok(resolved
            .configuration()
            .and_then(|configuration| {
                actingcommand_device::TouchBackendChoice::parse(&configuration.input_backend).ok()
            })
            .is_some_and(actingcommand_device::DeviceKey::sent_alone_by))
    }

    /// Workflow #515 ACIPB-WIRE fix round 1: whether the touch backend the instance `alias` is
    /// configured with is ACIPB; `false` for an instance whose configuration names none, and for
    /// one the registry no longer resolves, whose input then fails at its execution with that
    /// failure's own code (this check reads memory only and refuses nothing of its own).
    fn touch_is_acipb(&self, alias: &str) -> Result<bool, RequestFailure> {
        let Ok(resolved) = self.execution()?.resolve(alias) else {
            return Ok(false);
        };
        Ok(resolved.configuration().and_then(|configuration| {
            actingcommand_device::TouchBackendChoice::parse(&configuration.input_backend).ok()
        }) == Some(actingcommand_device::TouchBackendChoice::Acipb))
    }

    /// Workflow #515 ACIPB-WIRE fix round 1 (`contracts/device-binding.md`, "The ACIPB backends"):
    /// the cause an instance whose touch is ACIPB refuses `action` for at its admission, before
    /// anything is written or sent: a coordinate input that rests on no screen, of no frame it names
    /// and of no window's press (`frame_missing`); one whose point lies outside that screen, `screen`
    /// wide and high (`point_outside`) or whose plan's longest gap between two
    /// frames is not under the idle time of the touch's last open less one second
    /// (`plan_unusable`; with no open yet, the session's own check refuses it the same way); a key
    /// other than the back key (`key_unsupported`); a text (`text_unsupported`). `None` lets the
    /// input go on. A plan that cannot be prepared is left to the preparation's own failure.
    fn acipb_admission(
        &self,
        alias: &str,
        action: &InputAction,
        screen: Option<(u32, u32)>,
    ) -> Result<Option<actingcommand_device::AcipbProblem>, RequestFailure> {
        use actingcommand_device::{AcipbProblem, InputBridgeGesture};
        if let InputAction::Text { .. } = action {
            return Ok(Some(AcipbProblem::TextUnsupported));
        }
        if let InputAction::Key { key } = action {
            return Ok(actingcommand_device::DeviceKey::named(key)
                .is_none()
                .then_some(AcipbProblem::KeyUnsupported));
        }
        if !super::foreground::coordinate_input(action) {
            return Ok(None);
        }
        let Some((width, height)) = screen else {
            return Ok(Some(AcipbProblem::FrameMissing));
        };
        let gesture = match PreparedInputAction::try_from(action.clone()) {
            Ok(PreparedInputAction::Direct(InputAction::Tap { x, y })) => {
                InputBridgeGesture::Tap { at: (x, y) }
            }
            Ok(PreparedInputAction::Direct(InputAction::LongTap { x, y, duration_ms })) => {
                InputBridgeGesture::LongTap {
                    at: (x, y),
                    hold_ms: duration_ms,
                }
            }
            Ok(PreparedInputAction::Direct(InputAction::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration_ms,
            })) => InputBridgeGesture::Swipe {
                from: (x1, y1),
                to: (x2, y2),
                duration_ms,
            },
            Ok(PreparedInputAction::SegmentedSwipe(plan)) => InputBridgeGesture::Drag(plan),
            Ok(PreparedInputAction::Direct(_)) | Err(_) => return Ok(None),
        };
        let idle_timeout = self.execution()?.acipb_idle_timeout(alias);
        Ok(actingcommand_device::acipb_gesture_refusal(
            &gesture,
            width,
            height,
            idle_timeout,
        ))
    }

    /// Drives the assigned application under an existing lease. `run_links` carries the task
    /// and run ids when the action is a task package's `application` effect (slice #316-B3),
    /// so the `application.*` events sit inside the run's chain. `key` says whose key `token`
    /// is (#411 A47): a ladder's stays with the ladder when the command fails.
    pub(super) fn application_control(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        action: ApplicationLifecycleAction,
        connection_id: ConnectionId,
        run_links: Option<RuntimeRunLinks>,
        key: ApplicationKey<'_>,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.application_control_for_step(
            request,
            token,
            action,
            connection_id,
            run_links,
            key,
            None,
        )
    }

    /// [`Self::application_control`]; Workflow #501 P2: `source_step` the step of an external
    /// step's proxy program that asked for the action, which its `application.intent` names
    /// (ledger revision 14, `source_step_action_id`); `None` for every other command, whose
    /// records keep their bytes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn application_control_for_step(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        action: ApplicationLifecycleAction,
        connection_id: ConnectionId,
        run_links: Option<RuntimeRunLinks>,
        key: ApplicationKey<'_>,
        source_step: Option<ActionId>,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.control_application_of(
            request,
            token,
            action,
            connection_id,
            run_links,
            ApplicationOf::KeyHolder(key),
            source_step,
        )
    }

    /// Workflow #437 MAPP-2a (`contracts/device-group.md`, "The switch before a run", step 2):
    /// `action` on the application of `member`, another member of the device group whose key
    /// `token` is (the key of the run the switch serves). The token is validated as the device's
    /// key; the command's records (`scheduler.admitted`, `application.*`, a failure's) carry the
    /// member's links and the member's endpoint, its resources are prepared under the key, and
    /// a fatal failure of its own application backend fences the member. The key stays with the
    /// run whatever the result. A member that is not another member of the token's device group
    /// of several is refused before anything (`instance_mismatch`).
    pub(super) fn control_member_application(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        member: &RegisteredInstance,
        action: ApplicationLifecycleAction,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let holder = token.instance_id();
        if !self.in_group_of_several(holder)
            || member.instance_id() == holder
            || !self.device_members(holder).contains(&member.instance_id())
        {
            return Err(RequestFailure::request(
                super::switch::member_mismatch(),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        self.control_application_of(
            request,
            token,
            action,
            connection_id,
            None,
            ApplicationOf::Member(member),
            None,
        )
    }

    /// [`Self::send_application_command`]; Workflow #526 standby: a command no run sent (a client's
    /// start, restart or stop, a ladder's, the switch's stop of another member, the idle action's
    /// close) that was not denied before its device is noted on it (`HostShared::note_device_acted`);
    /// a run's own is the run's, which was noted as it began. Workflow #526 rest here, fix round 3: the
    /// switch's stop of another member is no work by itself (`HostShared::note_device_upkeep`).
    #[allow(clippy::too_many_arguments)]
    fn control_application_of(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        action: ApplicationLifecycleAction,
        connection_id: ConnectionId,
        run_links: Option<RuntimeRunLinks>,
        of: ApplicationOf<'_>,
        source_step: Option<ActionId>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let outside_run = run_links.is_none();
        let controlled = self.send_application_command(
            request,
            token,
            action,
            connection_id,
            run_links,
            of,
            source_step,
        );
        if outside_run
            && !controlled
                .as_ref()
                .is_err_and(|failure| failure.state == RuntimeReceiptState::Denied)
        {
            let noted = match of {
                ApplicationOf::KeyHolder(_) => self.note_device_acted(token.instance_id()),
                ApplicationOf::Member(_) => self.note_device_upkeep(token.instance_id()),
            };
            noted.map_err(RequestFailure::poison_without_terminal)?;
        }
        controlled
    }

    #[allow(clippy::too_many_arguments)]
    fn send_application_command(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        action: ApplicationLifecycleAction,
        connection_id: ConnectionId,
        run_links: Option<RuntimeRunLinks>,
        of: ApplicationOf<'_>,
        source_step: Option<ActionId>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let (member, key) = match of {
            ApplicationOf::KeyHolder(key) => (None, Some(key)),
            ApplicationOf::Member(member) => (Some(member), None),
        };
        let target = match member {
            Some(member) => member.instance_id(),
            None => token.instance_id(),
        };
        self.require_physical_instance_id(target)?;
        let (resolved, transferred) = {
            let instance_guard = self.instance_guard(token.instance_id())?;
            let admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
            let holder = self.validated_instance(request, token, connection_id)?;
            let transferred =
                self.transfer_preempted_while_guarded(token, connection_id, &admission)?;
            let resolved = member.cloned().unwrap_or(holder);
            // Idle and recovery checked before their first query on this key. Other commands
            // outside a run must check now. Every path still asks the live hold below.
            if !transferred
                && run_links.is_none()
                && !matches!(key, Some(ApplicationKey::CheckedStop(_)))
                && resolved.unresolved_emulator().is_none()
                && let Some(refused) =
                    self.emulator_action_refusal(target, &resolved.instance_alias)?
            {
                return Err(RequestFailure::request(
                    refused,
                    RuntimeReceiptState::Denied,
                    None,
                ));
            }
            (resolved, transferred)
        };
        if transferred {
            return Err(self.scheduler_denied_error(
                request,
                Some(token.instance_id()),
                Some(token.lease_id()),
                resolved.audit_endpoint(),
                RuntimeHostError::scheduler(
                    HostLocation::ApplicationLifecyclePreemptedAtSafeBoundary,
                    &SchedulerError::TransferNotSafe,
                ),
            )?);
        }
        // Workflow #479 F-2 fix round 1 (`contracts/device-binding.md`, "An iOS handset"): an
        // application command on an instance whose device system has no backend in this build is
        // refused here, before its admission is recorded, its resources are prepared or any
        // backend of its stand-in registration is looked at: `application_backend_operation_failed`
        // caused by `device_system_backend_missing`, denied; nothing is recorded or changed.
        // Workflow #479 IOS-APP: an iOS handset's passes; its registry runs it through `acib`.
        if let Some(refused) = super::lease::device_system_refusal(
            &resolved,
            super::lease::DeviceOperation::Application,
            HostLocation::ControlApplication,
        ) {
            return Err(RequestFailure::request(
                refused,
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        self.append_scheduler_admitted_for(
            request,
            target,
            Some(token.lease_id()),
            resolved.audit_endpoint(),
        )?;
        let action_id = self
            .events
            .action_id()
            .map_err(RequestFailure::poison_without_terminal)?;
        let mut links = self.events.request_links(
            request,
            Some(target),
            Some(token.lease_id()),
            Some(action_id),
        );
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
        }
        let event_action = action.event_action();
        let audit = audit_endpoint(resolved.audit_endpoint());
        let intent_payload = match source_step {
            Some(step) => ApplicationPayloadDraft::intent_for_step(event_action, audit, step),
            None => ApplicationPayloadDraft::intent(event_action, audit),
        };
        let intent = self
            .events
            .draft(
                EventSeverity::Info,
                EventSource::Device,
                OriginModule::DeviceProxy,
                EventActor::Runtime,
                links.clone(),
                intent_payload,
            )
            .and_then(|draft| self.events.sanitize(draft))
            .map_err(RequestFailure::poison_without_terminal)?;
        let plan = CriticalEventPlan::new(CriticalOperation::ApplicationLifecycle, intent)
            .map_err(|_| RequestFailure::poison_without_terminal(critical_plan_error()))?;
        let endpoint = resolved.audit_endpoint.clone();
        let instance_alias = resolved.instance_alias.clone();
        let preparation_links = links.clone();
        let instance_guard = self.instance_guard(token.instance_id())?;
        let outcome_links = links.clone();
        let failure_links = links;
        let mut destructive_step = None;
        let execution = self.execution()?;
        let unbound = unbound_application_refusal(&resolved);
        let result = execute_critical(
            &self.ledger,
            self.events.fingerprinter(),
            plan,
            || {
                // Since 0.12.205: first of all, before the instance's session, the key's step or the
                // registry is asked anything.
                if let Some(refused) = &unbound {
                    return CriticalActionReport::Failed {
                        error: ActionFailure {
                            diagnostic: DiagnosticCode::CommandRejected,
                            effect: EffectDisposition::NotPerformed,
                            release_after: false,
                            destructive_started: false,
                            ..ActionFailure::backend(refused.clone())
                        },
                        effect: EffectDisposition::NotPerformed,
                    };
                }
                let admission =
                    match lock(&instance_guard, HostLocation::LockApplicationPreparation) {
                        Ok(admission) => admission,
                        Err(error) => {
                            return CriticalActionReport::Failed {
                                error: ActionFailure::poison(error),
                                effect: EffectDisposition::NotPerformed,
                            };
                        }
                    };
                // The admission guard was released between validation and this critical
                // action. A hold observed in that gap still prevents all endpoint use.
                if let Err(error) = self.check_held_emulator(target) {
                    return CriticalActionReport::Failed {
                        error: ActionFailure::scheduler(error),
                        effect: EffectDisposition::NotPerformed,
                    };
                }
                // ResourceClose is finished and its witness reclaimed before the separate
                // Business admission. Keep capture admission locked across both phases.
                match self.prepare_application_resources_result(
                    token,
                    target,
                    connection_id,
                    preparation_links.clone(),
                    &admission,
                ) {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => {
                        let mut failure = ActionFailure::backend(RuntimeHostError::execution(
                            HostLocation::PrepareApplicationResources,
                            &error,
                        ));
                        failure.destructive_started = false;
                        return CriticalActionReport::Failed {
                            error: failure,
                            effect: EffectDisposition::Indeterminate,
                        };
                    }
                    // Workflow #475 (`contracts/read-session-resource-close.md`): the key lapsed
                    // between its validation and this close, and the lapsed lease refused the
                    // close before it began (`expiry_close_refused`). Nothing was closed and no
                    // command was sent. As at the lease's expiry (#458) the refusal is recorded
                    // once, fences the instance whose session it is only and is owed under the
                    // key (`fence_expired_close_of`), still under the admission guard; the key's
                    // end (the command's own clean-up, the run's or the ladder's, or the expiry)
                    // makes the close once the lease has ended. The command answers the refusal
                    // as its own failure, before its step, as a lapsed key at its step does. A
                    // failure of the Runtime itself in the fence (its record) stays fatal.
                    // Fix round 1: the refusal the close met was made fatal where the close path
                    // built it (`retire_instance_resources`), so the command answers with a
                    // refusal of its own that is not: the scheduler's `lease_expired` naming the
                    // key's lease, built as its step builds one (below), at this preparation.
                    Err(refused) if self.expiry_close_refused(&refused.error) => {
                        if let Err(error) = self.fence_expired_close_of(
                            token,
                            target,
                            *refused.error,
                            preparation_links,
                        ) {
                            return CriticalActionReport::Failed {
                                error: ActionFailure::poison(error),
                                effect: EffectDisposition::Indeterminate,
                            };
                        }
                        return CriticalActionReport::Failed {
                            error: ActionFailure::scheduler(
                                RuntimeHostError::scheduler(
                                    HostLocation::PrepareApplicationResources,
                                    &SchedulerError::LeaseExpired,
                                )
                                .naming_lease(token.lease_id()),
                            ),
                            effect: EffectDisposition::NotPerformed,
                        };
                    }
                    Err(failure) => {
                        return CriticalActionReport::Failed {
                            error: ActionFailure::poison(*failure.error),
                            effect: EffectDisposition::Indeterminate,
                        };
                    }
                }
                let destructive = lock(&self.scheduler, HostLocation::BeginDestructiveApplication)
                    .and_then(|mut scheduler| {
                        scheduler
                            .begin_destructive_step(token, connection_id, self.monotonic_ms()?)
                            .map_err(|error| {
                                RuntimeHostError::scheduler(
                                    HostLocation::BeginDestructiveApplication,
                                    &error,
                                )
                                .naming_lease(token.lease_id())
                            })
                    });
                let witness = match destructive {
                    Ok(witness) => Arc::new(witness),
                    Err(error) => {
                        return CriticalActionReport::Failed {
                            error: ActionFailure::scheduler(error),
                            effect: EffectDisposition::NotPerformed,
                        };
                    }
                };
                destructive_step = Some(Arc::clone(&witness));
                let registration = match self.mark_resources_in_use() {
                    Ok(registration) => registration,
                    Err(error) => {
                        return CriticalActionReport::Failed {
                            error: ActionFailure::poison(error),
                            effect: EffectDisposition::NotPerformed,
                        };
                    }
                };
                if let Some(ApplicationKey::CheckedStop(Some(sent))) = key {
                    sent.set(true);
                }
                match execution.control_application_retained_with_registration_guard(
                    &instance_alias,
                    action,
                    witness,
                    registration,
                ) {
                    Ok(()) => CriticalActionReport::Succeeded {
                        value: (),
                        effect: DefiniteEffectDisposition::Performed,
                    },
                    Err(error) => CriticalActionReport::Failed {
                        error: ActionFailure::backend(RuntimeHostError::execution(
                            HostLocation::ExecuteApplicationBackend,
                            &error,
                        )),
                        effect: EffectDisposition::Indeterminate,
                    },
                }
            },
            |_, effect| {
                self.events
                    .draft(
                        EventSeverity::Info,
                        EventSource::Device,
                        OriginModule::DeviceProxy,
                        EventActor::Runtime,
                        outcome_links,
                        ApplicationPayloadDraft::completed(
                            event_action,
                            effect.into(),
                            audit_endpoint(&endpoint),
                        ),
                    )
                    .map_err(|_| actingcommand_contract::SanitizationError::fingerprinter_failure())
            },
            |error, effect| {
                let audit = audit_endpoint(&endpoint);
                // The refusal of an unbound handset alone says in this record where it arose, as its
                // `capture.failed` and `input.failed` do; every other failure's is as it was.
                let payload = match error.error.diagnostic_detail() {
                    Some(detail) if unbound.is_some() => {
                        ApplicationPayloadDraft::failed_with_detail(
                            event_action,
                            error.diagnostic,
                            effect,
                            error.error.record_outcome(),
                            detail.clone(),
                            audit,
                        )
                    }
                    _ => ApplicationPayloadDraft::failed(
                        event_action,
                        error.diagnostic,
                        effect,
                        audit,
                    ),
                };
                self.events
                    .draft(
                        EventSeverity::Error,
                        EventSource::Device,
                        OriginModule::DeviceProxy,
                        EventActor::Runtime,
                        failure_links,
                        payload,
                    )
                    .map_err(|_| actingcommand_contract::SanitizationError::fingerprinter_failure())
            },
        );
        match result {
            Ok(receipt) => {
                self.finish_destructive_input(destructive_step.take(), connection_id)?;
                self.transfer_preempted_if_ready(token, connection_id)?;
                Ok(OperationSuccess {
                    state: RuntimeReceiptState::Completed,
                    terminal: Some(terminal(receipt.outcome())),
                    result: RuntimeResult::ApplicationLifecycleCompleted { action_id, action },
                    failure_outcome: None,
                })
            }
            Err(CriticalExecutionError::Action {
                mut error, outcome, ..
            }) => {
                let mut failure_links = self.events.request_links(
                    request,
                    Some(target),
                    Some(token.lease_id()),
                    Some(action_id),
                );
                if let Some(run_links) = run_links {
                    failure_links = run_links.apply(failure_links);
                }
                self.record_required_failure(&error.error, &outcome, failure_links.clone())?;
                match self
                    .settle_unconfirmed_resources(&error.error, Some(target), failure_links.clone())
                    .map_err(RequestFailure::poison_without_terminal)?
                {
                    // #411 A46: a fatal failure of the instance's own application backend whose
                    // resources were confirmed fences the instance too, so the command fails
                    // non-fatally and ends as any backend failure does; it no longer carries the
                    // fatal projection that a ladder rung returned to the instance's worker,
                    // which marked the whole Runtime fatal. Workflow #437 MAPP-2a: the instance
                    // whose application the command drove (a member the switch stopped).
                    UnconfirmedResources::Confirmed => {
                        if let Some(fence) = self
                            .fence_application_backend_failure(&error.error, target, failure_links)
                            .map_err(RequestFailure::poison_without_terminal)?
                        {
                            fence_action_failure(&mut error, fence);
                        }
                    }
                    UnconfirmedResources::Retained => {
                        return Err(RequestFailure {
                            state: RuntimeReceiptState::Failed,
                            terminal: None,
                            error: Box::new(error.error.into_fatal()),
                            poison_runtime: true,
                            task_failure: None,
                        });
                    }
                    // Workflow #403: the instance is fenced; the application command fails
                    // non-fatally and ends as any backend failure does.
                    UnconfirmedResources::Fenced(fence) => {
                        fence_action_failure(&mut error, fence);
                        // The action's own step ends once its write authority is back.
                        error.destructive_started = destructive_step.is_some();
                    }
                }
                if error.destructive_started {
                    self.finish_destructive_input(destructive_step.take(), connection_id)?;
                }
                if error.transfer_after {
                    self.transfer_preempted_if_ready(token, connection_id)?;
                }
                let release_after = error.release_after;
                let failure = RequestFailure {
                    // Since 0.12.205: denied before its device, as an input refused unsent is.
                    state: if unbound.is_some() {
                        RuntimeReceiptState::Denied
                    } else {
                        RuntimeReceiptState::Failed
                    },
                    terminal: Some(terminal(&outcome)),
                    error: Box::new(error.error),
                    poison_runtime: error.poison_runtime,
                    task_failure: error.task_failure.map(|evidence| *evidence),
                };
                // #411 A47: a ladder's own command leaves the ladder's key with the ladder; before,
                // this backend-failure lease end released it, and the climb ended at its next
                // holding check (`recovery_ladder_key_lost`) instead of trying its next rung.
                // Workflow #437 MAPP-2a: so does a member's stop with the run the switch serves.
                if release_after
                    && run_links.is_none()
                    && key == Some(ApplicationKey::Own)
                    && let Err(error) =
                        self.cleanup_token(token, connection_id, LeaseReleaseReason::BackendFailure)
                {
                    return Err(failure.replace_with_poison(error));
                }
                Err(failure)
            }
            Err(error) => Err(RequestFailure::poison_without_terminal(
                critical_execution_error(&error),
            )),
        }
    }

    fn recover_safe_reset(
        &self,
        request: &RuntimeRequest,
        instance_id: InstanceId,
    ) -> Result<Option<OperationSuccess>, RequestFailure> {
        let events = self
            .ledger
            .query(EventQuery {
                request_id: Some(request.request_id()),
                ..EventQuery::default()
            })
            .map_err(|error| ledger_read_failure(&error, HostLocation::RecoverSafeReset))?;
        if events.is_empty() {
            return Ok(None);
        }
        if events.iter().any(|event| {
            event.links().correlation_id() != Some(&request.correlation_id())
                || event
                    .links()
                    .instance_id()
                    .is_some_and(|actual| actual != &instance_id)
        }) {
            return Err(safe_reset_replay_denied(
                HostCode::SafeResetRequestIdentityReused,
            ));
        }
        let c4_lifecycle = events.iter().any(|event| {
            matches!(
                event.event_type(),
                EventType::CliCommand | EventType::LabRequest
            )
        }) && events
            .iter()
            .any(|event| event.event_type() == EventType::CommandValidated);
        if !c4_lifecycle {
            return Err(safe_reset_replay_denied(HostCode::SafeResetRequestIdReused));
        }
        let committed = events
            .iter()
            .filter(|event| {
                event.event_type() == EventType::InputCommitted
                    && matches!(
                        event.payload(),
                        EventPayload::Input(InputPayload::Committed(detail))
                            if detail.action() == EventAction::InputReset
                    )
            })
            .collect::<Vec<_>>();
        let released = events
            .iter()
            .filter(|event| event.event_type() == EventType::LeaseReleased)
            .collect::<Vec<_>>();
        match (committed.as_slice(), released.as_slice()) {
            ([input], [release]) if input.sequence() < release.sequence() => {
                let action_id = input.links().action_id().copied().ok_or_else(|| {
                    RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                        HostCode::SafeResetActionIdMissing,
                        HostLocation::RecoverSafeReset,
                        RuntimeErrorCode::RuntimeHalted,
                    ))
                })?;
                Ok(Some(OperationSuccess {
                    state: RuntimeReceiptState::Completed,
                    terminal: Some(terminal(release)),
                    result: RuntimeResult::SafeResetCompleted { action_id },
                    failure_outcome: None,
                }))
            }
            ([], []) => Err(safe_reset_replay_denied(
                HostCode::SafeResetPreviousAttemptIncomplete,
            )),
            _ => Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::SafeResetDurableStateInconsistent,
                    HostLocation::RecoverSafeReset,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            )),
        }
    }

    pub(super) fn safe_reset(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        holder_id: actingcommand_contract::HolderId,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        if let Some(recovered) = self.recover_safe_reset(original, resolved.instance_id())? {
            return Ok(recovered);
        }
        self.append_request_lifecycle(
            original,
            request,
            resolved.instance_id(),
            EventAction::InputReset,
            None,
        )?;
        let token =
            self.await_input_lifecycle_claim(original, &resolved, holder_id, connection_id)?;
        let action = match self.input(
            request,
            &token,
            &InputAction::Reset,
            connection_id,
            ExecutionBackendProvenance::PhysicalDevice,
            RuntimeInputContext::default(),
        ) {
            Ok((success, _)) => success,
            Err(failure) => {
                return Err(self.cleanup_composite_failure(token, connection_id, failure));
            }
        };
        let RuntimeResult::InputCommitted { action_id } = action.result else {
            return Err(self.cleanup_composite_failure(
                token,
                connection_id,
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::SafeResetInputResultInvalid,
                    HostLocation::ExecuteSafeReset,
                    RuntimeErrorCode::RuntimeHalted,
                )),
            ));
        };
        let released =
            match self.release_lease(request, original.request_id(), &token, connection_id, None) {
                Ok(success) => success,
                Err(failure) => {
                    return Err(self.cleanup_composite_failure(token, connection_id, failure));
                }
            };
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: released.terminal,
            result: RuntimeResult::SafeResetCompleted { action_id },
            failure_outcome: None,
        })
    }

    fn recover_application_lifecycle(
        &self,
        request: &RuntimeRequest,
        instance_id: InstanceId,
        action: ApplicationLifecycleAction,
    ) -> Result<Option<OperationSuccess>, RequestFailure> {
        let events = self
            .ledger
            .query(EventQuery {
                request_id: Some(request.request_id()),
                ..EventQuery::default()
            })
            .map_err(|error| {
                ledger_read_failure(&error, HostLocation::RecoverApplicationLifecycle)
            })?;
        if events.is_empty() {
            return Ok(None);
        }
        if events.iter().any(|event| {
            event.links().correlation_id() != Some(&request.correlation_id())
                || event
                    .links()
                    .instance_id()
                    .is_some_and(|actual| actual != &instance_id)
        }) {
            return Err(application_replay_denied(
                HostCode::ApplicationLifecycleRequestIdentityReused,
            ));
        }
        let expected_action = action.event_action();
        let completed = events
            .iter()
            .filter(|event| {
                matches!(
                    event.payload(),
                    EventPayload::Application(ApplicationPayload::Completed(detail))
                        if detail.action() == expected_action
                )
            })
            .collect::<Vec<_>>();
        let released = events
            .iter()
            .filter(|event| event.event_type() == EventType::LeaseReleased)
            .collect::<Vec<_>>();
        match (completed.as_slice(), released.as_slice()) {
            ([application], [release]) if application.sequence() < release.sequence() => {
                let action_id = application.links().action_id().copied().ok_or_else(|| {
                    RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                        HostCode::ApplicationLifecycleActionIdMissing,
                        HostLocation::RecoverApplicationLifecycle,
                        RuntimeErrorCode::RuntimeHalted,
                    ))
                })?;
                Ok(Some(OperationSuccess {
                    state: RuntimeReceiptState::Completed,
                    terminal: Some(terminal(release)),
                    result: RuntimeResult::ApplicationLifecycleCompleted { action_id, action },
                    failure_outcome: None,
                }))
            }
            ([], []) => Err(application_replay_denied(
                HostCode::ApplicationLifecyclePreviousAttemptIncomplete,
            )),
            _ => Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ApplicationLifecycleDurableStateInconsistent,
                    HostLocation::RecoverApplicationLifecycle,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            )),
        }
    }

    pub(super) fn application_lifecycle(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        holder_id: actingcommand_contract::HolderId,
        action: ApplicationLifecycleAction,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        if let Some(recovered) =
            self.recover_application_lifecycle(original, resolved.instance_id(), action)?
        {
            return Ok(recovered);
        }
        self.append_request_lifecycle(
            original,
            request,
            resolved.instance_id(),
            action.event_action(),
            None,
        )?;
        let token =
            self.await_input_lifecycle_claim(original, &resolved, holder_id, connection_id)?;
        // Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run", "Where the
        // switch runs"): a `launch` or `restart` of a member of a device group of several stops
        // the member in front first (every other member with the front unknown), on the
        // request's key; the launch or restart itself then starts the member's application. A
        // failed stop fails the request with `application_switch_failed`, its key released. An
        // instance alone on its device, and a `stop`, never come here.
        if matches!(
            action,
            ApplicationLifecycleAction::Launch | ApplicationLifecycleAction::Restart
        ) && self.switch_applies(resolved.instance_id())
        {
            let links = self.events.request_links(
                request,
                Some(resolved.instance_id()),
                Some(token.lease_id()),
                None,
            );
            match self.stop_others_before_start(links, &token, connection_id) {
                Ok(Ok(_)) => {}
                Ok(Err(failure)) => {
                    return Err(self.cleanup_composite_failure(
                        token,
                        connection_id,
                        RequestFailure::request(failure, RuntimeReceiptState::Failed, None),
                    ));
                }
                Err(error) => {
                    return Err(self.cleanup_composite_failure(
                        token,
                        connection_id,
                        super::switch::switch_runtime_failure(error),
                    ));
                }
            }
        }
        let controlled = self.application_control(
            request,
            &token,
            action,
            connection_id,
            None,
            ApplicationKey::Own,
        );
        // Workflow #437 ORD-1c fix round 1 (`contracts/device-group.md`, "The member in front"): a
        // stop of the member in front, or a launch or restart whose own command failed after the
        // switch put the member in front, leaves its device with none in front. Workflow #526 rest
        // quiet: down after a stop done, not known after any command that failed.
        if let Some(loss) = super::switch::FrontLoss::after_effect(action, controlled.is_ok()) {
            self.forget_front(resolved.instance_id(), loss)?;
        }
        let executed = match controlled {
            Ok(success) => success,
            Err(failure) => {
                return Err(self.cleanup_composite_failure(token, connection_id, failure));
            }
        };
        let RuntimeResult::ApplicationLifecycleCompleted { action_id, .. } = executed.result else {
            return Err(self.cleanup_composite_failure(
                token,
                connection_id,
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::ApplicationLifecycleResultInvalid,
                    HostLocation::ExecuteApplicationLifecycle,
                    RuntimeErrorCode::RuntimeHalted,
                )),
            ));
        };
        let released =
            match self.release_lease(request, original.request_id(), &token, connection_id, None) {
                Ok(success) => success,
                Err(failure) => {
                    return Err(self.cleanup_composite_failure(token, connection_id, failure));
                }
            };
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: released.terminal,
            result: RuntimeResult::ApplicationLifecycleCompleted { action_id, action },
            failure_outcome: None,
        })
    }
}

impl HostShared {
    /// Workflow #369 Q-2, W-3: the claim of a safe reset or an application lifecycle command
    /// (`InputLifecycle`, with the scheduler's default lease TTL) waits at most
    /// `INPUT_LIFECYCLE_CLAIM_WAIT_MS` for its turn in the instance's queue. `named` is the
    /// registration the command named its instance by.
    fn await_input_lifecycle_claim(
        &self,
        original: &RuntimeRequest,
        named: &RegisteredInstance,
        holder_id: actingcommand_contract::HolderId,
        connection_id: ConnectionId,
    ) -> Result<LeaseToken, RequestFailure> {
        let lease_ttl_ms = lock(&self.scheduler, HostLocation::ReadInputLifecycleClaimTtl)?
            .config()
            .lease_ttl_ms;
        self.await_operator_claim(
            HostClaim {
                request: original,
                instance_alias: &named.instance_alias,
                holder_id,
                connection_id,
                kind: ClaimKind::InputLifecycle,
                priority: actingcommand_contract::LeasePriority::Normal,
                lease_ttl_ms,
            },
            named,
            INPUT_LIFECYCLE_CLAIM_WAIT_MS,
        )
    }
}

fn safe_reset_replay_denied(code: impl Into<Code>) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            code,
            HostLocation::RecoverSafeReset,
            RuntimeErrorCode::ProtocolInvalid,
        ),
        RuntimeReceiptState::Denied,
        None,
    )
}

fn application_replay_denied(code: impl Into<Code>) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            code,
            HostLocation::RecoverApplicationLifecycle,
            RuntimeErrorCode::ProtocolInvalid,
        ),
        RuntimeReceiptState::Denied,
        None,
    )
}

#[derive(Clone, Default)]
pub(super) struct RuntimeInputContext {
    pub(super) run_links: Option<RuntimeRunLinks>,
    pub(super) source_step_action_id: Option<ActionId>,
    pub(super) before_frame_id: Option<actingcommand_contract::FrameId>,
    pub(super) input_frame: Option<actingcommand_contract::InputFrameReference>,
    pub(super) input_control: Option<Arc<ContainedRunControl>>,
    pub(super) live: Option<LiveInput>,
}

fn input_execution_plan_record(
    prepared_action: &PreparedInputAction,
) -> RuntimeHostResult<Option<InputExecutionPlanRecord>> {
    let Some(plan) = prepared_action.segmented_swipe_plan() else {
        return Ok(None);
    };
    // The execution plan record (`maa_2_0`) is the vertical-brake drag's. Workflow #308 SEL-L3b
    // (register §1.58): the drag with a pause and a brake records none; its plan follows from the
    // action, which the intent's provenance holds whole. Workflow #406 T3 (plan Q19): nor does
    // the path drag, whose action holds every point it generated.
    if let actingcommand_device::SegmentedDragAction::PauseAndBrake(_)
    | actingcommand_device::SegmentedDragAction::PathDrag(_) = plan.action()
    {
        return Ok(None);
    }
    let events = plan
        .events()
        .iter()
        .map(|event| match event {
            SegmentedSwipeEvent::Down((x, y)) => InputExecutionPlanEvent::Down { x: *x, y: *y },
            SegmentedSwipeEvent::Move {
                point: (x, y),
                delay_before_ms,
            } => InputExecutionPlanEvent::Move {
                x: *x,
                y: *y,
                delay_before_ms: *delay_before_ms,
            },
            SegmentedSwipeEvent::Hold(duration_ms) => InputExecutionPlanEvent::Hold {
                duration_ms: *duration_ms,
            },
            SegmentedSwipeEvent::Up => InputExecutionPlanEvent::Up,
        })
        .collect();
    InputExecutionPlanRecord::new(events)
        .map(Some)
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::InputExecutionPlanInvalid,
                HostLocation::PrepareInputExecutionPlan,
                RuntimeErrorCode::RuntimeHalted,
            )
        })
}

fn execution_audit(provenance: ExecutionBackendProvenance, endpoint: &str) -> AuditInput {
    match provenance {
        ExecutionBackendProvenance::PhysicalDevice => audit_endpoint(endpoint),
        ExecutionBackendProvenance::FixtureSimulation => AuditInput::new(),
    }
}

/// Workflow #403: an action whose instance an unconfirmed failure fenced fails with the fence's
/// non-fatal failure, which a scheduled run also commits as its task failure.
fn fence_action_failure(failure: &mut ActionFailure, fence: RuntimeHostError) {
    failure.task_failure = Some(Box::new(TaskFailureEvidence {
        outcome: fence.outcome(),
        severe: false,
    }));
    failure.error = fence;
    failure.poison_runtime = false;
}
