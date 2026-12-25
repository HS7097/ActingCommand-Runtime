// SPDX-License-Identifier: AGPL-3.0-only

//! The foreground application gate (Runtime slice #316-B3).
//!
//! Before any pointer input (tap, long tap, swipe, drag) or (Workflow #463 KB-1, 0.12.69) any key
//! reaches a physical instance, the host asks the ADB baseline which package Android reports in
//! the foreground and refuses the input unless it is the instance's assigned `application_id`
//! (text and the reset are not checked). The check sits in the single
//! input choke point (`HostShared::input`), after the frame resolution and before the input is
//! prepared, so one check covers the adb and the Nemu touch backends alike; the Runtime never
//! taps into another application.
//!
//! The observation is the instance program fact `application.foreground` (ledger first,
//! `record_runtime_fact`), written whenever the observed value changes. An ADB failure is the
//! loss of the ADB baseline: `device.connected` and `application.foreground` are invalidated
//! with `adb_unreachable` before the input is refused, even while a Nemu session still
//! delivers frames. Refusals are `command.rejected` (diagnostic `runtime.diagnostic`, effect
//! `not_performed`) plus the `runtime.failed` record, receipt state `denied`, host codes
//! `application_not_foreground` / `application_foreground_unknown` (`invalid_request`).
//! An ADB failure whose child or pipe cleanup is unconfirmed invalidates the same facts and
//! then fences the instance (Workflow #387 D1c-G, `settle_unconfirmed_adb`): the input is refused
//! as for any ADB failure and fails with `instance_resources_fenced`. Only where no fence may
//! take it (no registered owner, a ledger failure, a shutdown) does it poison the host
//! (`application_foreground_unknown`, `runtime_halted`, Workflow #191 E3).
//!
//! STORE-FG-2 (design `rd-1029/design-store-fg.md` §2; `contracts/application-lifecycle.md`,
//! "Store foreground allowance"): the gate compares the foreground with the application the
//! input expects (`store_tap`). That is the assigned application for every input but one: a
//! declared store step's plain `Tap` in a store update package's own run expects exactly the
//! store its package names, and only while `store_foreground.allowed_application_ids` lists it
//! (checked again here, `application_store_not_allowed`, before the foreground is read). A store
//! update package's own run checks the list before any capture or input too
//! (`HostShared::admit_store_foreground`).
//!
//! Workflow #515 NAMED-TAP (`contracts/application-lifecycle.md`, "The foreground gate"): a client
//! `Input`'s plain tap may name the package of the window it is for (`named_application_id`). In
//! order, each step stopping the tap when it does not pass, nothing sent: (a) the instance must be
//! an Android handset (`application_named_tap_not_android_handset`, at the input's admission, before
//! anything is read: `HostShared::refuse_named_tap_off_android_handset`); (b) the package must be in
//! `named_tap.allowed_application_ids` (`application_named_tap_not_allowed`, before the foreground
//! is read); (c) the resumed activity, read and recorded as for every input, must be the instance's
//! own application (its package and user) or the named package (its package alone); (d) the window
//! holding the focus of the handset's default display, read as `ForegroundView` reads it, must be an
//! application's window of the named package (its user is recorded, not compared). (c) and (d)
//! refuse with `application_not_foreground`, but for a focus read that fails, which (d) refuses
//! with `application_foreground_unknown` as the gate's own failed read; each detail names
//! `expected=` the named package.
//!
//! Workflow #515 FREE-TOUCH (`contracts/application-lifecycle.md`, "The foreground gate"): an
//! Android handset's touch no longer binds the window it presses on, so the gate reads it: on an
//! Android handset, whatever its touch, every other input the gate checks (a tap, a long tap, a
//! swipe, a drag, a key) has, once the resumed activity passed, the window that holds the focus of
//! the default display read as (d) reads it, and it must be an application's window of the
//! package the input expects (the store of a store step's tap, else the instance's application),
//! by its package alone; it refuses as (d) does. An emulator, an iOS handset and a fixture read no
//! focus.

use super::emulator_instance::DEVICE_CONNECTED_FACT_KEY;
use super::runtime_facts::TASK_PAGE_FACT_KEY;
use super::*;
use crate::codes::{
    HostCode, HostLocation, NamedTapCode, StoreForegroundCode, StoreForegroundLocation,
};
use actingcommand_contract::outcome::{Code, Location};
use actingcommand_contract::{
    APPLICATION_FOREGROUND_FACT_KEY, DisplayFocusView, FactValue, WindowFocusKind,
};
use actingcommand_device::DeviceResourceQuiescence;

