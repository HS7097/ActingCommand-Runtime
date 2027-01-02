// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::ExecutionKernelCode;
use crate::display_stream::DisplayStreams;
use crate::frame_tap::FrameTaps;
use crate::session::{CaptureDelivery, InputChecks};
use crate::{
    CaptureLinks, DisplayStreamFailure, ExecutionBackendProvider, ExecutionInputOutcome,
    ExecutionKernelError, ExecutionKernelResult, ExecutionResourceCloseOutcome, ExecutionSession,
    FrameOwner, FrameTapPoint, InputFrameContext, InputScreenRead, PreparedInputAction,
    ResolvedAdbEndpoint, ResolvedExecutionInstance,
};
use actingcommand_contract::{
    ApplicationLifecycleAction, CaptureGeometryObservation, EmulatorInstanceAction, FencedWrite,
    InputAction, InputFrameReference, InstanceId, MonitorObservation,
};
use actingcommand_device::{
    DeviceCloseAuthority, DisplayStreamSettings, EmulatorControlOutcome, EmulatorControlResult,
    Frame, InputOperationCheck, InputScreen, LiveStream,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak};
use std::thread;
use std::time::Instant;

struct KernelState {
    session_generation: u64,
    sessions: BTreeMap<InstanceId, Arc<ExecutionSession>>,
    /// Workflow #191 H: instances whose session is being closed outside the state lock. Each
    /// still owns its resources until the close result is recorded.
    closing: BTreeSet<InstanceId>,
    closed: bool,
    close_result: Option<ExecutionKernelResult<()>>,
    instance_closes: BTreeMap<InstanceId, ExecutionKernelResult<ExecutionResourceCloseOutcome>>,
}

impl KernelState {
    /// The session `reference` names, while it is the registered one of its instance.
    fn registered(&self, reference: &CaptureGeometrySessionRef) -> Option<&Arc<ExecutionSession>> {
        self.sessions.get(&reference.instance_id).filter(|session| {
            !self.closed && Weak::ptr_eq(&reference.session, &Arc::downgrade(session))
        })
    }
}

/// Resident daemon authority for production execution backend sessions.
pub struct ExecutionKernel {
    provider: Arc<dyn ExecutionBackendProvider>,
    state: Mutex<KernelState>,
    /// The console's live view, S2: each application's frame tap point, by alias, which every
    /// session of that application hands its frames. Taken under `state` when a session starts,
    /// and alone by [`Self::frame_tap`].
    frame_taps: FrameTaps,
    /// The console's live view, S6: the streams kept for the live views alone, by alias; no
    /// session's, with locks of their own that nothing takes under `state`.
    display_streams: DisplayStreams,
}

/// Weak association with the exact session that produced a retained frame.
pub struct CaptureGeometrySessionRef {
    instance_id: InstanceId,
    session: Weak<ExecutionSession>,
}

impl CaptureGeometrySessionRef {
    pub const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    pub fn same_session(&self, other: &Self) -> bool {
        self.instance_id == other.instance_id && Weak::ptr_eq(&self.session, &other.session)
    }
}

impl ExecutionKernel {
    pub fn new(provider: Arc<dyn ExecutionBackendProvider>) -> Self {
        Self {
            provider,
            state: Mutex::new(KernelState {
                session_generation: 0,
                sessions: BTreeMap::new(),
                closing: BTreeSet::new(),
                closed: false,
                close_result: None,
                instance_closes: BTreeMap::new(),
            }),
            frame_taps: FrameTaps::default(),
            display_streams: DisplayStreams::default(),
        }
    }

    /// The console's live view, S2 (`contracts/live-view.md`): the frame tap point of
    /// `instance_alias`, the same one every session of that application hands its frames to, made
    /// the first time it is asked for. Subscribing a mailbox to it touches no session, backend or
    /// device.
    pub fn frame_tap(&self, instance_alias: &str) -> Arc<FrameTapPoint> {
        self.frame_taps.point(instance_alias)
    }

    /// The console's live view, S6 (`contracts/live-view.md`, "The managed stream"): opens a
    /// stream of the device of `instance_alias` for the live views alone and keeps it, apart from
    /// every session, lease and record; its read-only handle, or `None` when the provider opens
    /// none for this application. Blocks as long as the open does, given up at its next step once
    /// `stopped` answers true. What the application's last stream left not confirmed closed is
    /// tried again first, and while any of it remains no other is opened. A device window pins
    /// the target with `expected`; the provider checks it as it takes the target.
    pub fn open_display_stream(
        &self,
        instance_alias: &str,
        expected: Option<&ResolvedAdbEndpoint>,
        settings: &DisplayStreamSettings,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<LiveStream>, DisplayStreamFailure> {
        self.display_streams.open(
            self.provider.as_ref(),
            instance_alias,
            expected,
            settings,
            stopped,
        )
    }

    /// The console's live view, S6: why the application's stream of the views stopped by itself;
    /// `None` while it lives, and when the application has none.
    pub fn display_stream_fault(&self, instance_alias: &str) -> Option<DisplayStreamFailure> {
        self.display_streams.fault(instance_alias)
    }

    /// The console's live view, S6: closes the application's stream of the views, if it has one;
    /// its handle answers from then on that it ended. Returns how many of its resources are not
    /// confirmed closed (0 when all are): they are tried again before the application's next open
    /// and concern no session of it.
    pub fn close_display_stream(&self, instance_alias: &str) -> u16 {
        self.display_streams.close(instance_alias)
    }

    /// The console's live view, S6: how many resources the close of the application's last stream
    /// of the views left not confirmed closed. Never waits: 0 also while a stream of it is being
    /// opened or closed.
    pub fn display_stream_left(&self, instance_alias: &str) -> u16 {
        self.display_streams.left(instance_alias)
    }

    /// The console's live view, S6: tries again what the close of the application's last stream of
    /// the views left, a stream open now untouched; how many resources are still not confirmed
    /// closed. For an application no stream is opened of any more: its next open would try them.
    pub fn retry_display_stream(&self, instance_alias: &str) -> u16 {
        self.display_streams.retry_left(instance_alias)
    }

    /// The console's live view, S6: closes every stream of the views, tries what earlier closes
    /// left a last time, every application's at once, and opens none from now on; each application
    /// of whose stream a resource is not confirmed closed, with how many.
    pub fn close_display_streams(&self) -> Vec<(String, u16)> {
        self.display_streams.close_all()
    }

    pub fn resolve(
        &self,
        instance_alias: &str,
    ) -> ExecutionKernelResult<ResolvedExecutionInstance> {
        self.provider.resolve(instance_alias).ok_or_else(|| {
            ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionInstanceUnknown.code())
        })
    }

    pub fn vision_provider(
        &self,
    ) -> Option<Arc<dyn actingcommand_recognition_pack::VisionProvider>> {
        self.provider.vision_provider()
    }

    pub fn prepare_input(&self, action: InputAction) -> ExecutionKernelResult<PreparedInputAction> {
        action.try_into()
    }

