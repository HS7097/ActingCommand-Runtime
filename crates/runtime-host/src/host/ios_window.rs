// SPDX-License-Identifier: AGPL-3.0-only

//! The window of an iPhone (since 0.12.205; `runtime-client` 55; `contracts/live-view.md`, "An
//! iPhone's window"): what the Runtime asks of the phone before the window opens and before each
//! action of whoever controls it. Everything else is a window's as of any device: the lease, the one
//! picture for one action, the records and the return.
//!
//! - **Is the phone there.** No watch follows an iPhone's connection, so each refresh and each
//!   gesture first looks whether it is plugged in (`acib devices`). The first look of a takeover
//!   keeps the number of that connection: a phone unplugged meanwhile, and one plugged in again, has
//!   lost this control, as an Android phone whose link went down has.
//! - **Is its screen free.** A gesture streams the phone's screen while it lasts, and its end stops
//!   every stream there is, somebody else's too. So a window opens, and a takeover begins, only on a
//!   phone seen to stream to nobody (`acib hid-probe --usb-only`). While work of the Runtime holds
//!   the phone its own gestures stream: the open asks nothing then, and the takeover, which waits
//!   for that work to end, asks. Nothing is written down of a stream that a Runtime killed in a
//!   gesture left on the phone: the next start finds it here, and refuses.
//!
//! Both looks only read. No lock is held across one.

use super::live_control::Control;
use super::*;
use crate::codes::{LiveViewCode, LiveViewPhoneState};
use actingcommand_contract::{DeviceSystem, IOS_WINDOW_OPEN_WAIT_MS};
use actingcommand_device::{
    ACIB_FRONT_WAIT_MS, DeviceError, DeviceResourceQuiescence, DeviceResult, IosCable,
    IosFrontUnknown, IosScreenStream,
};

// The client waits for the open as long as the contract says the look takes.
const _: () = assert!(ACIB_FRONT_WAIT_MS < IOS_WINDOW_OPEN_WAIT_MS);

/// What keeps a window from its phone, and why a look gave no answer.
type Unready = (LiveViewPhoneState, Option<IosFrontUnknown>);

/// `None` when the phone streams its screen to nobody.
const fn streamed(seen: IosScreenStream) -> Option<Unready> {
    Some(match seen {
        IosScreenStream::Idle => return None,
        IosScreenStream::Streamed => (LiveViewPhoneState::ScreenStreamed, None),
        IosScreenStream::Unknown => (LiveViewPhoneState::StreamUnknown, None),
        IosScreenStream::Unplugged => (LiveViewPhoneState::NotOnUsb, None),
        IosScreenStream::Unread(why) => (LiveViewPhoneState::Unread, Some(why)),
    })
}

/// `error`, of [`LiveViewCode::PhoneUnready`], with what it says of the phone of `alias`.
fn saying(error: RuntimeHostError, alias: &str, (state, why): Unready) -> RuntimeHostError {
    error.with_outcome_values(|outcome| {
        let outcome = outcome.alias(alias).live_view_phone_state(state);
        let Some(why) = why else {
            return outcome;
        };
        let outcome = outcome.ios_front_problem(why.problem);
        match why.acib_problem {
            Some(word) => outcome.acib_problem(word),
            None => outcome,
        }
    })
}

fn refused(at: ContractLocation, alias: &str, unready: Unready) -> RuntimeHostError {
    let error = RuntimeHostError::request(
        LiveViewCode::PhoneUnready,
        at,
        RuntimeErrorCode::InvalidRequest,
    );
    saying(error, alias, unready)
}

fn denied(error: RuntimeHostError) -> RequestFailure {
    RequestFailure::request(error, RuntimeReceiptState::Denied, None)
}

/// What the phone of `control`, plugged in as `cable` says, lacks; at the first look also whether
/// its screen is free, and then that connection is the control's.
fn window_phone_unready(
    kernel: &ExecutionKernel,
    control: &Control,
    cable: IosCable,
) -> DeviceResult<Option<Unready>> {
    let number = match cable {
        IosCable::Plugged(number) => number,
        IosCable::Unplugged => return Ok(Some((LiveViewPhoneState::NotOnUsb, None))),
        IosCable::Unread(why) => return Ok(Some((LiveViewPhoneState::Unread, Some(why)))),
    };
    if let Some(first) = control.cable() {
        return Ok((first != number).then_some((LiveViewPhoneState::PluggedAgain, None)));
    }
    let unready = streamed(kernel.observe_ios_screen_stream(control.alias())?);
    if unready.is_none() {
        control.pin_cable(number);
    }
    Ok(unready)
}