const GATE_OPERATION: HostLocation = HostLocation::RequireForegroundApplication;

/// Workflow #515 NAMED-TAP: what the gate read of a named tap it let pass, for the tap's intent: the
/// package the tap named and the Android user of the window that held the focus of the handset's
/// default display (recorded, not compared).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NamedWindow {
    pub(super) application_id: String,
    pub(super) focus_user: Option<u32>,
}

impl HostShared {
    /// Refuses a pointer input or a key whose foreground package is not the application it
    /// expects (`store_tap`: the assigned application, or for a declared store step's tap the
    /// store, which must still be allowed). Workflow #463 KB-1 (the coordinator's ruling of 11-16):
    /// a key is an input and passes the gate a tap passes, a package's key and the Lab's `key`
    /// alike. Text, the reset and fixture instances pass untouched. Workflow #515 NAMED-TAP: a
    /// plain tap that names a package (`InputForeground::Named`) passes (b) to (d) of the module's
    /// description, and what the gate read of it is answered for its intent ([`NamedWindow`]);
    /// every other input answers `None`. Workflow #515 FREE-TOUCH: on an Android handset every
    /// other input it checks has the default display's window focus read too
    /// ([`Self::require_focused_window`]).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn require_foreground_application(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        resolved: &RegisteredInstance,
        action: &InputAction,
        run_links: Option<RuntimeRunLinks>,
        foreground_expected: &InputForeground,
        input_frame: Option<actingcommand_contract::InputFrameReference>,
    ) -> Result<Option<NamedWindow>, RequestFailure> {
        if resolved.provenance() != ExecutionBackendProvenance::PhysicalDevice
            || !(coordinate_input(action) || matches!(action, InputAction::Key { .. }))
        {
            return Ok(None);
        }
        // Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The foreground
        // gate"): an iOS handset reports no Android foreground; its gate asks `acib front` for the
        // frame the input was decided on (its key and text never reach here).
        if resolved.handset_system() == Some(actingcommand_contract::DeviceSystem::Ios) {
            return match input_frame {
                Some(frame) => self
                    .require_ios_front(request, token, resolved, action, run_links, frame)
                    .map(|()| None),
                // The input's admission refused a coordinate input without a frame before this.
                None => {
                    let mut refused = RuntimeHostError::request(
                        HostCode::InputIosFrameRequired,
                        GATE_OPERATION,
                        RuntimeErrorCode::InvalidRequest,
                    );
                    refused.lifecycle.instance_id = Some(resolved.instance_id());
                    Err(self.reject_input(request, token, action, run_links, refused)?)
                }
            };
        }
        let instance_id = resolved.instance_id();
        let alias = resolved.instance_alias.as_str();
        // STORE-FG-2 (review L5): a store tap meets the allowlist again here, before the
        // foreground is read, so a store the operator did not list is never tapped, even by a
        // runtime that skipped its run's admission.
        let store = store_tap(foreground_expected, action);
        if let Some(store) = store
            && !self
                .store_foreground_allowed(store)
                .map_err(RequestFailure::poison_without_terminal)?
        {
            let error = store_not_allowed(GATE_OPERATION, instance_id, alias, store);
            return Err(self.reject_input(request, token, action, run_links, error)?);
        }
        // Workflow #515 NAMED-TAP (b): the named package meets its list before the foreground is
        // read, so a package the operator did not list is never tapped.
        let named = named_tap(foreground_expected, action);
        if let Some(named) = named
            && !self
                .named_tap_allowed(named)
                .map_err(RequestFailure::poison_without_terminal)?
        {
            let error = named_tap_refusal(NamedTapCode::NotAllowed, instance_id, alias, named);
            return Err(self.reject_input(request, token, action, run_links, error)?);
        }
        let observation = match self
            .execution()?
            .observe_foreground_application(&resolved.instance_alias)
        {
            Ok(observation) => observation,
            Err(error) => {
                // The ADB baseline is gone; nothing device-bound is trusted from here on.
                self.invalidate_adb_baseline(instance_id)
                    .map_err(RequestFailure::poison_without_terminal)?;
                // Workflow #191 E3, #387 D1c-G: an adb child or pipe reader left unconfirmed
                // belongs to this instance: the ADB facts are dropped as for any ADB failure,
                // then the instance is fenced and the input, refused as for any ADB failure,
                // fails with the fence. Only where no fence may take it is the host poisoned.
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
                    let mut unconfirmed = RuntimeHostError::fatal(
                        HostCode::ApplicationForegroundUnknown,
                        GATE_OPERATION,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                    .with_native_detail(format!("instance_alias={alias}; adb_failed={error}"));
                    unconfirmed.lifecycle.instance_id = Some(instance_id);
                    unconfirmed.lifecycle.resource_quiescence =
                        Some(ResourceQuiescence::Unconfirmed);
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
                    let refusal = gate_error(
                        HostCode::ApplicationForegroundUnknown,
                        instance_id,
                        format!("instance_alias={alias}; adb_failed={error}"),
                    );
                    return Err(self
                        .reject_input(request, token, action, run_links, refusal)?
                        .fenced(fence));
                }
                let error = gate_error(
                    HostCode::ApplicationForegroundUnknown,
                    instance_id,
                    format!("instance_alias={alias}; adb_failed={error}"),
                );
                return Err(self.reject_input(request, token, action, run_links, error)?);
            }
        };
        let Some(foreground) = observation.foreground.clone() else {
            let error = gate_error(
                HostCode::ApplicationForegroundUnknown,
                instance_id,
                format!(
                    "instance_alias={alias}; foreground=absent; assigned={}",
                    observation.assigned
                ),
            );
            return Err(self.reject_input(request, token, action, run_links, error)?);
        };
        self.record_foreground_application(instance_id, &foreground)
            .map_err(RequestFailure::poison_without_terminal)?;
        // Workflow #515 T3: on an Android handset the expected application is its package under
        // the instance's Android user, a store's too; the same package under another user is not
        // in front. Workflow #515 NAMED-TAP (c): a named tap passes on that too, or on the named
        // package itself resumed (an activity's dialog), compared by its package alone.
        let expected = store.unwrap_or(observation.assigned.as_str());
        if !(observation.shows(expected, observation.assigned_user)
            || named.is_some_and(|named| foreground == named))
        {
            let detail = match (store, named) {
                (Some(store), _) => format!(
                    "instance_alias={alias}; foreground={foreground}; expected={store}; assigned={}{}",
                    observation.assigned,
                    users_detail(&observation)
                ),
                (None, Some(named)) => format!(
                    "instance_alias={alias}; foreground={foreground}; expected={named}; assigned={}{}",
                    observation.assigned,
                    users_detail(&observation)
                ),
                (None, None) => format!(
                    "instance_alias={alias}; foreground={foreground}; assigned={}{}",
                    observation.assigned,
                    users_detail(&observation)
                ),
            };
            let error = gate_error(HostCode::ApplicationNotForeground, instance_id, detail);
            return Err(self.reject_input(request, token, action, run_links, error)?);
        }
        match named {
            Some(named) => self
                .require_named_window(request, token, resolved, action, run_links, named)
                .map(Some),
            // Workflow #515 FREE-TOUCH: on an Android handset the window that holds the focus of
            // its default display must be the expected application's too, whatever its touch.
            None if resolved.handset_system()
                == Some(actingcommand_contract::DeviceSystem::Android) =>
            {
                self.require_focused_window(request, token, resolved, action, run_links, expected)
                    .map(|_| None)
            }
            None => Ok(None),
        }
    }

    /// Workflow #515 NAMED-TAP (a) (`contracts/application-lifecycle.md`, "The foreground gate"): a
    /// plain tap that names a package on an instance that is no Android handset (an emulator, an
    /// iOS handset, a fixture) is refused `application_named_tap_not_android_handset` at the input's
    /// admission, before anything of the device is read or looked at (the same `command.rejected`
    /// and `runtime.failed` as every refusal of the gate); every other input passes untouched.
    pub(super) fn refuse_named_tap_off_android_handset(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        resolved: &RegisteredInstance,
        action: &InputAction,
        run_links: Option<RuntimeRunLinks>,
        foreground_expected: &InputForeground,
    ) -> Result<(), RequestFailure> {
        let Some(named) = named_tap(foreground_expected, action) else {
            return Ok(());
        };
        if resolved.provenance() == ExecutionBackendProvenance::PhysicalDevice
            && resolved.handset_system() == Some(actingcommand_contract::DeviceSystem::Android)
        {
            return Ok(());
        }
        let error = named_tap_refusal(
            NamedTapCode::NotAndroidHandset,
            resolved.instance_id(),
            resolved.instance_alias.as_str(),
            named,
        );
        Err(self.reject_input(request, token, action, run_links, error)?)
    }

    /// Workflow #515 NAMED-TAP (d): the window focus of the handset's default display
    /// ([`actingcommand_device::adb::ANDROID_DEFAULT_DISPLAY`]), read as `ForegroundView` reads it
    /// (`observe_window_focus`), must be an application's window of the package `named`; its user
    /// is answered for the intent, not compared ([`Self::require_focused_window`]).
    fn require_named_window(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        resolved: &RegisteredInstance,
        action: &InputAction,
        run_links: Option<RuntimeRunLinks>,
        named: &str,
    ) -> Result<NamedWindow, RequestFailure> {
        self.require_focused_window(request, token, resolved, action, run_links, named)
            .map(|focus_user| NamedWindow {
                application_id: named.to_owned(),
                focus_user,
            })
    }

    /// Workflow #515 NAMED-TAP (d), and Workflow #515 FREE-TOUCH for every other input of an
    /// Android handset the gate checks (`contracts/application-lifecycle.md`, "The foreground
    /// gate"): the window focus of the handset's default display
    /// ([`actingcommand_device::adb::ANDROID_DEFAULT_DISPLAY`]), read as `ForegroundView` reads it
    /// (`observe_window_focus`), must be an application's window of the package `expected` (the
    /// named package, the store of a store step's tap, else the instance's application), compared
    /// by its package alone; the window's user is answered, not compared. Another package's
    /// window, a system window, no focus (read once: the gate reads nothing again) and no block of
    /// that display each refuse the input `application_not_foreground`; a read that fails refuses
    /// it `application_foreground_unknown`, as the gate's own query and `ForegroundView` answer a
    /// failed read. Each detail names the display, the focus read and `expected=` the package;
    /// nothing is recorded or invalidated, and the lease stays. A read whose adb child or pipe is
    /// left unconfirmed fences the instance first, as the gate's own query does, and the input
    /// fails with the fence.
    fn require_focused_window(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        resolved: &RegisteredInstance,
        action: &InputAction,
        run_links: Option<RuntimeRunLinks>,
        expected: &str,
    ) -> Result<Option<u32>, RequestFailure> {
        let instance_id = resolved.instance_id();
        let alias = resolved.instance_alias.as_str();
        let display = actingcommand_device::adb::ANDROID_DEFAULT_DISPLAY;
        let refused = |code: HostCode, focus: String| {
            gate_error(
                code,
                instance_id,
                format!("instance_alias={alias}; display={display}; {focus}; expected={expected}"),
            )
        };
        let displays = match self.execution()?.observe_window_focus(alias) {
            Ok(displays) => displays,
            Err(error) => {
                let refusal = refused(
                    HostCode::ApplicationForegroundUnknown,
                    format!("focus_failed={error}"),
                );
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
                    let mut unconfirmed = RuntimeHostError::fatal(
                        HostCode::ApplicationForegroundUnknown,
                        GATE_OPERATION,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                    .with_native_detail(format!("instance_alias={alias}; focus_failed={error}"));
                    unconfirmed.lifecycle.instance_id = Some(instance_id);
                    unconfirmed.lifecycle.resource_quiescence =
                        Some(ResourceQuiescence::Unconfirmed);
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
                    return Err(self
                        .reject_input(request, token, action, run_links, refusal)?
                        .fenced(fence));
                }
                return Err(self.reject_input(request, token, action, run_links, refusal)?);
            }
        };
        let focus = displays.iter().find(|view| view.display_id == display);
        if let Some(DisplayFocusView {
            focus: WindowFocusKind::Application,
            package: Some(package),
            user,
            ..
        }) = focus
            && package == expected
        {
            return Ok(*user);
        }
        let error = refused(HostCode::ApplicationNotForeground, focus_detail(focus));
        Err(self.reject_input(request, token, action, run_links, error)?)
    }

    /// Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The foreground
    /// gate"): before a coordinate input of an iOS handset, one read-only `acib front` for the
    /// frame `frame` the input was decided on, its words answered as they are: `in_front` passes
    /// (its reading of the interface's orientation is the input's); `not_in_front` is
    /// `application_not_foreground` with what disagreed (`ios_front_mismatch`); a read that could
    /// not tell is `application_foreground_unknown` with why (`ios_front_problem`, and `acib`'s
    /// own word beside it); a handset whose earlier gesture's press is not known to have ended is
    /// `input_ios_press_unsettled`, nothing asked. Each refusal is the gate's (`command.rejected`,
    /// denied, nothing recorded as an intent and nothing sent). A child whose end cannot be
    /// confirmed fences the instance, and the input fails with the fence.
    fn require_ios_front(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        resolved: &RegisteredInstance,
        action: &InputAction,
        run_links: Option<RuntimeRunLinks>,
        frame: actingcommand_contract::InputFrameReference,
    ) -> Result<(), RequestFailure> {
        use actingcommand_device::IosFront;
        let instance_id = resolved.instance_id();
        let alias = resolved.instance_alias.as_str();
        let detail = format!(
            "instance_alias={alias}; frame_width={}; frame_height={}",
            frame.width, frame.height
        );
        let observed = self.execution()?.observe_ios_front(
            &resolved.instance_alias,
            frame.width,
            frame.height,
        );
        let refusal = match observed {
            Ok(IosFront::InFront(_)) => return Ok(()),
            Ok(IosFront::NotInFront(mismatch)) => {
                gate_error(HostCode::ApplicationNotForeground, instance_id, detail)
                    .with_outcome_values(|outcome| outcome.ios_front_mismatch(mismatch))
            }
            Ok(IosFront::Unknown(unknown)) => {
                gate_error(HostCode::ApplicationForegroundUnknown, instance_id, detail)
                    .with_outcome_values(|outcome| {
                        let outcome = outcome.ios_front_problem(unknown.problem);
                        match unknown.acib_problem {
                            Some(word) => outcome.acib_problem(word),
                            None => outcome,
                        }
                    })
            }
            Ok(IosFront::PressUnsettled) => {
                gate_error(HostCode::InputIosPressUnsettled, instance_id, detail)
            }
            Err(error)
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) =>
            {
                // The `acib front` child (or a stream of it) may still run: the instance is
                // fenced, and the input, refused as an unknown foreground, fails with the fence.
                let mut unconfirmed = RuntimeHostError::fatal(
                    HostCode::ApplicationForegroundUnknown,
                    GATE_OPERATION,
                    RuntimeErrorCode::RuntimeHalted,
                )
                .with_native_detail(format!("{detail}; acib_front_failed={error}"));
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
                    gate_error(HostCode::ApplicationForegroundUnknown, instance_id, detail);
                return Err(self
                    .reject_input(request, token, action, run_links, refusal)?
                    .fenced(fence));
            }
            Err(error) => gate_error(
                HostCode::ApplicationForegroundUnknown,
                instance_id,
                format!("{detail}; acib_front_failed={error}"),
            ),
        };
        Err(self.reject_input(request, token, action, run_links, refusal)?)
    }

    /// STORE-FG-2 (design-store-fg §2.2, §3; Alice's question 95, option A): the start of a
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
            store_not_allowed(
                StoreForegroundLocation::Admit,
                instance_id,
                instance_alias,
                store_application_id,
            ),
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
    /// external step before its program starts, the gate a tap passes with no input behind it.
    /// The instance's foreground, read as the gate reads it (its ADB baseline, or an iOS handset's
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
    /// the first (`runtime_fact_stale` is not a gate failure). SWITCH-LONE fix round 1 (the
    /// review's S2): the switch before a run records the package it read so too, before its
    /// startup run (`HostShared::switch_application`).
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