    pub fn input(
        &self,
        instance_alias: &str,
        action: InputAction,
        step: Arc<FencedWrite>,
    ) -> ExecutionKernelResult<()> {
        let action = self.prepare_input(action)?;
        self.input_prepared(instance_alias, action, step)
            .map(|_| ())
    }

    pub fn input_prepared(
        &self,
        instance_alias: &str,
        action: PreparedInputAction,
        step: Arc<FencedWrite>,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        self.input_prepared_with_registration_guard(instance_alias, action, step, ())
    }

    /// Release the Host journal lock after session registration, before backend work.
    pub fn input_prepared_with_registration_guard<G>(
        &self,
        instance_alias: &str,
        action: PreparedInputAction,
        step: Arc<FencedWrite>,
        registration_guard: G,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        let session = self.session(instance_alias)?;
        drop(registration_guard);
        let result = session.input_prepared(action, step);
        self.finish_session_operation(&session, result)
    }

    /// Host keeps failed input resources until it admits close under the current lease.
    pub fn input_prepared_retained_with_registration_guard<G>(
        &self,
        instance_alias: &str,
        action: PreparedInputAction,
        step: Arc<FencedWrite>,
        registration_guard: G,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        self.input_prepared_in_frame(instance_alias, action, None, None, step, registration_guard)
    }

    pub fn input_prepared_in_frame<G>(
        &self,
        instance_alias: &str,
        action: PreparedInputAction,
        frame: Option<InputFrameReference>,
        check: Option<Arc<dyn InputOperationCheck>>,
        step: Arc<FencedWrite>,
        registration_guard: G,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        let session = self.session(instance_alias)?;
        drop(registration_guard);
        session
            .input_prepared_in_frame(action, frame, InputChecks::Native(check), step)
            .map_err(|error| error.with_instance_id(session.resolved().instance_id()))
    }

    /// A window may only send through the precise session which supplied its
    /// committed frame. Do not create a replacement when that session is gone.
    pub fn input_on_control_frame<G>(
        &self,
        producer: &CaptureGeometrySessionRef,
        action: PreparedInputAction,
        frame: InputFrameReference,
        check: Arc<dyn InputOperationCheck>,
        step: Arc<FencedWrite>,
        registration_guard: G,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        let session = self.exact_session(producer, &step)?;
        drop(registration_guard);
        session
            .ok_or_else(crate::session::missing_control_frame)?
            .input_prepared_in_frame(action, Some(frame), InputChecks::Window(check), step)
            .map_err(|error| error.with_instance_id(producer.instance_id))
    }

    /// Since 0.12.206: opens the input backend of `instance_alias` alone, when its session holds
    /// none, and reads the screen its presses land on now: its size, its rotation when the backend
    /// reads one, and whether it is the main display. Nothing is pressed and no frame is taken.
    /// With it the exact session that answered, the only one [`Self::input_on_screen`] presses
    /// through. A failure keeps the session for the Host's close, as a retained input's does.
    pub fn read_input_screen<G>(
        &self,
        instance_alias: &str,
        registration_guard: G,
    ) -> ExecutionKernelResult<(InputScreenRead, CaptureGeometrySessionRef)> {
        let session = self.session(instance_alias)?;
        drop(registration_guard);
        let instance_id = session.resolved().instance_id();
        let read = session
            .read_input_screen()
            .map_err(|error| error.with_instance_id(instance_id))?;
        Ok((
            read,
            CaptureGeometrySessionRef {
                instance_id,
                session: Arc::downgrade(&session),
            },
        ))
    }

    /// Since 0.12.206, beside [`Self::input_on_control_frame`]: a window's tap, long tap or swipe
    /// on the screen `screen` names, with no frame behind it. The backend reads the screen once
    /// more just before the press. Another one (its size, its rotation, another display) presses
    /// nothing, and the session and its backends stay open
    /// ([`ExecutionFailureContext::input_screen_change`](crate::ExecutionFailureContext)). Only
    /// the session whose screen was read (`reader`) is pressed through: when it is gone, or closes
    /// just as the press comes to it, nothing is pressed and no other is opened, since the emulator
    /// under the instance may be another by then (`execution_session_closed` either way); its caller
    /// confirms the target and reads the screen again. One that waits for its
    /// owner's close is not pressed through either, and that close stays its owner's
    /// (`execution_session_close_pending`); [`Self::screen_session_usable`] tells both before.
    pub fn input_on_screen<G>(
        &self,
        reader: &CaptureGeometrySessionRef,
        action: PreparedInputAction,
        screen: InputScreen,
        check: Arc<dyn InputOperationCheck>,
        step: Arc<FencedWrite>,
        registration_guard: G,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        let session = self.exact_session(reader, &step)?;
        drop(registration_guard);
        session
            .ok_or_else(crate::session::missing_screen_session)?
            .input_prepared_in_frame(action, None, InputChecks::Screen(check, screen), step)
            .map_err(|error| error.with_instance_id(reader.instance_id))
    }

    /// Since 0.12.206: whether the session that read the screen (`reader`) can still be pressed
    /// through by [`Self::input_on_screen`]: it is the registered one of its instance, and it does
    /// not wait for its owner's close after a failure (another work's capture, for one). Read from
    /// memory: no session is opened, asked or closed. When it cannot, its caller confirms the
    /// target and reads the screen again; an instance that has some session
    /// ([`Self::has_owned_resources`]) may have another one by then.
    pub fn screen_session_usable(
        &self,
        reader: &CaptureGeometrySessionRef,
    ) -> ExecutionKernelResult<bool> {
        Ok(self
            .lock_state()?
            .registered(reader)
            .is_some_and(|session| !session.needs_close()))
    }

    /// The session `reference` names, while it is the registered one of the instance `step` was
    /// admitted for.
    fn exact_session(
        &self,
        reference: &CaptureGeometrySessionRef,
        step: &FencedWrite,
    ) -> ExecutionKernelResult<Option<Arc<ExecutionSession>>> {
        Ok(self
            .lock_state()?
            .registered(reference)
            .filter(|_| step.token().instance_id() == reference.instance_id)
            .cloned())
    }

    pub fn capture(&self, instance_alias: &str) -> ExecutionKernelResult<Frame> {
        let session = self.session(instance_alias)?;
        let result = session.capture();
        self.finish_session_operation(&session, result)
    }

    /// Host retains the session while deciding whether a real close lease is available.
    pub fn capture_retained(&self, instance_alias: &str) -> ExecutionKernelResult<Frame> {
        let session = self.session(instance_alias)?;
        session
            .capture_retained()
            .map_err(|error| error.with_instance_id(session.resolved().instance_id()))
    }

