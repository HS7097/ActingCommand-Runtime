// SPDX-License-Identifier: AGPL-3.0-only

//! A control window acts on the frame its own lease captured, never on the video
//! surface's preceding stream. The host keeps only the binding, not another image.
//! Since 0.12.206 the other kind of control acts on that stream itself (`live_video.rs`): its
//! presses come through here too, resting on the device's screen instead of on a frame.

use super::live_control::{Control, control_refusal};
use super::live_video::{VideoPress, denied, time_ran_out};
use super::live_view::unix_ms_at;
use super::*;
use crate::codes::{CapturePurpose, LiveViewCode};
use actingcommand_contract::{
    ACIB_TOUCH_BACKEND, CaptureFrameShape, CaptureFrameTransform, CaptureGeometryObservation,
    CaptureGeometrySource, CaptureRotationObservation, CaptureRotationSource, EmulatorCapability,
    EmulatorCapabilityImplementation, EmulatorCapabilityProfile, InputFrameReference,
    LiveViewControlCapabilities, LiveViewGesture,
};
use actingcommand_device::{
    ACIB_TAP_PRESS_MS, ACIB_WINDOW_SETUP_MS, DeviceError, DeviceResult, InputBridgeGesture,
    InputCheckPhase, InputCheckStop, InputOperationCheck, IosInputProblem, TouchBackendName,
    acib_window_lift_ms,
};
use actingcommand_execution_kernel::{
    CaptureDelivery, CaptureGeometrySessionRef, FrameOwner, HandsetEndpoint,
};
use actingcommand_runtime_config::LiveViewControlSettings;
use actingcommand_runtime_config::live_view::MIN_CONTROL_IOS_PICTURE_MAX_AGE_MS;
use std::sync::Weak;

// Nothing of the picture's time is left to press in otherwise. The configuration refuses a smaller
// value of its key as it is read; this holds the least it takes above what the program may take.
const _: () = assert!(ACIB_WINDOW_SETUP_MS < MIN_CONTROL_IOS_PICTURE_MAX_AGE_MS);

/// How old a control frame may be as its gesture starts, by the window's settings. The picture of an
/// iPhone and everything asked of the phone between it and the gesture are programs of their own,
/// about a second each, so it has a time of its own, counted to the finger's landing. That is up to
/// [`ACIB_WINDOW_SETUP_MS`] after its program started, and nothing calls that program back: what it
/// may take is off the picture's age before it starts. The age counts from before the picture's own
/// program started, which took as long to start as the gesture's does.
const fn frame_max_age_ms(backend: CaptureBackendName, settings: &LiveViewControlSettings) -> u64 {
    match backend {
        CaptureBackendName::AcibScreenCapture => settings
            .ios_picture_max_age_ms
            .saturating_sub(ACIB_WINDOW_SETUP_MS),
        _ => settings.picture_max_age_ms,
    }
}

fn stale() -> RequestFailure {
    control_refusal(LiveViewCode::ControlFrameStale)
}

fn unsupported() -> RequestFailure {
    control_refusal(LiveViewCode::ControlUnsupported)
}

/// Only a confirmed pre-contact refusal reaches here. A missing reply keeps
/// the ordinary backend failure and its indeterminate effect. An iPhone's gesture that pressed
/// nothing says why with its own code; only one that ran out of the time before its press is a
/// picture grown too old to press on.
fn press_refusal(error: &ExecutionKernelError) -> RuntimeHostError {
    if let Some(failure) = error.failure_context().ios_input_failure()
        && !matches!(
            failure.problem,
            IosInputProblem::IosNoTimeLeft | IosInputProblem::AcibDeadlinePassed
        )
    {
        return RuntimeHostError::execution(HostLocation::ExecuteInputBackend, error);
    }
    let code = match error.failure_context().input_check_stop() {
        Some(InputCheckStop::Lease) => LiveViewCode::ControlLost,
        Some(InputCheckStop::Cancelled) => LiveViewCode::ControlInvalid,
        Some(InputCheckStop::Deadline) | None => LiveViewCode::ControlFrameStale,
    };
    let refusal = RuntimeHostError::request(
        code,
        ContractLocation::LiveViewControl,
        RuntimeErrorCode::InvalidRequest,
    );
    if error.failure_context().input_check_stop().is_some() {
        refusal
    } else {
        refusal.with_caused_by(
            RuntimeHostError::execution(HostLocation::ExecuteInputBackend, error).outcome(),
        )
    }
}

