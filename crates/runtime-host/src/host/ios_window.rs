// SPDX-License-Identifier: AGPL-3.0-only

//! The window of an iPhone (since 0.12.205; `runtime-client` 54; `contracts/live-view.md`, "An
//! iPhone's window"): what the Runtime asks of the phone before the window opens and before each
//! action of whoever controls it. Everything else is a window's as of any device: the lease, the one
//! picture for one action, the records and the return.
//!
//! - **Is the phone there.** No watch follows an iPhone's connection, so each refresh and each
//!   gesture first looks whether it is plugged in (`acib devices`). The first look of a takeover
//!   keeps the number of that connection: a phone unplugged meanwhile, and one plugged in again, has
//!   lost this control, as an Android phone whose link went down has. A look without an answer says
//!   neither: the action is refused and the control stays.
//! - **Is its screen free.** A gesture streams the phone's screen while it lasts, and its end stops
//!   every stream there is, somebody else's too. So a window opens, and a takeover begins, only on a
//!   phone seen to stream to nobody (`acib hid-probe --usb-only`). While work of the Runtime holds
//!   the phone its own gestures stream, and a fenced phone may still have a child on it: the open
//!   asks nothing then and says that it did not look, and the takeover, which waits for that work to
//!   end, asks. Nothing is written down of a stream that a Runtime killed in a gesture left on the
//!   phone: the next start finds it here, and refuses.
//!
//! Both looks only read. The one before a takeover's actions is made under the takeover's lease. The
//! one before the open has none, so it holds the device's admission guard to its end, as a keyless
//! observation does: work that comes meanwhile waits in the queue and is granted right after it,
//! and no two programs are on the phone at once. It waits for nobody: a guard somebody else holds is
//! the phone at work.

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
    /// Before the window of the iPhone `registered` opens: whether the phone was looked at, which is
    /// refused unless it is plugged in and streams its screen to nobody. Nothing is asked of a phone
    /// that somebody holds, a lease or the device's admission guard, or that is fenced; such a window
    /// opens all the same and its first refresh looks.
    pub(super) fn admit_ios_window(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        registered: &RegisteredInstance,
    ) -> Result<bool, RequestFailure> {
        const AT: ContractLocation = ContractLocation::LiveViewOpen;
        let (instance, alias) = (registered.instance_id(), registered.instance_alias.as_str());
        let guard = self.instance_guard(instance)?;
        // Held until this returns: no lease is granted while the look's program runs.
        let Some(_admission) = self.try_lock_admission(&guard, instance)? else {
            return Ok(false);
        };
        if self.phone_taken(instance)? {
            return Ok(false);
        }
        let seen = match self.execution()?.observe_ios_screen_stream(alias) {
            Ok(seen) => seen,
            Err(error) => {
                let links = request.event_links(Some(instance), None, None);
                return Err(self.look_failed((instance, alias), AT, links, &error));
            }
        };
        match streamed(seen) {
            None => Ok(true),
            Some(unready) => Err(denied(refused(AT, alias, unready))),
        }
    }

    /// Before a refresh or a gesture of `control`, whose lease is `token`: an iPhone it controls is
    /// plugged in under the connection of its first look, at which its screen was free. Any other
    /// device is not asked. A phone that is not as it has to be takes the control back; a look
    /// without an answer refuses this action alone, and the next one looks again.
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
        match looked {
            Ok(None) => Ok(()),
            Ok(Some(unready)) => {
                if unready.0 != LiveViewPhoneState::Unread {
                    control.revoke();
                }
                Err(denied(refused(AT, alias, unready)))
            }
            Err(error) => {
                let links = request.event_links(Some(instance), Some(token.lease_id()), None);
                Err(self.look_failed((instance, alias), AT, links, &error))
            }
        }
    }

    /// Whether the phone of `instance` is not free to be looked at: work holds it now, or an
    /// application on it is fenced, whose child may still be on the phone.
    fn phone_taken(&self, instance: InstanceId) -> RuntimeHostResult<bool> {
        let at_work = lock(&self.scheduler, ContractLocation::LiveViewOpen)?
            .active_lease(instance)
            .is_some();
        if at_work {
            return Ok(true);
        }
        for member in self.device_members(instance) {
            if self.resource_fenced(member)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// A look that did not run: refused as one without an answer. One whose child may still run
    /// leaves the instance's resources unconfirmed: the instance is fenced and waits for a person,
    /// and the request fails with the fence.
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
        match self.settle_unconfirmed_look(unconfirmed, instance, links) {
            Ok(fence) => RequestFailure::fence_without_terminal(fence),
            Err(poison) => RequestFailure::poison_without_terminal(poison),
        }
    }
}