    /// A capture of `owner` without an input frame (#411 A49: a monitor probe is an observer's).
    pub fn capture_retained_with_registration_guard<G>(
        &self,
        instance_alias: &str,
        owner: FrameOwner,
        registration_guard: G,
        memory: actingcommand_device::FrameMemoryBudget,
    ) -> ExecutionKernelResult<Frame> {
        self.capture_owned_frame(
            instance_alias,
            CaptureLinks::default(),
            CaptureDelivery::Shared(owner),
            None,
            registration_guard,
            memory,
        )
        .map(|(frame, _)| frame)
    }

    /// A capture of `owner` whose frame, by the identity `links` give it, becomes `owner`'s pending
    /// input frame (#411 A49: a read-only observe is an observer's, a Lab operation the lease
    /// holder's).
    pub fn capture_frame_retained_with_registration_guard<G>(
        &self,
        instance_alias: &str,
        links: impl Into<CaptureLinks>,
        owner: FrameOwner,
        registration_guard: G,
        memory: actingcommand_device::FrameMemoryBudget,
    ) -> ExecutionKernelResult<Frame> {
        self.capture_owned_frame(
            instance_alias,
            links.into(),
            CaptureDelivery::Shared(owner),
            None,
            registration_guard,
            memory,
        )
        .map(|(frame, _)| frame)
    }

    /// Carries the producing session without retaining another backend holder.
    pub fn capture_retained_with_geometry_session_and_registration_guard<G>(
        &self,
        instance_alias: &str,
        registration_guard: G,
        memory: actingcommand_device::FrameMemoryBudget,
    ) -> ExecutionKernelResult<(Frame, CaptureGeometrySessionRef)> {
        self.capture_frame_retained_with_geometry_session_and_registration_guard(
            instance_alias,
            CaptureLinks::default(),
            None,
            registration_guard,
            memory,
        )
    }

    /// Carries the producing session and the pending input frame identity (`links`) together. `floor`
    /// (#398 R1 §5.2, RD-3i) is the bound the frame must meet: after an input, that input's
    /// completion; while polling, the sequence of the frame delivered last. The capture is the
    /// lease holder's (#411 A49), a run's.
    pub fn capture_frame_retained_with_geometry_session_and_registration_guard<G>(
        &self,
        instance_alias: &str,
        links: impl Into<CaptureLinks>,
        floor: Option<actingcommand_device::CaptureFloor>,
        registration_guard: G,
        memory: actingcommand_device::FrameMemoryBudget,
    ) -> ExecutionKernelResult<(Frame, CaptureGeometrySessionRef)> {
        self.capture_owned_frame(
            instance_alias,
            links.into(),
            CaptureDelivery::Shared(FrameOwner::Lease),
            floor,
            registration_guard,
            memory,
        )
    }

    /// A host observation with its producing session. A private control refresh must
    /// acquire after the call even on a retained stream, not just after the last input.
    pub fn capture_for_observation<G>(
        &self,
        instance_alias: &str,
        links: CaptureLinks,
        delivery: CaptureDelivery,
        registration_guard: G,
        memory: actingcommand_device::FrameMemoryBudget,
    ) -> ExecutionKernelResult<(Frame, CaptureGeometrySessionRef)> {
        let floor = matches!(delivery, CaptureDelivery::Control).then(|| {
            actingcommand_device::CaptureFloor {
                after: Some(self.provider.session_now()),
                after_sequence: None,
            }
        });
        self.capture_owned_frame(
            instance_alias,
            links,
            delivery,
            floor,
            registration_guard,
            memory,
        )
    }

    fn capture_owned_frame<G>(
        &self,
        instance_alias: &str,
        links: CaptureLinks,
        delivery: CaptureDelivery,
        floor: Option<actingcommand_device::CaptureFloor>,
        registration_guard: G,
        memory: actingcommand_device::FrameMemoryBudget,
    ) -> ExecutionKernelResult<(Frame, CaptureGeometrySessionRef)> {
        let session = self.session(instance_alias)?;
        drop(registration_guard);
        let frame = session
            .capture_frame_retained(links, delivery, Some(memory), floor)
            .map_err(|error| error.with_instance_id(session.resolved().instance_id()))?;
        let reference = CaptureGeometrySessionRef {
            instance_id: session.resolved().instance_id(),
            session: Arc::downgrade(&session),
        };
        Ok((frame, reference))
    }

    /// Workflow #191 ps2: opens the instance's input and capture backends now (an instance
    /// resume reconnects at once) through the provider opens the lazy paths use; a backend the
    /// session holds is reused. Returns the reports of the opens made. The Host releases its
    /// journal lock after session registration and closes a failed session itself, as after a
    /// retained capture failure.
    pub fn open_instance_backends<G>(
        &self,
        instance_alias: &str,
        registration_guard: G,
        memory: actingcommand_device::FrameMemoryBudget,
    ) -> ExecutionKernelResult<Vec<actingcommand_device::BackendOpenObservation>> {
        self.open_instance_backends_until(instance_alias, registration_guard, memory, None)
    }

    /// Startup preparation stops before its next backend open when the Host's release
    /// deadline has elapsed. An in-flight native call retains its original result/cleanup.
    pub fn open_instance_backends_until<G>(
        &self,
        instance_alias: &str,
        registration_guard: G,
        memory: actingcommand_device::FrameMemoryBudget,
        deadline: Option<Instant>,
    ) -> ExecutionKernelResult<Vec<actingcommand_device::BackendOpenObservation>> {
        let session = self.session(instance_alias)?;
        drop(registration_guard);
        session
            .open_backends(memory, deadline)
            .map_err(|error| error.with_instance_id(session.resolved().instance_id()))
    }

    pub fn finish_failed_capture(
        &self,
        primary: ExecutionKernelError,
        authority: DeviceCloseAuthority,
    ) -> ExecutionKernelError {
        let Some(instance) = primary.instance_id() else {
            return primary;
        };
        match self.close_instance(instance, authority) {
            Ok(outcome) => primary.with_close_outcome(&outcome).with_close_recording(),
            Err(cleanup) => ExecutionKernelError::merge_cleanup(primary, cleanup),
        }
    }

    /// Called by the Runtime after its original capture event has committed; `owner` is the
    /// owner of that capture (#411 A49).
    pub fn commit_input_frame(
        &self,
        alias: &str,
        reference: InputFrameReference,
        owner: FrameOwner,
    ) -> ExecutionKernelResult<InputFrameContext> {
        self.existing_frame_session(alias)?
            .commit_input_frame(reference, owner)
    }

    pub fn resolve_input_frame(
        &self,
        alias: &str,
        reference: InputFrameReference,
    ) -> ExecutionKernelResult<InputFrameContext> {
        self.existing_frame_session(alias)?
            .resolve_input_frame(reference)
    }

    fn existing_frame_session(&self, alias: &str) -> ExecutionKernelResult<Arc<ExecutionSession>> {
        let instance = self.resolve(alias)?.instance_id();
        self.lock_state()?
            .sessions
            .get(&instance)
            .cloned()
            .ok_or_else(|| {
                ExecutionKernelError::fatal(ExecutionKernelCode::InputFrameSessionMissing.code())
            })
    }