/// Workflow #479 IOS-RUN: whether `action` is a coordinate input, one the gate checks and an iOS
/// handset's touch presses on its frame: a tap, a long tap, a swipe or a drag.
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

/// Since 0.12.185 (the coordinator's rulings of 12-26 on the review of the unknown screen's loop,
/// item 2 of those that do not block): whether `failure` is the gate's refusal of an input for the
/// application the instance expects, by its read of what is in front: nothing was sent and nothing
/// of the instance is left unconfirmed (a refusal whose read left a child unconfirmed fails with
/// the instance's fence, another code).
pub(super) fn refused_by_gate(failure: &RequestFailure) -> bool {
    matches!(failure.state, RuntimeReceiptState::Denied)
        && !failure.poison_runtime
        && !failure.error.is_fatal()
        && crate::error::spelled(
            failure.error.code(),
            &[
                HostCode::ApplicationNotForeground.code(),
                HostCode::ApplicationForegroundUnknown.code(),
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

/// STORE-FG-2 (design-store-fg §2.3, §2.7): the store an input expects in front, when it is a
/// declared store step's plain `Tap`; `None` for every other input, which expects the assigned
/// application (a store step's other actions included: only taps go to a store).
fn store_tap<'a>(foreground: &'a InputForeground, action: &InputAction) -> Option<&'a str> {
    match foreground {
        InputForeground::Store(store) if matches!(action, InputAction::Tap { .. }) => {
            Some(store.as_str())
        }
        InputForeground::Store(_) | InputForeground::Named(_) | InputForeground::Assigned => None,
    }
}

/// Workflow #515 NAMED-TAP: the package a client `Input`'s plain `Tap` names as the one whose
/// window it is for; `None` for every other input (the request's validation refuses a named package
/// on any other action before this).
fn named_tap<'a>(foreground: &'a InputForeground, action: &InputAction) -> Option<&'a str> {
    match foreground {
        InputForeground::Named(named) if matches!(action, InputAction::Tap { .. }) => {
            Some(named.as_str())
        }
        InputForeground::Named(_) | InputForeground::Store(_) | InputForeground::Assigned => None,
    }
}