/// One successful publication. The owner takes it out before checking an input
/// or requesting another frame, including on refusal.
pub(super) struct ControlFrame {
    pub(super) frame_id: FrameId,
    pub(super) frame_seq: u64,
    pub(super) geometry_seq: u64,
    pub(super) expires_at_unix_ms: u64,
    expires_monotonic_ms: u64,
    backend: CaptureBackendName,
    pub(super) producer: CaptureGeometrySessionRef,
    pub(super) reference: InputFrameReference,
    image_width: u32,
    image_height: u32,
}

impl ControlFrame {
    pub(super) fn fresh(&self, now: RuntimeClockSample) -> bool {
        now.monotonic_ms < self.expires_monotonic_ms && now.unix_ms < self.expires_at_unix_ms
    }

    /// The exact sample the hub wrote, independently for each axis because the
    /// shorter side was rounded. Nemu's bottom-up pixels have already been flipped.
    fn action(&self, gesture: LiveViewGesture) -> Result<InputAction, RequestFailure> {
        let axis = |pixel: u32, image: u32, device: u32| {
            let outside = || control_refusal(LiveViewCode::ControlPointOutside);
            if pixel >= image {
                return Err(outside());
            }
            i32::try_from(u64::from(pixel) * u64::from(device) / u64::from(image))
                .map_err(|_| outside())
        };
        let x = |i| axis(i, self.image_width, self.reference.width);
        let y = |j| axis(j, self.image_height, self.reference.height);
        Ok(match gesture {
            LiveViewGesture::Tap { x: i, y: j } => InputAction::Tap { x: x(i)?, y: y(j)? },
            LiveViewGesture::LongTap {
                x: i,
                y: j,
                duration_ms,
            } => InputAction::LongTap {
                x: x(i)?,
                y: y(j)?,
                duration_ms,
            },
            LiveViewGesture::Swipe {
                from_x,
                from_y,
                to_x,
                to_y,
                duration_ms,
            } => InputAction::Swipe {
                x1: x(from_x)?,
                y1: y(from_y)?,
                x2: x(to_x)?,
                y2: y(to_y)?,
                duration_ms,
            },
            LiveViewGesture::Back {} => return Err(unsupported()),
        })
    }
}

/// Only the paired Nemu SDK and the ACIPB frame header provide a touch fence
/// for exactly the image shown. No default-display inference from size or number.
/// An iPhone's two sides are one by their making: `acib` takes the picture of the phone's main
/// display, whole and the way the interface is turned, and touches the main touchscreen on it. Its
/// picture must say just that; which way a landscape one is turned is read before the gesture.
fn same_screen(frame: &Frame, backend: CaptureBackendName) -> bool {
    let CaptureGeometryObservation::Observed(geometry) = &frame.geometry else {
        return false;
    };
    if frame.backend_name != backend
        || geometry.backend != backend
        || geometry.logical_display_extent.width() != frame.width
        || geometry.logical_display_extent.height() != frame.height
    {
        return false;
    }
    match (
        backend,
        &geometry.source,
        geometry.frame_transform,
        geometry.rotation,
    ) {
        (
            CaptureBackendName::NemuIpc,
            CaptureGeometrySource::NemuSdkDisplay { .. },
            Some(CaptureFrameTransform::FlipVertical),
            CaptureRotationObservation::NotProvidedBySource,
        ) => frame
            .selection
            .as_ref()
            .and_then(|selection| selection.nemu_frame.as_ref())
            .is_some_and(|native| native.dimensions() == (frame.width, frame.height)),
        (
            CaptureBackendName::Acipb,
            CaptureGeometrySource::AcipbFrameHeader,
            Some(CaptureFrameTransform::Identity),
            CaptureRotationObservation::Observed {
                source: CaptureRotationSource::FrameHeader,
                ..
            },
        ) => true,
        (
            CaptureBackendName::AcibScreenCapture,
            CaptureGeometrySource::AcibScreenshot { shape },
            Some(CaptureFrameTransform::Identity),
            CaptureRotationObservation::Observed {
                rotation,
                source: CaptureRotationSource::PictureShape,
            },
        ) => {
            *shape == CaptureFrameShape::of(geometry.logical_display_extent)
                && rotation == shape.rotation()
        }
        _ => false,
    }
}

