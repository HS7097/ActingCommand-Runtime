// SPDX-License-Identifier: AGPL-3.0-only

//! What the host does with the application in front of an instance's device, beside the reads of
//! the switch before a run (`switch.rs`), the idle check (`idle.rs`) and `ForegroundView`
//! (`foreground_view.rs`).
//!
//! Since 0.12.185 (the owner's decision of 12-24; the coordinator's rulings of 12-25 on the
//! foreground gate; `contracts/application-lifecycle.md`, "The foreground gate") no input of an
//! emulator or an Android handset is refused by the application in front or by the window that
//! holds the focus, and none reads either: the ledger records every input. Since 0.12.196 (ruling 2
//! there) neither is an iOS handset's. What stays here:
//!
//! - an iOS handset's coordinate input reads the interface's orientation before it is sent (`acib
//!   orientation`), which its touch is sent in (`HostShared::require_ios_orientation`); one the
//!   frame does not fit, or that cannot be read, is refused as an input is
//!   (`HostShared::reject_input`: `command.rejected`, diagnostic `runtime.diagnostic`, effect
//!   `not_performed`, plus the `runtime.failed` record, receipt state `denied`);
//! - STORE-FG-2 (design `rd-1029/design-store-fg.md` §2; `contracts/application-lifecycle.md`,
//!   "Store foreground allowance"): a store update package's own run starts only while
//!   `store_foreground.allowed_application_ids` lists its store (`HostShared::admit_store_foreground`);
//!   nothing in front is read;
//! - an external step's program starts only with the instance's application in front
//!   (`HostShared::require_external_step_foreground`), since it hands the device to a program;
//! - the instance program fact `application.foreground` (ledger first, `record_runtime_fact`),
//!   written whenever the observed value changes (`HostShared::record_foreground_application`): by
//!   the switch before a run and by an external step's check;
//! - the loss of the ADB baseline (`HostShared::invalidate_adb_baseline`): a failed read of what is
//!   in front drops `device.connected`, `application.foreground` and `task.page` with
//!   `adb_unreachable`, even while a Nemu session still delivers frames. A read whose child or pipe
//!   cleanup is unconfirmed fences the instance after it (Workflow #387 D1c-G,
//!   `settle_unconfirmed_adb`); only where no fence may take it (no registered owner, a ledger
//!   failure, a shutdown) does it poison the host (`application_foreground_unknown`,
//!   `runtime_halted`, Workflow #191 E3).

use super::emulator_instance::DEVICE_CONNECTED_FACT_KEY;
use super::runtime_facts::TASK_PAGE_FACT_KEY;
use super::*;
use crate::codes::{HostCode, HostLocation, StoreForegroundCode, StoreForegroundLocation};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{APPLICATION_FOREGROUND_FACT_KEY, FactValue};
use actingcommand_device::DeviceResourceQuiescence;

const GATE_OPERATION: HostLocation = HostLocation::RequireForegroundApplication;