/// Workflow #515 NAMED-TAP: the gate's refusal `code` of the plain tap on the instance
/// `instance_alias` that names `application_id` (values `alias`, `application_id`).
fn named_tap_refusal(
    code: NamedTapCode,
    instance_id: InstanceId,
    instance_alias: &str,
    application_id: &str,
) -> RuntimeHostError {
    let mut error =
        RuntimeHostError::request(code, GATE_OPERATION, RuntimeErrorCode::InvalidRequest)
            .with_native_detail(format!(
                "instance_alias={instance_alias}; named={application_id}"
            ))
            .with_outcome_values(|outcome| {
                outcome.alias(instance_alias).application_id(application_id)
            });
    error.lifecycle.instance_id = Some(instance_id);
    error
}

/// Workflow #515 NAMED-TAP (d): what a refusal's native detail says of the default display's focus
/// `focus`: an application's package with its user, a system window's word with its user, `null`,
/// or `absent` when the device named no focus of that display.
fn focus_detail(focus: Option<&DisplayFocusView>) -> String {
    let Some(view) = focus else {
        return "focus=absent".to_owned();
    };
    match view.focus {
        WindowFocusKind::Application => format!(
            "focus={}; focus_user={:?}",
            view.package.as_deref().unwrap_or_default(),
            view.user
        ),
        WindowFocusKind::SystemWindow => format!(
            "focus=system_window:{}; focus_user={:?}",
            view.window.as_deref().unwrap_or_default(),
            view.user
        ),
        WindowFocusKind::NoFocus => "focus=null".to_owned(),
    }
}