/// Whether `profile` performs every one of `rows`, each by the backend named beside it.
fn performs(profile: &EmulatorCapabilityProfile, rows: &[(EmulatorCapability, &str)]) -> bool {
    rows.iter().all(|(kind, implementation)| {
        let row = profile.evidence(*kind);
        row.implementation() == Some(EmulatorCapabilityImplementation::Supported)
            && row.evidence_ref() == *implementation
    })
}

/// Both kinds of control take the same gestures. Two pairs send keys through adb. Neither proves that
/// the key goes to the display of this capture. An iPhone takes no key at all.
const GESTURES: LiveViewControlCapabilities = LiveViewControlCapabilities {
    tap: true,
    long_tap: true,
    swipe: true,
    back: false,
};

impl HostShared {
    fn control_pair(
        &self,
        registered: &RegisteredInstance,
    ) -> Result<CaptureBackendName, RequestFailure> {
        let resolved = self.resolve_registered_backend(registered)?;
        let config = resolved.configuration().ok_or_else(unsupported)?;
        let endpoint = registered.bound_adb_endpoint().ok_or_else(unsupported)?;
        let backend = match (endpoint.handset(), config.input_backend.as_str()) {
            (None, "nemu_ipc") => CaptureBackendName::NemuIpc,
            (Some(HandsetEndpoint::Bound(_)), "acipb") => CaptureBackendName::Acipb,
            // A bound iPhone has one pair, whatever stand-ins its configuration holds.
            (Some(HandsetEndpoint::Ios(Some(_))), _) => CaptureBackendName::AcibScreenCapture,
            _ => return Err(unsupported()),
        };
        let ios = backend == CaptureBackendName::AcibScreenCapture;
        let touch = if ios {
            ACIB_TOUCH_BACKEND
        } else {
            backend.as_str()
        };
        let profile = resolved.capabilities().ok_or_else(unsupported)?;
        let implemented = performs(
            profile,
            &[
                (EmulatorCapability::CaptureFrame, backend.as_str()),
                (EmulatorCapability::InputTap, touch),
                (EmulatorCapability::InputLongTap, touch),
                (EmulatorCapability::InputSwipe, touch),
            ],
        );
        if !implemented
            || (!ios && config.capture_backend != backend.as_str())
            || registered.provenance() != ExecutionBackendProvenance::PhysicalDevice
            || registered.unresolved_emulator().is_some()
        {
            return Err(unsupported());
        }
        Ok(backend)
    }

    pub(super) fn live_input_capabilities(
        &self,
        alias: &str,
    ) -> Result<LiveViewControlCapabilities, RequestFailure> {
        self.control_pair(&self.resolve_instance(alias)?)?;
        Ok(GESTURES)
    }