    /// Reads only the capture object belonging to the original producing session.
    pub fn observe_capture_geometry(
        &self,
        reference: &CaptureGeometrySessionRef,
        deadline: Instant,
    ) -> ExecutionKernelResult<CaptureGeometryObservation> {
        self.capture_geometry_session(reference, deadline)?
            .observe_geometry(deadline)
            .map_err(|error| error.with_instance_id(reference.instance_id))
    }

    /// Checks the retained frame binding without querying the producer again.
    pub fn validate_capture_geometry_session(
        &self,
        reference: &CaptureGeometrySessionRef,
        deadline: Instant,
    ) -> ExecutionKernelResult<()> {
        self.capture_geometry_session(reference, deadline)?
            .validate_geometry_open(deadline)
            .map_err(|error| error.with_instance_id(reference.instance_id))
    }

    fn capture_geometry_session(
        &self,
        reference: &CaptureGeometrySessionRef,
        deadline: Instant,
    ) -> ExecutionKernelResult<Arc<ExecutionSession>> {
        crate::session::geometry_remaining(deadline)?;
        let state = self.state.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => crate::session::geometry_unavailable(
                ExecutionKernelCode::CaptureGeometryKernelBusy.code(),
                "the existing kernel session registry is busy",
            ),
            TryLockError::Poisoned(_) => ExecutionKernelError::fatal(
                ExecutionKernelCode::ExecutionKernelStatePoisoned.code(),
            ),
        })?;
        crate::session::geometry_remaining(deadline)?;
        if state.closed {
            return Err(state
                .close_result
                .as_ref()
                .and_then(|result| result.as_ref().err())
                .cloned()
                .unwrap_or_else(|| {
                    crate::session::geometry_unavailable(
                        ExecutionKernelCode::CaptureGeometryKernelClosed.code(),
                        "the kernel is closed",
                    )
                }));
        }
        if let Some(Err(error)) = state.instance_closes.get(&reference.instance_id)
            && error.resource_quiescence()
                == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
        {
            return Err(error.clone());
        }
        let session = state.sessions.get(&reference.instance_id).ok_or_else(|| {
            state
                .instance_closes
                .get(&reference.instance_id)
                .and_then(|result| result.as_ref().err())
                .cloned()
                .unwrap_or_else(|| {
                    crate::session::geometry_unavailable(
                        ExecutionKernelCode::CaptureGeometrySessionMissing.code(),
                        "the original producing session is no longer registered",
                    )
                })
        })?;
        if !Weak::ptr_eq(&reference.session, &Arc::downgrade(session)) {
            return Err(crate::session::geometry_unavailable(
                ExecutionKernelCode::CaptureGeometrySessionChanged.code(),
                "the registered session differs from the frame-producing session",
            ));
        }
        let session = Arc::clone(session);
        drop(state);
        Ok(session)
    }

    pub fn control_application(
        &self,
        instance_alias: &str,
        action: ApplicationLifecycleAction,
        step: Arc<FencedWrite>,
    ) -> ExecutionKernelResult<()> {
        self.control_application_with_registration_guard(instance_alias, action, step, ())
    }

    pub fn control_application_with_registration_guard<G>(
        &self,
        instance_alias: &str,
        action: ApplicationLifecycleAction,
        step: Arc<FencedWrite>,
        registration_guard: G,
    ) -> ExecutionKernelResult<()> {
        let session = self.session(instance_alias)?;
        drop(registration_guard);
        let result = session.control_application(action, step);
        self.finish_session_operation(&session, result)
    }

    /// One ADB baseline probe (slice #316-B3), driven on the provider directly like
    /// `control_instance`, outside any session; the device error comes back untyped.
    pub fn probe_adb_baseline(
        &self,
        instance_alias: &str,
    ) -> actingcommand_device::DeviceResult<()> {
        self.provider.probe_adb_baseline(instance_alias)
    }

    /// Workflow #398 RD-2 (model-398 v1.1 §4.1): opens the provider's device-link watch,
    /// outside any session; `None` when the provider has no bound handset. The device error
    /// comes back untyped.
    pub fn open_device_link_watch(
        &self,
    ) -> actingcommand_device::DeviceResult<Option<Box<dyn crate::DeviceLinkWatch>>> {
        self.provider.open_device_link_watch()
    }

    /// Workflow #398 RD-2 (model-398 v1.1 §4.3): one reconnect of a bound handset's transport,
    /// driven on the provider directly, outside any session; the device error comes back
    /// untyped.
    pub fn reconnect_handset(
        &self,
        instance_alias: &str,
    ) -> actingcommand_device::DeviceResult<()> {
        self.provider.reconnect_handset(instance_alias)
    }

    /// Workflow #398 RD-5b (model-398 v1.1 §7): the device-state shell of a bound handset and its
    /// configured application id, handed to `work` on the provider directly, outside any
    /// session; `Ok(false)` for any other instance, which gets no command. The device error
    /// comes back untyped.
    pub fn with_handset_state(
        &self,
        instance_alias: &str,
        work: &mut dyn FnMut(&mut dyn actingcommand_device::DeviceStateShell, &str),
    ) -> actingcommand_device::DeviceResult<bool> {
        self.provider.with_handset_state(instance_alias, work)
    }

    /// Workflow #501 S4: the adb and the device address an external runner of `instance_alias` is
    /// handed (`ExecutionBackendProvider::external_runner_device`), read from the provider's
    /// memory; nothing is run.
    pub fn external_runner_device(
        &self,
        instance_alias: &str,
    ) -> Option<crate::ExternalRunnerDevice> {
        self.provider.external_runner_device(instance_alias)
    }

    pub fn probe_adb_baseline_until(
        &self,
        instance_alias: &str,
        deadline: Instant,
        stopped: &dyn Fn() -> bool,
    ) -> ExecutionKernelResult<()> {
        self.provider
            .probe_adb_baseline_until(instance_alias, deadline, stopped)
            .map_err(|error| {
                ExecutionKernelError::device(
                    ExecutionKernelCode::ApplicationAdbBaselineFailed.code(),
                    &error,
                )
            })
    }

    /// Read-only: what the provider reports in the foreground of the instance next to its
    /// assigned application (slice #316-B3). Drives the provider directly like
    /// `control_instance`, outside any session; the device error comes back untyped so the
    /// host can classify it as an ADB failure itself.
    pub fn observe_foreground_application(
        &self,
        instance_alias: &str,
    ) -> actingcommand_device::DeviceResult<crate::ForegroundApplicationObservation> {
        self.provider.observe_foreground_application(instance_alias)
    }

    /// Workflow #515 FOCUS-READ: read-only, each display's window focus the provider reports for
    /// the instance (`ExecutionBackendProvider::observe_window_focus`), driven on the provider
    /// directly outside any session, as the foreground observation is; the device error comes back
    /// untyped for the host.
    pub fn observe_window_focus(
        &self,
        instance_alias: &str,
    ) -> actingcommand_device::DeviceResult<Vec<actingcommand_contract::DisplayFocusView>> {
        self.provider.observe_window_focus(instance_alias)
    }

    /// Since 0.12.196: read-only, the interface's orientation of an iOS handset for a frame of
    /// `width` x `height` a coordinate input was decided on
    /// (`ExecutionBackendProvider::observe_ios_orientation`), driven on the provider directly outside
    /// any session; the device error comes back untyped for the host. `usb_only` for an input of a
    /// person's window (since 0.12.205).
    pub fn observe_ios_orientation(
        &self,
        instance_alias: &str,
        width: u32,
        height: u32,
        usb_only: bool,
    ) -> actingcommand_device::DeviceResult<actingcommand_device::IosFrameOrientation> {
        self.provider
            .observe_ios_orientation(instance_alias, width, height, usb_only)
    }

    /// Workflow #479 IOS-RUN: read-only, whether the application is in front of an iOS handset for a
    /// frame of `width` x `height` (`ExecutionBackendProvider::observe_ios_front`), driven on the
    /// provider directly outside any session; the device error comes back untyped for the host.
    pub fn observe_ios_front(
        &self,
        instance_alias: &str,
        width: u32,
        height: u32,
    ) -> actingcommand_device::DeviceResult<actingcommand_device::IosFront> {
        self.provider
            .observe_ios_front(instance_alias, width, height)
    }

    /// Workflow #437 LADDER-FRONT (0.12.205): read-only, whether the application is in front of an iOS
    /// handset, of either shape (`ExecutionBackendProvider::observe_ios_application_front`), driven on
    /// the provider directly outside any session; the device error comes back untyped for the host.
    pub fn observe_ios_application_front(
        &self,
        instance_alias: &str,
    ) -> actingcommand_device::DeviceResult<actingcommand_device::IosFront> {
        self.provider.observe_ios_application_front(instance_alias)
    }

    /// Since 0.12.205: read-only, whether the iOS handset is plugged in now
    /// (`ExecutionBackendProvider::observe_ios_cable`), driven on the provider directly outside any
    /// session; the device error comes back untyped for the host.
    pub fn observe_ios_cable(
        &self,
        instance_alias: &str,
    ) -> actingcommand_device::DeviceResult<actingcommand_device::IosCable> {
        self.provider.observe_ios_cable(instance_alias)
    }

    /// Since 0.12.205: read-only, whether the iOS handset streams its screen now
    /// (`ExecutionBackendProvider::observe_ios_screen_stream`), driven on the provider directly
    /// outside any session; the device error comes back untyped for the host.
    pub fn observe_ios_screen_stream(
        &self,
        instance_alias: &str,
    ) -> actingcommand_device::DeviceResult<actingcommand_device::IosScreenStream> {
        self.provider.observe_ios_screen_stream(instance_alias)
    }

    /// Drives the provider's instance control surface directly: no session is opened, touched
    /// or closed here. The host closes the instance's device session first; after a start or
    /// restart its preparation phase reopens the session and keeps it (Workflow #191 H), after a
    /// stop nothing reopens it until the next use.
    pub fn control_instance(
        &self,
        instance_alias: &str,
        action: EmulatorInstanceAction,
    ) -> EmulatorControlResult<EmulatorControlOutcome> {
        self.provider.control_instance(instance_alias, action)
    }

    /// Workflow #381 B (review M3): one bounded read of the emulator instance's state, driven
    /// on the provider directly like `control_instance`: no session is opened or touched.
    pub fn read_emulator_instance_state(
        &self,
        instance_alias: &str,
    ) -> actingcommand_device::DeviceResult<actingcommand_device::InstanceState> {
        self.provider.read_instance_state(instance_alias)
    }

    /// Since 0.12.200: which emulator is under the instance's number now, by the name in the vendor
    /// tool's answer, `None` when it names none: one bounded read, driven like
    /// [`Self::read_emulator_instance_state`]; since 0.12.205 the whole answer.
    pub fn read_emulator_instance_identity(
        &self,
        instance_alias: &str,
    ) -> actingcommand_device::DeviceResult<actingcommand_device::InstanceState> {
        self.provider.read_instance_identity(instance_alias)
    }

    /// Since 0.12.205: one ADB probe of a discovery-bound instance at the port its vendor's tool
    /// reports (`ExecutionBackendProvider::probe_reported_adb_until`), bound to it or not, driven and
    /// told like [`Self::probe_adb_baseline_until`].
    pub fn probe_reported_adb_until(
        &self,
        instance_alias: &str,
        adb_port: u16,
        deadline: Instant,
        stopped: &dyn Fn() -> bool,
    ) -> ExecutionKernelResult<()> {
        self.provider
            .probe_reported_adb_until(instance_alias, adb_port, deadline, stopped)
            .map_err(|error| {
                ExecutionKernelError::device(
                    ExecutionKernelCode::ApplicationAdbBaselineFailed.code(),
                    &error,
                )
            })
    }

    /// Re-runs the provider's instance discovery on demand, driven on the provider directly
    /// like `control_instance`: no session is opened or touched and nothing is bound.
    pub fn discover_instances(
        &self,
    ) -> Result<crate::ProviderInstanceDiscovery, Box<crate::InstanceDiscoveryFailure>> {
        self.provider.discover_instances()
    }

    /// Workflow #511 HOSTDESK-1: one bounded, read-only read of where the emulator host program
    /// runs, driven on the provider directly: no session is opened or touched. `None` when the
    /// provider has no emulator host to read.
    pub fn read_emulator_host(&self) -> Option<actingcommand_contract::EmulatorHostPlacement> {
        self.provider.read_emulator_host()
    }

    /// Workflow #511 HOSTDESK-3: one placement of the emulator host program on the desktop
    /// `request` names, driven on the provider directly: no session is opened or touched. `None`
    /// when the provider has no emulator host.
    pub fn place_emulator_host(
        &self,
        request: &actingcommand_device::HostPlacementRequest,
    ) -> Option<actingcommand_device::HostPlacementReport> {
        self.provider.place_emulator_host(request)
    }

    /// Workflow #511 HOSTDESK-4 (fix round 2): the rule of the withdrawal of the emulator host
    /// program, driven on the provider directly: no session is opened or touched. `None` when the
    /// provider has no emulator host.
    pub fn withdraw_emulator_host(&self) -> Option<actingcommand_device::HostWithdrawal> {
        self.provider.withdraw_emulator_host()
    }

    /// #503 EMU-UNSTOP: one read of the instance's own emulator processes, driven on the provider
    /// directly: no session is opened or touched. `None` when the provider has none to read.
    pub fn read_instance_processes(
        &self,
        instance_alias: &str,
        stop_sent_unix_ms: Option<u64>,
    ) -> Option<actingcommand_device::InstanceProcessRead> {
        self.provider
            .read_instance_processes(instance_alias, stop_sent_unix_ms)
    }

    /// #503 EMU-UNSTOP: the end of the instance's one own emulator process, driven on the
    /// provider directly: no session is opened or touched. `None` when the provider has none to
    /// read.
    pub fn end_instance_process(
        &self,
        instance_alias: &str,
        stop_sent_unix_ms: u64,
    ) -> Option<actingcommand_device::InstanceProcessEnd> {
        self.provider
            .end_instance_process(instance_alias, stop_sent_unix_ms)
    }

    /// Rebinds the provider's endpoint after emulator control. A retained session would keep
    /// the previous endpoint identity, so one still open here is an invariant violation: the
    /// host closes the instance's session before every control action. Sessions outlive lease
    /// ends (Workflow #191 H); this check stays the backstop against a kept session.
    pub fn rebind_discovered_endpoint(
        &self,
        instance_alias: &str,
        adb_port: Option<u16>,
    ) -> ExecutionKernelResult<()> {
        let resolved = self.resolve(instance_alias)?;
        if self.has_session(resolved.instance_id())? {
            return Err(ExecutionKernelError::fatal(
                ExecutionKernelCode::ExecutionEndpointRebindSessionOpen.code(),
            ));
        }
        self.provider
            .rebind_discovered_endpoint(instance_alias, adb_port)
            .map_err(|error| {
                ExecutionKernelError::device(
                    ExecutionKernelCode::ExecutionEndpointRebindFailed.code(),
                    &error,
                )
            })
    }

    /// #402 HS-2 (design HS-M §3.2 step 3.3; register §1.270): switches the instance's touch and
    /// capture backends in the provider's registration. A session still open would keep the
    /// previous backends (and `resolve` would no longer match it), so one open here is refused,
    /// as at a rebind (`execution_endpoint_rebind_session_open`): the host closes the instance's
    /// session first, under its admission guard. A provider's refusal is
    /// `execution_endpoint_rebind_failed`, the device error behind it. Returns the provider's
    /// Nemu application index of a Nemu touch.
    pub fn switch_instance_backends(
        &self,
        instance_alias: &str,
        touch: actingcommand_device::TouchBackendChoice,
        capture: actingcommand_device::CaptureBackendChoice,
    ) -> ExecutionKernelResult<Option<u32>> {
        let resolved = self.resolve(instance_alias)?;
        if self.has_session(resolved.instance_id())? {
            return Err(ExecutionKernelError::fatal(
                ExecutionKernelCode::ExecutionEndpointRebindSessionOpen.code(),
            ));
        }
        self.provider
            .switch_instance_backends(instance_alias, touch, capture)
            .map_err(|error| {
                ExecutionKernelError::device(
                    ExecutionKernelCode::ExecutionEndpointRebindFailed.code(),
                    &error,
                )
            })
    }

    /// #402 HS-3 (register §1.271): the Nemu application index the provider resolved when the
    /// instance's paired session last opened, the configuration naming none; read on the
    /// provider directly, from memory.
    pub fn resolved_nemu_app_index(&self, instance_alias: &str) -> Option<u32> {
        self.provider.resolved_nemu_app_index(instance_alias)
    }

    /// Workflow #437 MAPP-2a: the application the provider's registration assigns the instance,
    /// read on the provider directly, from memory; no device is queried.
    pub fn assigned_application_id(&self, instance_alias: &str) -> Option<String> {
        self.provider.assigned_application_id(instance_alias)
    }

    /// Workflow #515 T3: the Android user of the application the provider's registration assigns
    /// the instance, when it is an Android handset; read on the provider directly, from memory.
    pub fn assigned_android_user(&self, instance_alias: &str) -> Option<u32> {
        self.provider.assigned_android_user(instance_alias)
    }

    /// Workflow #515 ACIPB-WIRE fix round 1: the idle time the hello of the instance's last ACIPB
    /// touch open gave; read on the provider directly, from memory.
    pub fn acipb_idle_timeout(&self, instance_alias: &str) -> Option<std::time::Duration> {
        self.provider.acipb_idle_timeout(instance_alias)
    }

    /// Since 0.12.206: how much of its command's time the instance's Nemu input keeps for the final
    /// lift; read on the provider directly, from memory.
    pub fn nemu_lift_reserve(&self, instance_alias: &str) -> Option<std::time::Duration> {
        self.provider.nemu_lift_reserve(instance_alias)
    }

    pub fn observe_monitor(
        &self,
        instance_alias: &str,
        expected_page: &str,
        frame: &Frame,
    ) -> ExecutionKernelResult<MonitorObservation> {
        let observation = self
            .provider
            .observe_monitor(instance_alias, expected_page, frame)?;
        observation.validate().map_err(|_| {
            ExecutionKernelError::fatal(ExecutionKernelCode::MonitorObservationInvalid.code())
        })?;
        if observation.expected_page() != expected_page {
            return Err(ExecutionKernelError::fatal(
                ExecutionKernelCode::MonitorObservationInvalid.code(),
            ));
        }
        Ok(observation)
    }

    /// Prepares only an already registered session. The Host holds its instance admission
    /// guard across this ResourceClose phase and the following Business application step.
    pub fn prepare_application_resources(
        &self,
        instance_id: InstanceId,
        authority: DeviceCloseAuthority,
        input_check: Option<Arc<dyn InputOperationCheck>>,
    ) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
        let session = {
            let state = self.lock_state()?;
            if state.closed {
                return Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionKernelClosed.code(),
                ));
            }
            if state.closing.contains(&instance_id) {
                return Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionCloseInProgress.code(),
                ));
            }
            if let Some(Err(error)) = state.instance_closes.get(&instance_id)
                && error.resource_quiescence()
                    == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
            {
                return Err(error.clone());
            }
            state.sessions.get(&instance_id).cloned()
        };
        match session {
            Some(session) => session
                .prepare_application_resources(authority, input_check)
                .map_err(|error| error.with_instance_id(instance_id)),
            None => Ok(ExecutionResourceCloseOutcome::confirmed(0)),
        }
    }

    pub fn control_application_retained_with_registration_guard<G>(
        &self,
        instance_alias: &str,
        action: ApplicationLifecycleAction,
        step: Arc<FencedWrite>,
        registration_guard: G,
    ) -> ExecutionKernelResult<()> {
        let session = self.session(instance_alias)?;
        drop(registration_guard);
        session
            .control_application_retained(action, step)
            .map_err(|error| error.with_instance_id(session.resolved().instance_id()))
    }

    pub fn close(&self) -> ExecutionKernelResult<()> {
        // The console's live view, S6: the host closed the streams of the views before and said
        // what was left of them, and nothing is tried again here; a host that did not has them
        // closed now. A stream of the views never makes the kernel's own close fail or its owner's
        // resources unconfirmed.
        self.display_streams.close_unless_closed();
        let mut state = self.lock_state()?;
        if let Some(result) = &state.close_result {
            return result.clone();
        }
        let sessions = {
            state.closed = true;
            std::mem::take(&mut state.sessions)
        };
        let mut failure = None;
        let mut closed_sessions = Vec::new();
        for (instance, result) in &state.instance_closes {
            if let Err(error) = result
                && error.resource_quiescence()
                    == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
            {
                closed_sessions.push((*instance, error.clone()));
                failure = Some(match failure {
                    None => error.clone(),
                    Some(primary) => ExecutionKernelError::merge(primary, error.clone()),
                });
            }
        }
        // Workflow #191 H: a close still running outside the state lock has not confirmed its
        // resources; this kernel close cannot wait for it and reports it unconfirmed.
        for instance in &state.closing {
            let error = close_in_progress_error(*instance);
            closed_sessions.push((*instance, error.clone()));
            failure = Some(match failure {
                None => error,
                Some(primary) => ExecutionKernelError::merge(primary, error),
            });
        }
        for (instance_id, session) in sessions {
            if let Err(error) = session.close_with_authority(DeviceCloseAuthority::LocalOnly) {
                closed_sessions.push((instance_id, error.clone()));
                failure = Some(match failure {
                    Some(primary) => ExecutionKernelError::merge(primary, error),
                    None => error,
                });
            }
        }
        let result = failure.map_or(Ok(()), |error| {
            Err(error.with_closed_sessions(closed_sessions))
        });
        state.close_result = Some(result.clone());
        result
    }

    pub fn close_instance(
        &self,
        instance_id: InstanceId,
        authority: DeviceCloseAuthority,
    ) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
        self.close_instance_with_input_check(instance_id, authority, None)
    }

    /// Workflow #191 H: the session is closed outside the registry lock, so a close of one
    /// instance never blocks another instance's capture. The host closes an instance only under
    /// its admission guard with a resource-close step, and its writes hold a business step, so no
    /// operation of that instance can start meanwhile; the `closing` mark refuses one at once
    /// (`execution_session_close_in_progress`) instead of waiting.
    pub fn close_instance_with_input_check(
        &self,
        instance_id: InstanceId,
        authority: DeviceCloseAuthority,
        input_check: Option<Arc<dyn InputOperationCheck>>,
    ) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
        let session = {
            let mut state = self.lock_state()?;
            if state.closed {
                return Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionKernelClosed.code(),
                ));
            }
            if state.closing.contains(&instance_id) {
                return Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionCloseInProgress.code(),
                ));
            }
            if let Some(result) = state.instance_closes.get(&instance_id) {
                return result.clone();
            }
            let Some(session) = state.sessions.remove(&instance_id) else {
                return Ok(ExecutionResourceCloseOutcome::confirmed(0));
            };
            state.closing.insert(instance_id);
            session
        };
        let result = session
            .close_with_input_check(authority, input_check)
            .map_err(|error| error.with_instance_id(instance_id));
        let mut state = self.lock_state()?;
        state.closing.remove(&instance_id);
        state.instance_closes.insert(instance_id, result.clone());
        result
    }

    /// A session being closed still counts as open until its close result is recorded.
    pub fn has_session(&self, instance_id: InstanceId) -> ExecutionKernelResult<bool> {
        let state = self.lock_state()?;
        Ok(state.sessions.contains_key(&instance_id) || state.closing.contains(&instance_id))
    }

    /// Workflow #191 H: whether the instance's session must be closed rather than kept at a
    /// lease end: a close is in progress, an unconfirmed close is retained, or the session's
    /// worker has stopped or retained its resources after a failure.
    pub fn session_needs_close(&self, instance_id: InstanceId) -> ExecutionKernelResult<bool> {
        let state = self.lock_state()?;
        Ok(state.closing.contains(&instance_id)
            || state
                .instance_closes
                .get(&instance_id)
                .is_some_and(|result| {
                    result.as_ref().is_err_and(|error| {
                        error.resource_quiescence()
                            == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
                    })
                })
            || state
                .sessions
                .get(&instance_id)
                .is_some_and(|session| session.needs_close()))
    }

    /// Workflow #191 H: a kept session forgets its pending and committed input frames at a lease
    /// end, so the next holder starts from its own capture, as after a close. No session is
    /// opened for it.
    pub fn forget_input_frames(&self, instance_id: InstanceId) -> ExecutionKernelResult<()> {
        let session = self.lock_state()?.sessions.get(&instance_id).cloned();
        let Some(session) = session else {
            return Ok(());
        };
        session
            .forget_input_frames()
            .map_err(|error| error.with_instance_id(instance_id))
    }

    pub fn owned_instance_ids(&self) -> ExecutionKernelResult<Vec<InstanceId>> {
        let state = self.lock_state()?;
        let mut instances = state.sessions.keys().copied().collect::<BTreeSet<_>>();
        instances.extend(state.closing.iter().copied());
        instances.extend(
            state
                .instance_closes
                .iter()
                .filter_map(|(instance, result)| {
                    result
                        .as_ref()
                        .is_err_and(|error| {
                            error.resource_quiescence()
                                == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
                        })
                        .then_some(*instance)
                }),
        );
        Ok(instances.into_iter().collect())
    }

    pub fn has_owned_resources(&self, instance_id: InstanceId) -> ExecutionKernelResult<bool> {
        let state = self.lock_state()?;
        Ok(state.sessions.contains_key(&instance_id)
            || state.closing.contains(&instance_id)
            || state
                .instance_closes
                .get(&instance_id)
                .is_some_and(|result| {
                    result.as_ref().is_err_and(|error| {
                        error.resource_quiescence()
                            == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
                    })
                }))
    }

    /// Host has retired permitted resources. Remaining sessions must retain their owners.
    pub fn close_after_resource_retirement(&self) -> ExecutionKernelResult<()> {
        {
            let mut state = self.lock_state()?;
            if let Some(result) = &state.close_result {
                return result.clone();
            }
            state.closed = true;
            for (instance, session) in std::mem::take(&mut state.sessions) {
                let error = ExecutionKernelError::device(
                    ExecutionKernelCode::ExecutionResourceCloseIncomplete.code(),
                    &actingcommand_device::DeviceError::fatal(
                        "execution session retained because resource-close authority or completion was not established",
                    ).with_resource_close_cause(
                        actingcommand_device::DeviceResourceKind::InProcessWorker,
                        actingcommand_device::DeviceResourceClosePhase::Close,
                        "execution_kernel", None, None,
                        actingcommand_device::DeviceResourceQuiescence::Unconfirmed, 1,
                    ),
                ).with_instance_id(instance);
                std::mem::forget(session);
                state.instance_closes.entry(instance).or_insert(Err(error));
            }
        }
        self.close()
    }

    pub fn has_sessions(&self) -> ExecutionKernelResult<bool> {
        let state = self.lock_state()?;
        Ok(!state.sessions.is_empty()
            || !state.closing.is_empty()
            || state.instance_closes.values().any(|result| {
                result.as_ref().is_err_and(|error| {
                    error.resource_quiescence()
                        == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
                })
            }))
    }

    /// Workflow #403: forgets the retained unconfirmed close of one instance once the host has
    /// fenced that instance. The host then keeps the instance out of use until a preparation's
    /// self-check proves its resources closed, and that preparation opens a fresh session.
    /// Returns whether an unconfirmed close was retained.
    pub fn forget_unconfirmed_instance_close(
        &self,
        instance_id: InstanceId,
    ) -> ExecutionKernelResult<bool> {
        let mut state = self.lock_state()?;
        let unconfirmed = state
            .instance_closes
            .get(&instance_id)
            .is_some_and(|result| {
                result.as_ref().is_err_and(|error| {
                    error.resource_quiescence()
                        == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
                })
            });
        if unconfirmed {
            state.instance_closes.remove(&instance_id);
        }
        Ok(unconfirmed)
    }

    /// Reads the retained close outcome without attempting resource retirement again.
    pub fn unconfirmed_instance_close_error(
        &self,
        instance_id: InstanceId,
    ) -> ExecutionKernelResult<Option<ExecutionKernelError>> {
        Ok(self
            .lock_state()?
            .instance_closes
            .get(&instance_id)
            .and_then(|result| result.as_ref().err())
            .filter(|error| {
                error.resource_quiescence()
                    == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
            })
            .cloned())
    }

    fn session(&self, instance_alias: &str) -> ExecutionKernelResult<Arc<ExecutionSession>> {
        let resolved = self.resolve(instance_alias)?;
        let mut state = self.lock_state()?;
        if state.closed {
            return Err(ExecutionKernelError::fatal(
                ExecutionKernelCode::ExecutionKernelClosed.code(),
            ));
        }
        // Workflow #191 H: never wait for a close in progress (its caller may hold the journal
        // lock the close's input check needs); that instance admits no operation meanwhile.
        if state.closing.contains(&resolved.instance_id()) {
            return Err(ExecutionKernelError::fatal(
                ExecutionKernelCode::ExecutionSessionCloseInProgress.code(),
            ));
        }
        if let Some(session) = state.sessions.get(&resolved.instance_id()) {
            if session.resolved() != &resolved {
                return Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionInstanceIdentityMismatch.code(),
                ));
            }
            return Ok(Arc::clone(session));
        }
        if let Some(Err(error)) = state.instance_closes.get(&resolved.instance_id())
            && error.resource_quiescence()
                == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
        {
            return Err(error.clone());
        }
        state.instance_closes.remove(&resolved.instance_id());
        let generation = state.session_generation.checked_add(1).ok_or_else(|| {
            ExecutionKernelError::fatal(
                ExecutionKernelCode::ExecutionSessionGenerationExhausted.code(),
            )
        })?;
        state.session_generation = generation;
        let session = Arc::new(ExecutionSession::start(
            Arc::clone(&self.provider),
            instance_alias.to_string(),
            resolved.clone(),
            generation,
            self.frame_taps.point(instance_alias),
        )?);
        state
            .sessions
            .insert(resolved.instance_id(), Arc::clone(&session));
        Ok(session)
    }

    fn finish_session_operation<T>(
        &self,
        session: &Arc<ExecutionSession>,
        result: ExecutionKernelResult<T>,
    ) -> ExecutionKernelResult<T> {
        let error = match result {
            Ok(value) => return Ok(value),
            Err(error) => error.with_instance_id(session.resolved().instance_id()),
        };
        // Workflow #479 F-3a: a picture its backend refused as no frame keeps the session, whose
        // backend stays open holding nothing; fix round 1: only when nothing of the failure is
        // unconfirmed, else it is an unconfirmed resource like any other.
        if error.frame_refused_holding_nothing() {
            return Err(error);
        }
        if error.resource_quiescence()
            == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
        {
            self.lock_state()?
                .instance_closes
                .insert(session.resolved().instance_id(), Err(error.clone()));
        }
        match self.retire_failed_session(session) {
            Ok(()) => Err(error),
            Err(cleanup) => Err(ExecutionKernelError::merge_retirement(error, cleanup)),
        }
    }

    fn retire_failed_session(
        &self,
        failed_session: &Arc<ExecutionSession>,
    ) -> ExecutionKernelResult<()> {
        let instance_id = failed_session.resolved().instance_id();
        let mut state = self.lock_state()?;
        let is_current = state
            .sessions
            .get(&instance_id)
            .is_some_and(|session| Arc::ptr_eq(session, failed_session));
        if is_current {
            state.sessions.remove(&instance_id);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn session_for_test(
        &self,
        instance_alias: &str,
    ) -> ExecutionKernelResult<Arc<ExecutionSession>> {
        self.session(instance_alias)
    }

    #[cfg(test)]
    pub(crate) fn retire_failed_session_for_test(
        &self,
        failed_session: &Arc<ExecutionSession>,
    ) -> ExecutionKernelResult<()> {
        self.retire_failed_session(failed_session)
    }

    #[cfg(test)]
    pub(crate) fn finish_failed_session_for_test(
        &self,
        failed_session: &Arc<ExecutionSession>,
        primary: ExecutionKernelError,
    ) -> ExecutionKernelResult<()> {
        self.finish_session_operation(failed_session, Err(primary))
    }

    #[cfg(test)]
    pub(crate) fn poison_state_for_test(&self) {
        let _state = self.state.lock().expect("kernel state");
        panic!("poison kernel state");
    }

    #[cfg(test)]
    pub(crate) fn clear_state_poison_for_test(&self) {
        self.state.clear_poison();
    }

    fn lock_state(&self) -> ExecutionKernelResult<MutexGuard<'_, KernelState>> {
        self.state.lock().map_err(|_| {
            ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionKernelStatePoisoned.code())
        })
    }
}

/// Workflow #191 H: the unconfirmed result of an instance close still in progress when the
/// kernel closes, shaped like a retained session's `execution_resource_close_incomplete`.
fn close_in_progress_error(instance: InstanceId) -> ExecutionKernelError {
    ExecutionKernelError::device(
        ExecutionKernelCode::ExecutionSessionCloseInProgress.code(),
        &actingcommand_device::DeviceError::fatal(
            "execution session close was still in progress when the kernel closed",
        )
        .with_resource_close_cause(
            actingcommand_device::DeviceResourceKind::InProcessWorker,
            actingcommand_device::DeviceResourceClosePhase::Close,
            "execution_kernel",
            None,
            None,
            actingcommand_device::DeviceResourceQuiescence::Unconfirmed,
            1,
        ),
    )
    .with_instance_id(instance)
}

impl Drop for ExecutionKernel {
    fn drop(&mut self) {
        if thread::panicking() {
            return;
        }
        if self
            .state
            .get_mut()
            .is_ok_and(|state| state.close_result.is_some())
        {
            return;
        }
        if let Err(error) = self.close() {
            panic!("{error}");
        }
    }
}