impl HostShared {
    /// Before the window of the iPhone `registered` opens: refused unless the phone is plugged in
    /// and streams its screen to nobody, or work of the Runtime holds it, whose gestures stream.
    pub(super) fn admit_ios_window(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        registered: &RegisteredInstance,
    ) -> Result<(), RequestFailure> {
        const AT: ContractLocation = ContractLocation::LiveViewOpen;
        let (instance, alias) = (registered.instance_id(), registered.instance_alias.as_str());
        if self.phone_at_work(instance)? {
            return Ok(());
        }
        let seen = match self.execution()?.observe_ios_screen_stream(alias) {
            Ok(seen) => seen,
            Err(error) => {
                let links = request.event_links(Some(instance), None, None);
                return Err(self.look_failed((instance, alias), AT, links, &error));
            }
        };
        match streamed(seen) {
            None => Ok(()),
            // Work that came during the look may be the one that streams.
            Some((LiveViewPhoneState::ScreenStreamed, _)) if self.phone_at_work(instance)? => {
                Ok(())
            }
            Some(unready) => Err(denied(refused(AT, alias, unready))),
        }
    }

    /// Before a refresh or a gesture of `control`, whose lease is `token`: an iPhone it controls is
    /// plugged in under the connection of its first look, at which its screen was free. Any other
    /// device is not asked. A phone that is not as it has to be takes the control back.
    pub(super) fn confirm_window_phone(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Control,
        token: &LeaseToken,
    ) -> Result<(), RequestFailure> {
        const AT: ContractLocation = ContractLocation::LiveViewControl;
        let instance = control.instance_id();
        let ios = lock(&self.registered_instances, AT)?
            .get(&instance)
            .and_then(RegisteredInstance::handset_system)
            == Some(DeviceSystem::Ios);
        if !ios {
            return Ok(());
        }
        let alias = control.alias();
        let kernel = self.execution()?;
        let looked = kernel
            .observe_ios_cable(alias)
            .and_then(|cable| window_phone_unready(kernel, control, cable));
        let failure = match looked {
            Ok(None) => return Ok(()),
            Ok(Some(unready)) => denied(refused(AT, alias, unready)),
            Err(error) => {
                let links = request.event_links(Some(instance), Some(token.lease_id()), None);
                self.look_failed((instance, alias), AT, links, &error)
            }
        };
        control.revoke();
        Err(failure)
    }

    /// Whether work holds the phone of `instance` now.
    fn phone_at_work(&self, instance: InstanceId) -> RuntimeHostResult<bool> {
        Ok(lock(&self.scheduler, ContractLocation::LiveViewOpen)?
            .active_lease(instance)
            .is_some())
    }

    /// A look that did not run: refused as one without an answer. One whose child may still run
    /// leaves the instance's resources unconfirmed: the instance is fenced, and the request fails
    /// with the fence.
    fn look_failed(
        &self,
        (instance, alias): (InstanceId, &str),
        at: ContractLocation,
        links: EventLinksDraft,
        error: &DeviceError,
    ) -> RequestFailure {
        let unread = (LiveViewPhoneState::Unread, None);
        let detail = format!("instance_alias={alias}; acib_look_failed={error}");
        if error.resource_quiescence() != Some(DeviceResourceQuiescence::Unconfirmed) {
            return denied(refused(at, alias, unread).with_native_detail(detail));
        }
        let fatal = RuntimeHostError::fatal(
            LiveViewCode::PhoneUnready,
            at,
            RuntimeErrorCode::RuntimeHalted,
        );
        let mut unconfirmed = saying(fatal, alias, unread).with_native_detail(detail);
        unconfirmed.lifecycle.instance_id = Some(instance);
        unconfirmed.lifecycle.resource_quiescence = Some(ResourceQuiescence::Unconfirmed);
        match self.settle_unconfirmed_adb(unconfirmed, instance, links) {
            Ok(fence) => RequestFailure::fence_without_terminal(fence),
            Err(poison) => RequestFailure::poison_without_terminal(poison),
        }
    }
}