    /// The touch of a control on the window's video (since 0.12.206): one that reads the screen it
    /// presses on just before the finger, which is an emulator's Nemu pair or an Android handset's
    /// InputBridge. Nothing is asked of the capture: no picture of it is pressed on. An iPhone has
    /// no video to press on.
    pub(super) fn video_touch(
        &self,
        registered: &RegisteredInstance,
    ) -> Result<TouchBackendName, RequestFailure> {
        let resolved = self.resolve_registered_backend(registered)?;
        let config = resolved.configuration().ok_or_else(unsupported)?;
        let endpoint = registered.bound_adb_endpoint().ok_or_else(unsupported)?;
        let touch = match (endpoint.handset(), config.input_backend.as_str()) {
            (None, "nemu_ipc") => TouchBackendName::NemuIpc,
            (Some(HandsetEndpoint::Bound(_)), "acipb") => TouchBackendName::Acipb,
            _ => return Err(unsupported()),
        };
        let profile = resolved.capabilities().ok_or_else(unsupported)?;
        let implemented = performs(
            profile,
            &[
                (EmulatorCapability::InputTap, touch.as_str()),
                (EmulatorCapability::InputLongTap, touch.as_str()),
                (EmulatorCapability::InputSwipe, touch.as_str()),
            ],
        );
        if !implemented
            || registered.provenance() != ExecutionBackendProvenance::PhysicalDevice
            || registered.unresolved_emulator().is_some()
        {
            return Err(unsupported());
        }
        Ok(touch)
    }

    pub(super) fn live_video_capabilities(
        &self,
        alias: &str,
    ) -> Result<LiveViewControlCapabilities, RequestFailure> {
        self.video_touch(&self.resolve_instance(alias)?)?;
        Ok(GESTURES)
    }

    pub(super) fn capture_control_frame(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        conn: ConnectionId,
        control: &Arc<Control>,
    ) -> Result<ControlFrame, RequestFailure> {
        let instance = token.instance_id();
        let guard = self.instance_guard(instance)?;
        let admission = self
            .try_lock_admission(&guard, instance)?
            .ok_or_else(|| control_refusal(LiveViewCode::ControlBusy))?;
        self.check_live_control(control, token)?;
        let registered = self.validated_instance(request, token, conn)?;
        if registered.instance_id() != control.instance_id()
            || registered.instance_alias != control.alias()
        {
            return Err(control_refusal(LiveViewCode::ControlInvalid));
        }
        let backend = self.control_pair(&registered)?;
        self.prepare_live_control_capture(request, control, token, &admission)?;
        self.check_live_control(control, token)?;
        let issued = self
            .events
            .issuer()
            .mint_frame_id()
            .map_err(|_| runtime_identifier_error())?;
        let frame_id = *issued.transport();
        let links = request
            .event_links(Some(instance), Some(token.lease_id()), None)
            .with_frame_id(issued);
        // Use the start, not publication, as the conservative age bound. A
        // retained stream also receives this refresh's own lower bound.
        let began = self.runtime_clock_sample()?;
        let capture = self.capture_session_frame(
            control.alias(),
            &links,
            CaptureDelivery::Control,
            &admission,
        )?;
        let frame = capture.frame;
        self.append_capture_completed(
            links,
            frame.width,
            frame.height,
            frame.capture_acquire_us(),
        )?;
        self.note_capture_timing(
            control.alias(),
            CapturePurpose::LiveControl,
            frame.capture_timing(),
        );
        self.check_live_control(control, token)?;
        if capture.producer.instance_id() != instance || !same_screen(&frame, backend) {
            return Err(stale());
        }
        let reference = InputFrameReference {
            frame_id,
            width: frame.width,
            height: frame.height,
        };
        reference.validate().map_err(|_| stale())?;
        self.execution()?
            .commit_input_frame(control.alias(), reference, FrameOwner::Lease)
            .map_err(|error| {
                RequestFailure::frame_handoff(
                    HostLocation::CommitCaptureInputFrame,
                    &error,
                    Some(instance),
                )
            })?;
        drop(admission);
        let expires_monotonic_ms = began
            .monotonic_ms
            .saturating_add(frame_max_age_ms(backend, control.settings()))
            .min(token.expires_at_monotonic_ms());
        let expires_at_unix_ms = unix_ms_at(expires_monotonic_ms, began).min(control.view_expiry());
        self.check_live_control(control, token)?;
        let now = self.runtime_clock_sample()?;
        if now.monotonic_ms >= expires_monotonic_ms || now.unix_ms >= expires_at_unix_ms {
            return Err(stale());
        }
        let (frame_seq, geometry_seq, image_width, image_height) = self.publish_live_control(
            conn,
            control.view_id(),
            control.id(),
            control.alias(),
            frame_id,
            &frame,
        )?;
        let published = ControlFrame {
            frame_id,
            frame_seq,
            geometry_seq,
            expires_at_unix_ms,
            expires_monotonic_ms,
            backend,
            producer: capture.producer,
            reference,
            image_width,
            image_height,
        };
        if !published.fresh(self.runtime_clock_sample()?) {
            return Err(stale());
        }
        Ok(published)
    }