impl HostShared {
    /// Since 0.12.196 (`contracts/device-binding.md`, "An iOS handset", "The orientation before an
    /// input"; until then Workflow #479 IOS-RUN's foreground gate asked `acib front` here): before a
    /// coordinate input of an iOS handset, one read-only `acib orientation` for the frame `frame`
    /// the input was decided on; what is in front is not asked. An orientation of the frame's shape
    /// passes and is the input's; one of the other shape is `capture_frame_stale`
    /// (`ios_front_mismatch` `ios_orientation_differs`): the frame is no longer the phone's screen;
    /// one not read, or that `acib`'s touch does not take, is `input_ios_failed` with
    /// `ios_input_problem` `ios_front_unread` and why (`ios_front_problem`, and `acib`'s own word
    /// beside it); a handset whose earlier gesture's press is not known to have ended is
    /// `input_ios_press_unsettled`, nothing asked. Each refusal comes before the input's intent
    /// (`command.rejected`, denied, nothing sent). A child whose end cannot be confirmed fences the
    /// instance, and the input fails with the fence. An input of a person's window (`window`, since
    /// 0.12.205) asks only a phone listed over USB.
    pub(super) fn require_ios_orientation(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        resolved: &RegisteredInstance,
        action: &InputAction,
        run_links: Option<RuntimeRunLinks>,
        (frame, window): (actingcommand_contract::InputFrameReference, bool),
    ) -> Result<(), RequestFailure> {
        use actingcommand_device::{IosFrameOrientation, IosFrontMismatch, StreamCaptureCode};
        let instance_id = resolved.instance_id();
        let alias = resolved.instance_alias.as_str();
        let detail = format!(
            "instance_alias={alias}; frame_width={}; frame_height={}",
            frame.width, frame.height
        );
        let observed = self.execution()?.observe_ios_orientation(
            &resolved.instance_alias,
            frame.width,
            frame.height,
            window,
        );
        let refusal = match observed {
            Ok(IosFrameOrientation::Fits(_)) => return Ok(()),
            Ok(IosFrameOrientation::Differs) => {
                gate_error(StreamCaptureCode::CaptureFrameStale, instance_id, detail)
                    .with_outcome_values(|outcome| {
                        outcome.ios_front_mismatch(IosFrontMismatch::IosOrientationDiffers)
                    })
            }
            Ok(IosFrameOrientation::Unread(unread)) => {
                orientation_unread(gate_error(HostCode::InputIosFailed, instance_id, detail))
                    .with_more_outcome_values(|outcome| {
                        let outcome = outcome.ios_front_problem(unread.problem);
                        match unread.acib_problem {
                            Some(word) => outcome.acib_problem(word),
                            None => outcome,
                        }
                    })
            }
            Ok(IosFrameOrientation::PressUnsettled) => {
                gate_error(HostCode::InputIosPressUnsettled, instance_id, detail)
            }
            Err(error)
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) =>
            {
                // The `acib orientation` child (or a stream of it) may still run: the instance is
                // fenced, and the input, refused as one whose orientation was not read, fails with
                // the fence.
                let mut unconfirmed = orientation_unread(RuntimeHostError::fatal(
                    HostCode::InputIosFailed,
                    GATE_OPERATION,
                    RuntimeErrorCode::RuntimeHalted,
                ))
                .with_native_detail(format!("{detail}; acib_orientation_failed={error}"));
                unconfirmed.lifecycle.instance_id = Some(instance_id);
                unconfirmed.lifecycle.resource_quiescence = Some(ResourceQuiescence::Unconfirmed);
                let mut links = self.events.request_links(
                    request,
                    Some(token.instance_id()),
                    Some(token.lease_id()),
                    None,
                );
                if let Some(run_links) = run_links {
                    links = run_links.apply(links);
                }
                let fence = self
                    .settle_unconfirmed_adb(unconfirmed, instance_id, links)
                    .map_err(RequestFailure::poison_without_terminal)?;
                let refusal =
                    orientation_unread(gate_error(HostCode::InputIosFailed, instance_id, detail));
                return Err(self
                    .reject_input(request, token, action, run_links, refusal)?
                    .fenced(fence));
            }
            Err(error) => orientation_unread(gate_error(
                HostCode::InputIosFailed,
                instance_id,
                format!("{detail}; acib_orientation_failed={error}"),
            )),
        };
        Err(self.reject_input(request, token, action, run_links, refusal)?)
    }

    /// STORE-FG-2 (design-store-fg §2.2, §3; the owner's question 95, option A): the start of a
    /// store update package's own run, before any capture or input: the store its `store_update`
    /// names must be in `store_foreground.allowed_application_ids`, else the run is refused
    /// `application_store_not_allowed` (`declaration_error`; values `alias`, `application_id`).
    pub(super) fn admit_store_foreground(
        &self,
        instance_id: InstanceId,
        instance_alias: &str,
        store_application_id: &str,
    ) -> Result<(), RequestFailure> {
        if self
            .store_foreground_allowed(store_application_id)
            .map_err(RequestFailure::poison_without_terminal)?
        {
            return Ok(());
        }
        Err(RequestFailure::request(
            store_not_allowed(instance_id, instance_alias, store_application_id),
            RuntimeReceiptState::Denied,
            None,
        ))
    }

    /// `command.rejected` for the input's own action plus the `runtime.failed` record; the
    /// rejected event is the receipt terminal.
    fn reject_input(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        action: &InputAction,
        run_links: Option<RuntimeRunLinks>,
        error: RuntimeHostError,
    ) -> Result<RequestFailure, RequestFailure> {
        let mut links = self.events.request_links(
            request,
            Some(token.instance_id()),
            Some(token.lease_id()),
            None,
        );
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
        }
        let rejected = self.append_event(
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            CommandPayloadDraft::rejected(
                action.event_action(),
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            ),
        )?;
        self.record_required_failure(&error, &rejected, links)
            .map_err(RequestFailure::poison_without_terminal)?;
        Ok(RequestFailure::request(
            error,
            RuntimeReceiptState::Denied,
            Some(terminal(&rejected)),
        ))
    }

    /// Workflow #501 S4 (`contracts/linear-steps.md`, "External steps"; E5): the gate of an
    /// external step before its program starts, which hands the device to that program: it is no
    /// input's check, and stays since 0.12.185 (the coordinator's rulings of 12-25 on the
    /// foreground gate). The instance's foreground, one read (its ADB baseline, or an iOS handset's
    /// `acib front`), must be its assigned application; else the run ends with
    /// `application_not_foreground` or `application_foreground_unknown`, nothing started or lent.
    /// A read that fails drops the ADB facts and, its child unconfirmed, fences the instance, the
    /// run failing with the fence (Workflow #387 D1c-G). The read is the Runtime's own adb command,
    /// made before the program starts and outside its job, so an adb server it starts is never
    /// the program's (the coordinator's ruling, item 3 of what S3 left to S4).
    pub(super) fn require_external_step_foreground(
        &self,
        instance_alias: &str,
        instance_id: InstanceId,
        links: EventLinksDraft,
    ) -> Result<(), RequestFailure> {
        let refused = |code: HostCode, detail: String| {
            super::external_step::run_failure(gate_error(code, instance_id, detail))
        };
        let observation = match self
            .execution()?
            .observe_foreground_application(instance_alias)
        {
            Ok(observation) => observation,
            Err(error) => {
                self.invalidate_adb_baseline(instance_id)
                    .map_err(RequestFailure::poison_without_terminal)?;
                let detail = format!("instance_alias={instance_alias}; adb_failed={error}");
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
                    let mut unconfirmed = RuntimeHostError::fatal(
                        HostCode::ApplicationForegroundUnknown,
                        GATE_OPERATION,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                    .with_native_detail(detail);
                    unconfirmed.lifecycle.instance_id = Some(instance_id);
                    unconfirmed.lifecycle.resource_quiescence =
                        Some(ResourceQuiescence::Unconfirmed);
                    let fence = self
                        .settle_unconfirmed_adb(unconfirmed, instance_id, links)
                        .map_err(RequestFailure::poison_without_terminal)?;
                    return Err(RequestFailure::fence_without_terminal(fence));
                }
                return Err(refused(HostCode::ApplicationForegroundUnknown, detail));
            }
        };
        let Some(foreground) = observation.foreground.clone() else {
            return Err(refused(
                HostCode::ApplicationForegroundUnknown,
                format!(
                    "instance_alias={instance_alias}; foreground=absent; assigned={}",
                    observation.assigned
                ),
            ));
        };
        self.record_foreground_application(instance_id, &foreground)
            .map_err(RequestFailure::poison_without_terminal)?;
        // Workflow #515 T3: the package and, on an Android handset, its Android user.
        if !observation.assigned_in_front() {
            return Err(refused(
                HostCode::ApplicationNotForeground,
                format!(
                    "instance_alias={instance_alias}; foreground={foreground}; assigned={}{}",
                    observation.assigned,
                    users_detail(&observation)
                ),
            ));
        }
        Ok(())
    }

    /// Records `application.foreground` when the observed package differs from the stored
    /// one; an unchanged value appends nothing. Two observations inside one millisecond keep
    /// the first (`runtime_fact_stale` fails nothing). Written by the switch before a run
    /// (`HostShared::switch_application`: the package it read, and the instance's own once its
    /// startup run succeeded; never an iOS handset's) and by an external step's check.
    pub(super) fn record_foreground_application(
        &self,
        instance_id: InstanceId,
        foreground: &str,
    ) -> RuntimeHostResult<()> {
        let scope = RuntimeFactScope::Instance { instance_id };
        let value = FactValue::String(foreground.to_owned());
        let unchanged = lock(&self.runtime_facts, HostLocation::ReadApplicationForeground)?
            .get(&scope, APPLICATION_FOREGROUND_FACT_KEY)
            .is_some_and(|record| record.value == value);
        if unchanged {
            return Ok(());
        }
        let observed_at_unix_ms = self.clock.sample()?.unix_ms;
        match self.record_runtime_fact(RuntimeFactRecord {
            scope,
            key: APPLICATION_FOREGROUND_FACT_KEY.to_owned(),
            value,
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        }) {
            Ok(_) => Ok(()),
            Err(error) if error.code() == HostCode::RuntimeFactStale.as_str() => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Drops `device.connected`, `application.foreground` and `task.page` with
    /// `adb_unreachable`; an absent key is not an error.
    pub(super) fn invalidate_adb_baseline(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        let scope = RuntimeFactScope::Instance { instance_id };
        for key in [
            DEVICE_CONNECTED_FACT_KEY,
            APPLICATION_FOREGROUND_FACT_KEY,
            TASK_PAGE_FACT_KEY,
        ] {
            match self.invalidate_runtime_fact(
                &scope,
                key,
                RuntimeFactInvalidationReason::AdbUnreachable,
            ) {
                Ok(_) => {}
                Err(error) if error.code() == HostCode::RuntimeFactMissing.as_str() => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// Workflow #479 IOS-RUN: whether `action` is a coordinate input, one an iOS handset's touch
/// presses on its frame: a tap, a long tap, a swipe or a drag.
pub(super) const fn coordinate_input(action: &InputAction) -> bool {
    matches!(
        action,
        InputAction::Tap { .. }
            | InputAction::LongTap { .. }
            | InputAction::Swipe { .. }
            | InputAction::SingleTouchDragWithVerticalBrakeV1 { .. }
            | InputAction::SingleTouchDragWithPauseAndBrakeV1 { .. }
            | InputAction::SingleTouchPathDragV1 { .. }
    )
}

/// Workflow #515 T3: the Android users of a refusal's native detail, when the observation carries
/// them (an Android handset's); empty otherwise, so every other refusal's detail is as before.
fn users_detail(observation: &crate::ForegroundApplicationObservation) -> String {
    match (observation.foreground_user, observation.assigned_user) {
        (None, None) => String::new(),
        (foreground, assigned) => {
            format!("; foreground_user={foreground:?}; assigned_user={assigned:?}")
        }
    }
}

/// `error`, an `input_ios_failed` of an input whose orientation was not read (`ios_front_unread`).
fn orientation_unread(error: RuntimeHostError) -> RuntimeHostError {
    error.with_outcome_values(|outcome| {
        outcome.ios_input_problem(actingcommand_device::IosInputProblem::IosFrontUnread)
    })
}

/// Since 0.12.186 (the coordinator's rulings of 12-26 on the review of the unknown screen's loop,
/// item 2 of those that do not block): whether `failure` is the refusal of an iOS handset's
/// coordinate input before its intent (`HostShared::require_ios_orientation`, the only check that
/// refuses an input so): since 0.12.196 the interface is of the other shape than the frame, its
/// orientation could not be read, or an earlier press is not known to have ended. Nothing was sent
/// and nothing of the instance is left unconfirmed (a refusal whose read left a child unconfirmed
/// fails with the instance's fence, another code). The same codes of an input that failed after its
/// intent, a touch backend's own, are no refusal: that input failed and was not denied. A Lab
/// operation tells an input that never reached its device by it too (`lab_operation.rs`).
pub(super) fn refused_by_gate(failure: &RequestFailure) -> bool {
    matches!(failure.state, RuntimeReceiptState::Denied)
        && !failure.poison_runtime
        && !failure.error.is_fatal()
        && crate::error::spelled(
            failure.error.code(),
            &[
                actingcommand_device::StreamCaptureCode::CaptureFrameStale.code(),
                HostCode::InputIosFailed.code(),
                HostCode::InputIosPressUnsettled.code(),
            ],
        )
}

fn gate_error(code: impl Into<Code>, instance_id: InstanceId, detail: String) -> RuntimeHostError {
    let mut error =
        RuntimeHostError::request(code, GATE_OPERATION, RuntimeErrorCode::InvalidRequest)
            .with_native_detail(detail);
    error.lifecycle.instance_id = Some(instance_id);
    error
}

/// STORE-FG-2: `application_store_not_allowed` for the instance's declared store.
fn store_not_allowed(
    instance_id: InstanceId,
    instance_alias: &str,
    store_application_id: &str,
) -> RuntimeHostError {
    let mut error = RuntimeHostError::request(
        StoreForegroundCode::NotAllowed,
        StoreForegroundLocation::Admit,
        RuntimeErrorCode::InvalidRequest,
    )
    .with_native_detail(format!(
        "instance_alias={instance_alias}; store={store_application_id}"
    ))
    .with_outcome_values(|outcome| {
        outcome
            .alias(instance_alias)
            .application_id(store_application_id)
    });
    error.lifecycle.instance_id = Some(instance_id);
    error
}