/// STORE-FG-2: `application_store_not_allowed` at `operation` for the instance's declared store.
fn store_not_allowed(
    operation: impl Into<Location>,
    instance_id: InstanceId,
    instance_alias: &str,
    store_application_id: &str,
) -> RuntimeHostError {
    let mut error = RuntimeHostError::request(
        StoreForegroundCode::NotAllowed,
        operation,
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

// STORE-FG-2 (design-store-fg §5 row T8, second half): a store step whose action is not a plain
// `Tap` expects the assigned application, as every other input does.
#[cfg(test)]
mod store_fg2_tests {
    use super::*;

    #[test]
    fn store_fg2_t8_only_a_store_steps_plain_tap_expects_the_store() {
        let store = InputForeground::Store("test.store.alpha".to_owned());
        assert_eq!(
            store_tap(&store, &InputAction::Tap { x: 1, y: 2 }),
            Some("test.store.alpha")
        );
        for action in [
            InputAction::LongTap {
                x: 1,
                y: 2,
                duration_ms: 500,
            },
            InputAction::Swipe {
                x1: 1,
                y1: 2,
                x2: 3,
                y2: 4,
                duration_ms: 100,
            },
            InputAction::Key {
                key: "BACK".to_owned(),
            },
        ] {
            assert_eq!(store_tap(&store, &action), None, "{action:?}");
        }
        assert_eq!(
            store_tap(&InputForeground::Assigned, &InputAction::Tap { x: 1, y: 2 }),
            None
        );
        assert_eq!(InputForeground::default(), InputForeground::Assigned);
    }
}