    pub(super) fn send_control_input(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        conn: ConnectionId,
        frame: ControlFrame,
        gesture: LiveViewGesture,
        control: &Arc<Control>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let action = frame.action(gesture)?;
        let ios = frame.backend == CaptureBackendName::AcibScreenCapture;
        // Nothing reaches an iPhone's gesture between the start of its program and its lift, so
        // the permission has to last for all of that, not for the contact alone.
        let lasting = |contact_ms| {
            Duration::from_millis(if ios {
                acib_window_lift_ms(contact_ms)
            } else {
                contact_ms
            })
        };
        // Nemu's tap hold belongs to the paired backend, not the host. Its
        // worker checks the configured value in the actual plan before Down.
        let requested = match action {
            InputAction::Tap { x, y } if frame.backend == CaptureBackendName::Acipb => {
                Some(InputBridgeGesture::Tap { at: (x, y) }.planned().0)
            }
            InputAction::Tap { .. } if ios => Some(lasting(ACIB_TAP_PRESS_MS)),
            InputAction::Tap { .. } => None,
            InputAction::LongTap { duration_ms, .. } | InputAction::Swipe { duration_ms, .. } => {
                Some(lasting(duration_ms))
            }
            _ => return Err(unsupported()),
        };
        self.confirm_window_phone(request, control, token)?;
        let context = RuntimeInputContext {
            input_frame: Some(frame.reference),
            live: Some(LiveInput::new(
                LiveBasis::Picture(Arc::new(frame)),
                Arc::clone(control),
                requested,
                self.own_handle
                    .get()
                    .cloned()
                    .ok_or_else(|| control_refusal(LiveViewCode::ControlUnavailable))?,
            )),
            ..RuntimeInputContext::default()
        };
        self.input(
            request,
            token,
            &action,
            conn,
            ExecutionBackendProvenance::PhysicalDevice,
            context,
        )
        .map(|(success, _)| success)
    }
}

/// What a window's gesture rests on.
#[derive(Clone)]
pub(super) enum LiveBasis {
    /// The one picture its control asked for.
    Picture(Arc<ControlFrame>),
    /// The device's screen as it was read, for a press on a frame of the window's video.
    Screen(Arc<VideoPress>),
}

#[derive(Clone)]
pub(super) struct LiveInput {
    pub(super) basis: LiveBasis,
    control: Arc<Control>,
    requested: Option<Duration>,
    host: Weak<HostShared>,
}

/// What is left at `now` of the lease `token` and of the window, whichever ends first: a gesture has
/// to be shorter.
fn time_left(control: &Control, token: &LeaseToken, now: RuntimeClockSample) -> Duration {
    let lease_ms = token
        .expires_at_monotonic_ms()
        .saturating_sub(now.monotonic_ms);
    let view_ms = control.view_expiry().saturating_sub(now.unix_ms);
    Duration::from_millis(lease_ms.min(view_ms))
}

impl LiveInput {
    pub(super) const fn new(
        basis: LiveBasis,
        control: Arc<Control>,
        requested: Option<Duration>,
        host: Weak<HostShared>,
    ) -> Self {
        Self {
            basis,
            control,
            requested,
            host,
        }
    }

    /// The press on the window's video this is, if it is one.
    pub(super) fn video_press(&self) -> Option<&VideoPress> {
        match &self.basis {
            LiveBasis::Picture(_) => None,
            LiveBasis::Screen(press) => Some(press),
        }
    }

    /// What `error`, confirmed to have come before any contact, is to the window.
    pub(super) fn refusal(&self, error: &ExecutionKernelError) -> RuntimeHostError {
        match &self.basis {
            LiveBasis::Picture(_) => press_refusal(error),
            LiveBasis::Screen(press) => press.refusal(error),
        }
    }

    /// A backend-open refusal and an in-session refusal are separate stages.
    /// Neither implies a refusal from its error code alone.
    pub(super) fn no_press(
        &self,
        action: &InputAction,
        error: &ExecutionKernelError,
    ) -> Option<actingcommand_device::AcipbNoPress> {
        use actingcommand_device::AcipbNoPress;

        let acipb = match &self.basis {
            LiveBasis::Picture(frame) => frame.backend == CaptureBackendName::Acipb,
            LiveBasis::Screen(press) => press.touch() == TouchBackendName::Acipb,
        };
        if !acipb
            || !matches!(
                action,
                InputAction::Tap { .. } | InputAction::LongTap { .. } | InputAction::Swipe { .. }
            )
        {
            return None;
        }
        let stage = error.failure_context().acipb_failure()?.no_press?;
        if stage == AcipbNoPress::Opening
            && (error.resource_quiescence() == Some(ResourceQuiescence::Unconfirmed)
                || error.secondary_code().is_some()
                || !error.lifecycle_causes().is_empty()
                || error.cleanup_cause().is_some())
        {
            return None;
        }
        Some(stage)
    }

    /// How long the gesture is, `planned` by its backend where that says so, and the time that is
    /// left for it, where it does not fit into that any more; one whose length nobody knows fits.
    fn short_of_time(
        &self,
        token: &LeaseToken,
        now: RuntimeClockSample,
        planned: Option<Duration>,
    ) -> Option<(Duration, Duration)> {
        let left = time_left(&self.control, token, now);
        let length = self.requested.max(planned)?;
        (length >= left).then_some((length, left))
    }

    pub(super) fn validate(
        &self,
        host: &HostShared,
        token: &LeaseToken,
        registered: &RegisteredInstance,
    ) -> Result<(), RequestFailure> {
        host.check_live_control(&self.control, token)?;
        let now = host.runtime_clock_sample()?;
        let same = registered.instance_id() == self.control.instance_id()
            && registered.instance_alias == self.control.alias();
        match &self.basis {
            LiveBasis::Picture(frame) => {
                if !same || host.control_pair(registered)? != frame.backend || !frame.fresh(now) {
                    return Err(stale());
                }
            }
            LiveBasis::Screen(press) => {
                if !same || host.video_touch(registered)? != press.touch() {
                    return Err(unsupported());
                }
            }
        }
        let Some((required, left)) = self.short_of_time(token, now, None) else {
            return Ok(());
        };
        Err(match &self.basis {
            LiveBasis::Picture(_) => control_refusal(LiveViewCode::ControlUnavailable),
            // The window was made to last for the press and its margin, and more than the margin went by
            // on the way. The device is still the window's.
            LiveBasis::Screen(_) => denied(time_ran_out(required, left)),
        })
    }

    pub(super) fn fenced(
        &self,
        witness: Arc<FencedWrite>,
        native: Option<Arc<dyn InputOperationCheck>>,
    ) -> Arc<dyn InputOperationCheck> {
        Arc::new(PressCheck {
            live: self.clone(),
            witness,
            native,
        })
    }
}

struct PressCheck {
    live: LiveInput,
    witness: Arc<FencedWrite>,
    native: Option<Arc<dyn InputOperationCheck>>,
}

impl InputOperationCheck for PressCheck {
    fn stale_frame(&self, error: DeviceError) -> DeviceError {
        error.with_input_unsupported()
    }

    fn check(&self, phase: InputCheckPhase) -> DeviceResult<Duration> {
        // Only the Nemu worker needs a running deadline, including for the
        // final lift. Never cut that deadline short because the picture aged.
        self.native
            .as_ref()
            .ok_or_else(|| DeviceError::fatal("missing native input check"))?
            .check(phase)
    }

    fn before_press(&self, planned: Option<Duration>) -> DeviceResult<()> {
        // This callback runs on the worker, after a possible backend open,
        // without re-entering the host's admission, session or view locks.
        let stopped = |why| {
            DeviceError::input_check_stopped(why, "control frame no longer usable")
                .with_input_unsupported()
        };
        let host = self
            .live
            .host
            .upgrade()
            .ok_or_else(|| stopped(InputCheckStop::Cancelled))?;
        let control = &self.live.control;
        // A handset can disconnect or become unavailable during the touch
        // handshake. Read each in-memory hold alone, before taking the scheduler.
        let failure = |error: RuntimeHostError| DeviceError::fatal(error.to_string());
        for &member in control.members() {
            if !host.control_link_ready(member).map_err(failure)?
                || host.device_state_hold(member).map_err(failure)?.is_some()
            {
                control.revoke();
                return Err(stopped(InputCheckStop::Cancelled));
            }
        }
        control.check_peer().map_err(|error| {
            DeviceError::input_check_stopped(InputCheckStop::Cancelled, error.to_string())
                .with_input_unsupported()
        })?;
        let scheduler = host
            .scheduler
            .lock()
            .map_err(|_| DeviceError::fatal("control scheduler is poisoned"))?;
        let now = host
            .runtime_clock_sample()
            .map_err(|error| DeviceError::fatal(error.to_string()))?;
        if host.fatal.is_shutdown_requested()
            || control.revoked()
            || now.unix_ms >= control.view_expiry()
        {
            return Err(stopped(InputCheckStop::Cancelled));
        }
        if let LiveBasis::Picture(frame) = &self.live.basis
            && !frame.fresh(now)
        {
            return Err(stopped(InputCheckStop::Deadline));
        }
        let short = self.live.short_of_time(self.witness.token(), now, planned);
        if short.is_some() && matches!(self.live.basis, LiveBasis::Picture(_)) {
            control.revoke();
            return Err(stopped(InputCheckStop::Lease));
        }
        scheduler
            .validate_destructive_step(&self.witness, control.connection_id(), now.monotonic_ms)
            .map_err(|error| {
                if error.is_fatal() {
                    DeviceError::fatal(error.to_string())
                } else {
                    stopped(InputCheckStop::Lease)
                }
            })?;
        if scheduler
            .active_lease(control.instance_id())
            .is_none_or(|lease| lease.preempt_requested())
        {
            return Err(stopped(InputCheckStop::Lease));
        }
        // The native check takes the scheduler itself.
        drop(scheduler);
        let LiveBasis::Screen(press) = &self.live.basis else {
            return Ok(());
        };
        // A hold that ended, or that who comes first asks for, was told above. Here the device is the
        // window's still, and the next press makes the window last anew.
        if let Some((required, remaining)) = short {
            press.out_of_time(required, remaining);
            return Err(stopped(InputCheckStop::Deadline));
        }
        // Whether the frame is too old comes last: everything above took its time.
        let left = self
            .native
            .as_ref()
            .map(|native| native.check(InputCheckPhase::Continue))
            .transpose()?;
        if !press.land(&host, planned, left).map_err(failure)? {
            return Err(stopped(InputCheckStop::Deadline));
        }
        Ok(())
    }
}
