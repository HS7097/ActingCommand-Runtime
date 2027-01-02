// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::ExecutionKernelCode;
use crate::frame_tap::StreamHandOver;
use crate::{
    ExecutionBackendProvider, ExecutionKernelError, ExecutionKernelResult, FrameTapPoint,
    ResolvedExecutionInstance,
};
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    ApplicationLifecycleAction, CaptureGeometryObservation, CaptureGeometryUnknownReason,
    FencedWrite, FrameId, InputAction, InputFrameReference, ResourceDisposition,
    ResourceDispositionScope, ResourceQuiescence, RunId,
};
use actingcommand_device::{
    CaptureBackend, DeviceCloseAuthority, DeviceError, DeviceResourceClosePhase,
    DeviceResourceKind, DeviceResourceQuiescence, DeviceResult, DragWithPauseAndBrakeAction, Frame,
    InputBackend, InputExecutionContext, InputOperationCheck, InputScreen, InputScreenState,
    NemuFrameGeometry, NemuInputSupport, NemuSessionBackends, PathDragAction,
    PreparedSegmentedSwipePlan, SegmentedSwipeAction, prepare_drag_with_pause_and_brake,
    prepare_path_drag, prepare_segmented_swipe, screen_press_unsupported,
    segmented_swipe_capability_error,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

// Workflow #463 KB-1 fix round 1: a key on its step's frame reaches the input as one.
#[cfg(test)]
mod gate_463_kb1;
// Workflow #515 S2a: every capture after an input is bounded by it; a backend's own opens stay.
#[cfg(test)]
mod gate_515_s2a;
// Since 0.12.206: the input backend opened alone and its screen read, and a press on that screen.
#[cfg(test)]
mod gate_screen_press;

const SESSION_CHANNEL_CAPACITY: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputFrameContext {
    reference: InputFrameReference,
    geometry: Option<Arc<NemuFrameGeometry>>,
    /// Workflow #515 ACIPB-WIRE: the screen's rotation its producer read with the frame (an ACIPB
    /// frame's header), `None` when it read none.
    rotation: Option<actingcommand_contract::CaptureRotation>,
}

impl InputFrameContext {
    /// Workflow #515 ACIPB-WIRE: the frame's shape an input that rests on it is handed
    /// (`InputBackend::rest_on`): its size and the rotation its producer read.
    pub(crate) const fn shape(&self) -> actingcommand_device::InputFrameShape {
        actingcommand_device::InputFrameShape {
            width: self.reference.width,
            height: self.reference.height,
            rotation: self.rotation,
        }
    }

    pub(crate) fn same_geometry(&self, other: &Self) -> bool {
        self.reference.width == other.reference.width
            && self.reference.height == other.reference.height
            && self.geometry == other.geometry
    }

    pub const fn reference(&self) -> InputFrameReference {
        self.reference
    }

    /// REPLAY-BIND (`contracts/selection-graph.md`, "Offline"): the context of the frame
    /// `reference` an offline run of this crate (the dry run and the whole replay, which have no
    /// session and write no ledger) captured and bound itself, with no Nemu geometry. Only those
    /// adapters make one; outside this crate a context comes from a session's committed frame
    /// alone.
    pub(crate) fn offline(reference: InputFrameReference) -> Self {
        Self {
            reference,
            geometry: None,
            rotation: None,
        }
    }

    /// Tests (HS-4): the context of a committed frame `reference` with no Nemu geometry, as a
    /// host's runtime hands a run for a frame it committed.
    #[cfg(test)]
    pub(crate) fn for_test(reference: InputFrameReference) -> Self {
        Self::offline(reference)
    }

    fn captured(frame_id: FrameId, frame: &Frame) -> Self {
        Self {
            reference: InputFrameReference {
                frame_id,
                width: frame.width,
                height: frame.height,
            },
            geometry: frame
                .selection
                .as_ref()
                .and_then(|selection| selection.nemu_frame.clone()),
            rotation: match &frame.geometry {
                CaptureGeometryObservation::Observed(geometry) => match geometry.rotation {
                    actingcommand_contract::CaptureRotationObservation::Observed {
                        rotation,
                        ..
                    } => Some(rotation),
                    actingcommand_contract::CaptureRotationObservation::NotProvidedBySource => None,
                },
                CaptureGeometryObservation::Unknown(_)
                | CaptureGeometryObservation::NotApplicable(_) => None,
            },
        }
    }
}

/// #411 A49: whose input frame a capture makes. The instance's lease holder and its keyless
/// observers keep their pending and committed frames apart on the session, so an observer's
/// capture never replaces or invalidates the frame a run in flight decided on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOwner {
    /// The instance's lease holder (a run, a Lab operation): its capture drops every input frame
    /// of the session, as every capture did before.
    Lease,
    /// A keyless observer (a read-only observe, a monitor probe): its capture drops and replaces
    /// only the observers' frame.
    Observer,
}

/// A control refresh is a lease capture handed only to its requester, after commit. In
/// particular it must not enter the device-wide tap before the host has admitted the frame.
#[derive(Clone, Copy)]
pub enum CaptureDelivery {
    Shared(FrameOwner),
    Control,
}

/// What the ledger names a capture's frame by: the frame's identity, by which it becomes its owner's
/// pending input frame, and (since 0.12.198, the console's live view) the run that takes it. A run's
/// capture gives both; a capture of no run (a Lab operation's, a read-only observe's) the frame's
/// alone; a monitor probe's, which makes no input frame, neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaptureLinks {
    pub frame_id: Option<FrameId>,
    pub run_id: Option<RunId>,
}

impl From<Option<FrameId>> for CaptureLinks {
    fn from(frame_id: Option<FrameId>) -> Self {
        Self {
            frame_id,
            run_id: None,
        }
    }
}

/// One owner's input frames: the frame it captured last, and the one the Host committed.
#[derive(Default)]
struct OwnedInputFrames {
    pending: Option<InputFrameContext>,
    committed: Option<InputFrameContext>,
}

/// #411 A49: the session's input frames, the lease holder's apart from the observers'.
#[derive(Default)]
struct InputFrames {
    lease: OwnedInputFrames,
    observer: OwnedInputFrames,
}

impl InputFrames {
    fn owned(&mut self, owner: FrameOwner) -> &mut OwnedInputFrames {
        match owner {
            FrameOwner::Lease => &mut self.lease,
            FrameOwner::Observer => &mut self.observer,
        }
    }

    /// A capture of `owner` starts: the lease holder's drops every frame, an observer's only the
    /// observers'.
    fn capture_started(&mut self, owner: FrameOwner) {
        match owner {
            FrameOwner::Lease => *self = Self::default(),
            FrameOwner::Observer => self.observer = OwnedInputFrames::default(),
        }
    }

    /// The committed frame `reference` names, whichever owner committed it.
    fn committed(&self, reference: InputFrameReference) -> Option<&InputFrameContext> {
        [&self.lease.committed, &self.observer.committed]
            .into_iter()
            .flatten()
            .find(|frame| frame.reference == reference)
    }
}

#[derive(Debug, PartialEq)]
pub struct ObservedFrame {
    pub frame: Frame,
    /// Capture request data; the committed context is obtained after CaptureCompleted.
    pub input_reference: Option<InputFrameReference>,
}

impl From<Frame> for ObservedFrame {
    fn from(frame: Frame) -> Self {
        Self {
            frame,
            input_reference: None,
        }
    }
}

impl std::ops::Deref for ObservedFrame {
    type Target = Frame;
    fn deref(&self) -> &Frame {
        &self.frame
    }
}

enum SessionBackends {
    Pending,
    /// A completed close attempt still owns its failure, including unconfirmed native
    /// resources. The original owner's Close consumes this result without retrying it.
    CloseFailed(Box<ExecutionKernelError>),
    Independent {
        input: Option<Box<dyn InputBackend>>,
        capture: Option<Box<dyn CaptureBackend>>,
    },
    Nemu(NemuSessionBackends),
}

impl SessionBackends {
    fn take(&mut self) -> Self {
        std::mem::replace(self, Self::Pending)
    }

    /// The capture backend open now, if any.
    fn capture(&self) -> Option<&dyn CaptureBackend> {
        match self {
            Self::Independent {
                capture: Some(capture),
                ..
            } => Some(capture.as_ref()),
            Self::Nemu(pair) => Some(pair.capture.as_ref()),
            Self::Pending | Self::CloseFailed(_) | Self::Independent { capture: None, .. } => None,
        }
    }

    fn prepare(
        &mut self,
        provider: &dyn ExecutionBackendProvider,
        alias: &str,
        memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> ExecutionKernelResult<Vec<actingcommand_device::BackendOpenObservation>> {
        if let Self::CloseFailed(error) = self {
            return Err(error.as_ref().clone());
        }
        if matches!(self, Self::Pending) {
            let mut observations = Vec::new();
            *self = match provider.open_nemu_session(alias, memory).map_err(|error| {
                observed_open_error(
                    DeviceSelfCheckFailure::PairedBackendOpenFailed.code(),
                    actingcommand_contract::BackendOpenEntry::NemuPair,
                    error,
                )
            })? {
                Some(pair) => {
                    observations.push(pair.observation);
                    Self::Nemu(pair.backend)
                }
                None => Self::Independent {
                    input: None,
                    capture: None,
                },
            };
            return Ok(observations);
        }
        Ok(Vec::new())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionInputOutcome {
    /// The successful synchronous action call only, before outcome metadata is collected.
    pub touch_response_us: Option<u64>,
    pub backend_open_observations: Vec<actingcommand_device::BackendOpenObservation>,
    pub selection: Option<actingcommand_device::InputSelectionContext>,
    pub recovery: Option<actingcommand_contract::AdbTargetRecovery>,
}

/// Since 0.12.206: the screen an instance's input backend read
/// (`ExecutionKernel::read_input_screen`), and the opens it took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputScreenRead {
    pub screen: InputScreenState,
    /// Empty when the session held its input backend already and the backend opened nothing again
    /// for the read (an ACIPB touch past its session's idle limit does).
    pub backend_open_observations: Vec<actingcommand_device::BackendOpenObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedInputAction {
    Direct(InputAction),
    SegmentedSwipe(PreparedSegmentedSwipePlan),
}

impl PreparedInputAction {
    pub fn segmented_swipe_plan(&self) -> Option<&PreparedSegmentedSwipePlan> {
        match self {
            Self::Direct(_) => None,
            Self::SegmentedSwipe(plan) => Some(plan),
        }
    }
}

impl TryFrom<InputAction> for PreparedInputAction {
    type Error = ExecutionKernelError;

    fn try_from(action: InputAction) -> Result<Self, Self::Error> {
        // Workflow #308 SEL-L3b (register §1.58): the drag with a pause and a brake is prepared
        // as a segmented plan too, which every backend that performs segmented swipes performs.
        if let InputAction::SingleTouchDragWithPauseAndBrakeV1 {
            x1,
            y1,
            x2,
            y2,
            drag_duration_ms,
            pause_ms,
            x3,
            y3,
            brake_duration_ms,
        } = action
        {
            let plan = prepare_drag_with_pause_and_brake(DragWithPauseAndBrakeAction {
                points: [(x1, y1), (x2, y2), (x3, y3)],
                drag_duration_ms,
                pause_ms,
                brake_duration_ms,
            })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::InputPlanPreparationFailed.code())
            })?;
            return Ok(Self::SegmentedSwipe(plan));
        }
        // Workflow #406 T3 (register §1.18 H1): the path drag is a segmented plan too: the press
        // at its first point, each segment over its duration, the corner hold at every inner
        // point and the release at its last point, performed by every backend that performs
        // segmented swipes.
        if let InputAction::SingleTouchPathDragV1 {
            points,
            segment_duration_ms,
            corner_hold_ms,
            ..
        } = action
        {
            let plan = prepare_path_drag(PathDragAction {
                points: points.iter().map(|point| (point.x, point.y)).collect(),
                segment_duration_ms,
                corner_hold_ms,
            })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::InputPlanPreparationFailed.code())
            })?;
            return Ok(Self::SegmentedSwipe(plan));
        }
        let InputAction::SingleTouchDragWithVerticalBrakeV1 {
            x1,
            y1,
            x2,
            y2,
            x3,
            y3,
            horizontal_duration_ms,
            corner_hold_ms,
            brake_distance_px,
            brake_duration_ms,
            slope_in,
            slope_out,
        } = action
        else {
            return Ok(Self::Direct(action));
        };
        // Workflow #387 D1c-F: every producer refuses an invalid segmented swipe under its own
        // code before it gets here (a pack at admission, a request by its contract check), so a
        // plan that cannot be prepared is a Runtime-internal defect of this one action. No device
        // work has happened: the error carries no device severity and no resource disposition.
        let plan = prepare_segmented_swipe(SegmentedSwipeAction {
            points: [(x1, y1), (x2, y2), (x3, y3)],
            horizontal_duration_ms,
            corner_hold_ms,
            brake_distance_px,
            brake_duration_ms,
            slope_in,
            slope_out,
        })
        .map_err(|_| {
            ExecutionKernelError::fatal(ExecutionKernelCode::InputPlanPreparationFailed.code())
        })?;
        Ok(Self::SegmentedSwipe(plan))
    }
}

pub(crate) enum InputChecks {
    Native(Option<Arc<dyn InputOperationCheck>>),
    Window(Arc<dyn InputOperationCheck>),
    /// Since 0.12.206: a window's press on the screen it names, with no frame behind it.
    Screen(Arc<dyn InputOperationCheck>, InputScreen),
}

enum SessionCommand {
    Input {
        action: PreparedInputAction,
        frame: Option<InputFrameReference>,
        check: InputChecks,
        step: Arc<FencedWrite>,
        response: SyncSender<ExecutionKernelResult<ExecutionInputOutcome>>,
    },
    Capture {
        /// What the ledger names the frame by, when anything does.
        links: CaptureLinks,
        delivery: CaptureDelivery,
        memory: Option<actingcommand_device::FrameMemoryBudget>,
        /// #398 R1 §5.2 (RD-3i): the floor the caller asks the captured frame to meet. Workflow
        /// #515 S2a: the worker raises it to the session's last input ([`floor_after_input`]), so
        /// a caller that names none is bounded too.
        floor: Option<actingcommand_device::CaptureFloor>,
        response: SyncSender<ExecutionKernelResult<Frame>>,
    },
    OpenBackends {
        deadline: Option<Instant>,
        memory: actingcommand_device::FrameMemoryBudget,
        response:
            SyncSender<ExecutionKernelResult<Vec<actingcommand_device::BackendOpenObservation>>>,
    },
    /// Since 0.12.206: opens the input backend alone when the session holds none (a Nemu pair
    /// opens both, its capture taking no frame) and reads its screen; nothing is pressed.
    ReadScreen {
        response: SyncSender<ExecutionKernelResult<InputScreenRead>>,
    },
    CommitFrame {
        reference: InputFrameReference,
        /// #411 A49: the owner whose capture made the frame.
        owner: FrameOwner,
        response: SyncSender<ExecutionKernelResult<InputFrameContext>>,
    },
    ResolveFrame {
        reference: InputFrameReference,
        response: SyncSender<ExecutionKernelResult<InputFrameContext>>,
    },
    /// Workflow #191 H: a lease end keeps the session and drops its input frames.
    ForgetInputFrames {
        response: SyncSender<ExecutionKernelResult<()>>,
    },
    ObserveGeometry {
        deadline: Instant,
        response: SyncSender<ExecutionKernelResult<CaptureGeometryObservation>>,
    },
    ApplicationLifecycle {
        action: ApplicationLifecycleAction,
        step: Arc<FencedWrite>,
        response: SyncSender<ExecutionKernelResult<()>>,
    },
    PrepareApplication {
        authority: DeviceCloseAuthority,
        input_check: Option<Arc<dyn InputOperationCheck>>,
        response: SyncSender<ExecutionKernelResult<ExecutionResourceCloseOutcome>>,
    },
    Close {
        authority: DeviceCloseAuthority,
        input_check: Option<Arc<dyn InputOperationCheck>>,
        response: SyncSender<ExecutionKernelResult<ExecutionResourceCloseOutcome>>,
    },
}

#[derive(Debug, Clone)]
pub struct ExecutionResourceCloseOutcome {
    resource_count: u16,
    vendor_stdio: Vec<crate::ExecutionStdioObservation>,
    pub(crate) resources: Vec<crate::error::ExecutionResourceContribution>,
}

impl PartialEq for ExecutionResourceCloseOutcome {
    fn eq(&self, other: &Self) -> bool {
        self.resource_count == other.resource_count
            && self.vendor_stdio == other.vendor_stdio
            && self.resource_dispositions() == other.resource_dispositions()
    }
}
impl Eq for ExecutionResourceCloseOutcome {}

impl ExecutionResourceCloseOutcome {
    pub(crate) fn confirmed(resource_count: u16) -> Self {
        Self {
            resource_count,
            vendor_stdio: Vec::new(),
            resources: vec![crate::error::ExecutionResourceContribution {
                occurrence: Arc::default(),
                disposition: ResourceDisposition {
                    scope: ResourceDispositionScope::SessionBackends,
                    resource_count,
                    quiescence: ResourceQuiescence::Confirmed,
                },
            }],
        }
    }

    fn from_device(outcome: actingcommand_device::DeviceResourceCloseOutcome) -> Self {
        Self {
            resource_count: outcome.resource_count(),
            resources: outcome
                .resource_contributions()
                .map(|(occurrence, quiescence, resource_count, scope)| {
                    crate::error::ExecutionResourceContribution {
                        occurrence: Arc::clone(occurrence),
                        disposition: ResourceDisposition {
                            scope: scope.unwrap_or(ResourceDispositionScope::SessionBackends),
                            resource_count,
                            quiescence: crate::error::runtime_quiescence(quiescence),
                        },
                    }
                })
                .collect(),
            vendor_stdio: outcome
                .vendor_stdio()
                .iter()
                .map(crate::ExecutionStdioObservation::from_device)
                .collect(),
        }
    }

    pub fn vendor_stdio(&self) -> &[crate::ExecutionStdioObservation] {
        &self.vendor_stdio
    }

    pub const fn quiescence(&self) -> ResourceQuiescence {
        ResourceQuiescence::Confirmed
    }

    pub const fn resource_count(&self) -> u16 {
        self.resource_count
    }

    pub fn resource_dispositions(&self) -> Option<Vec<ResourceDisposition>> {
        crate::error::resource_dispositions(&self.resources)
    }

    fn with_confirmed_failure(mut self, primary: &ExecutionKernelError) -> Self {
        crate::error::merge_resource_contributions(
            &mut self.resources,
            primary.resource_contributions(),
        );
        self.resource_count = self.resources.iter().fold(0_u16, |count, item| {
            count
                .checked_add(item.disposition.resource_count)
                .expect("execution resource count overflow")
        });
        crate::error::merge_stdio_observations(&mut self.vendor_stdio, primary.vendor_stdio());
        self
    }

    fn combine(mut self, other: Self) -> Self {
        crate::error::merge_resource_contributions(&mut self.resources, &other.resources);
        self.resource_count = self.resources.iter().fold(0_u16, |count, item| {
            count
                .checked_add(item.disposition.resource_count)
                .expect("execution resource count overflow")
        });
        crate::error::merge_stdio_observations(&mut self.vendor_stdio, &other.vendor_stdio);
        self
    }
}

struct SessionState {
    sender: Option<SyncSender<SessionCommand>>,
    join: Option<JoinHandle<ExecutionKernelResult<()>>>,
    closed: bool,
    close_result: Option<ExecutionKernelResult<ExecutionResourceCloseOutcome>>,
}

/// One daemon-owned, lazily opened input/capture session for a resolved device instance.
pub struct ExecutionSession {
    resolved: ResolvedExecutionInstance,
    state: Mutex<SessionState>,
    /// Workflow #191 H: set once the worker has stopped or holds its backends for the owner's
    /// close after a failure; such a session is closed, never kept, at a lease end.
    needs_close: Arc<AtomicBool>,
}

impl ExecutionSession {
    /// `tap` (the console's live view, S2): the tap point of `instance_alias`, which the worker
    /// hands every frame its backend gives (`FrameTapPoint::offer`).
    pub(crate) fn start(
        provider: Arc<dyn ExecutionBackendProvider>,
        instance_alias: String,
        resolved: ResolvedExecutionInstance,
        generation: u64,
        tap: Arc<FrameTapPoint>,
    ) -> ExecutionKernelResult<Self> {
        let (sender, receiver) = mpsc::sync_channel(SESSION_CHANNEL_CAPACITY);
        let needs_close = Arc::new(AtomicBool::new(false));
        let worker_needs_close = Arc::clone(&needs_close);
        let join = thread::Builder::new()
            .name("actingcommand-execution-session".to_string())
            .spawn(move || {
                let mut backends = SessionBackends::Pending;
                let result = match catch_unwind(AssertUnwindSafe(|| {
                    run_session(
                        provider,
                        instance_alias,
                        receiver,
                        &mut backends,
                        generation,
                        &worker_needs_close,
                        &tap,
                    )
                })) {
                    Ok(result) => result,
                    Err(_) => Err(close_after_failure(
                        backends.take(),
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionPanicked.code(),
                        ),
                        ResourceCloseOrder::CaptureFirst,
                        DeviceCloseAuthority::LocalOnly,
                    )),
                };
                worker_needs_close.store(true, Ordering::Release);
                result
            })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionSpawnFailed.code())
            })?;
        Ok(Self {
            resolved,
            state: Mutex::new(SessionState {
                sender: Some(sender),
                join: Some(join),
                closed: false,
                close_result: None,
            }),
            needs_close,
        })
    }

    pub const fn resolved(&self) -> &ResolvedExecutionInstance {
        &self.resolved
    }

    /// Workflow #191 H: the worker has stopped or retained its backends after a failure.
    pub(crate) fn needs_close(&self) -> bool {
        self.needs_close.load(Ordering::Acquire)
    }

    pub fn input(&self, action: InputAction, step: Arc<FencedWrite>) -> ExecutionKernelResult<()> {
        self.input_prepared(action.try_into()?, step).map(|_| ())
    }

    pub(crate) fn input_prepared(
        &self,
        action: PreparedInputAction,
        step: Arc<FencedWrite>,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        match self.input_prepared_retained(action, step) {
            Ok(selection) => Ok(selection),
            Err(primary) => {
                let error = match self.close_with_authority(DeviceCloseAuthority::LocalOnly) {
                    Ok(_) => primary,
                    Err(cleanup) => ExecutionKernelError::merge_cleanup(primary, cleanup),
                };
                let mut state =
                    self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
                finish_after_result(&mut state, Err(error))
            }
        }
    }

    pub(crate) fn input_prepared_retained(
        &self,
        action: PreparedInputAction,
        step: Arc<FencedWrite>,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        self.input_prepared_in_frame(action, None, InputChecks::Native(None), step)
    }

    pub(crate) fn input_prepared_in_frame(
        &self,
        action: PreparedInputAction,
        frame: Option<InputFrameReference>,
        check: InputChecks,
        step: Arc<FencedWrite>,
    ) -> ExecutionKernelResult<ExecutionInputOutcome> {
        let mut state =
            self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
        if let Err(closed) = ensure_open(&state) {
            return Err(match check {
                // Since 0.12.206: closed after the kernel found it there. Nothing of a window's press
                // was sent, which is told as where it was gone before.
                InputChecks::Screen(..) => missing_screen_session(),
                InputChecks::Native(_) | InputChecks::Window(_) => closed,
            });
        }
        let (response, receiver) = mpsc::sync_channel(1);
        let send_result = state
            .sender
            .as_ref()
            .ok_or_else(|| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionClosed.code())
            })?
            .send(SessionCommand::Input {
                action,
                frame,
                check,
                step,
                response,
            })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionUnavailable.code())
            });
        if let Err(error) = send_result {
            return finish_after_result(&mut state, Err(error));
        }
        match receiver.recv() {
            Ok(result) => result,
            Err(_) => finish_after_result(
                &mut state,
                Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                )),
            ),
        }
    }

    pub fn capture(&self) -> ExecutionKernelResult<Frame> {
        match self.capture_retained() {
            Ok(frame) => Ok(frame),
            // Workflow #479 F-3a: a picture its backend refused as no frame leaves the backend
            // open and holding nothing; the session stays for the next capture. Fix round 1: only
            // when nothing of the failure is unconfirmed.
            Err(primary) if primary.frame_refused_holding_nothing() => Err(primary),
            Err(primary) => Err(
                match self.close_with_authority(DeviceCloseAuthority::LocalOnly) {
                    Ok(_) => primary,
                    Err(cleanup) => ExecutionKernelError::merge_cleanup(primary, cleanup),
                },
            ),
        }
    }

    pub(crate) fn capture_retained(&self) -> ExecutionKernelResult<Frame> {
        self.capture_frame_retained(
            CaptureLinks::default(),
            CaptureDelivery::Shared(FrameOwner::Lease),
            None,
            None,
        )
    }

    pub(crate) fn capture_frame_retained(
        &self,
        links: CaptureLinks,
        delivery: CaptureDelivery,
        memory: Option<actingcommand_device::FrameMemoryBudget>,
        floor: Option<actingcommand_device::CaptureFloor>,
    ) -> ExecutionKernelResult<Frame> {
        let mut state =
            self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
        ensure_open(&state)?;
        let (response, receiver) = mpsc::sync_channel(1);
        let send_result = state
            .sender
            .as_ref()
            .ok_or_else(|| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionClosed.code())
            })?
            .send(SessionCommand::Capture {
                links,
                delivery,
                memory,
                floor,
                response,
            })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionUnavailable.code())
            });
        if let Err(error) = send_result {
            return finish_after_result(&mut state, Err(error));
        }
        match receiver.recv() {
            Ok(result) => result,
            Err(_) => finish_after_result(
                &mut state,
                Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                )),
            ),
        }
    }

    /// Workflow #191 ps2: opens every backend this session does not hold yet, now instead of at
    /// the first input or capture, through the same provider opens as the lazy paths. A held
    /// backend is reused; a Nemu pair opens once. Returns the reports of the opens it made. A
    /// failure keeps the session for the Host's close, as a retained capture failure does.
    pub(crate) fn open_backends(
        &self,
        memory: actingcommand_device::FrameMemoryBudget,
        deadline: Option<Instant>,
    ) -> ExecutionKernelResult<Vec<actingcommand_device::BackendOpenObservation>> {
        let mut state =
            self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
        ensure_open(&state)?;
        let (response, receiver) = mpsc::sync_channel(1);
        let send_result = state
            .sender
            .as_ref()
            .ok_or_else(|| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionClosed.code())
            })?
            .send(SessionCommand::OpenBackends {
                memory,
                deadline,
                response,
            })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionUnavailable.code())
            });
        if let Err(error) = send_result {
            return finish_after_result(&mut state, Err(error));
        }
        match receiver.recv() {
            Ok(result) => result,
            Err(_) => finish_after_result(
                &mut state,
                Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                )),
            ),
        }
    }

    /// Host calls this only after the original capture fact has committed; `owner` is the owner
    /// of that capture (#411 A49).
    pub(crate) fn commit_input_frame(
        &self,
        reference: InputFrameReference,
        owner: FrameOwner,
    ) -> ExecutionKernelResult<InputFrameContext> {
        self.request(|response| SessionCommand::CommitFrame {
            reference,
            owner,
            response,
        })
    }

    pub(crate) fn resolve_input_frame(
        &self,
        reference: InputFrameReference,
    ) -> ExecutionKernelResult<InputFrameContext> {
        self.request(|response| SessionCommand::ResolveFrame {
            reference,
            response,
        })
    }

    /// Since 0.12.206: the screen the session's input backend answers now, the backend opened
    /// first when the session holds none. A failure keeps the session for the Host's close, as a
    /// retained input failure does; a backend that reads no screen closes nothing.
    pub(crate) fn read_input_screen(&self) -> ExecutionKernelResult<InputScreenRead> {
        self.request(|response| SessionCommand::ReadScreen { response })
    }

    /// Workflow #191 H: drops the pending and committed input frames of a kept session.
    pub(crate) fn forget_input_frames(&self) -> ExecutionKernelResult<()> {
        let mut state =
            self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
        ensure_open(&state)?;
        let (response, receiver) = mpsc::sync_channel(1);
        let sent = state
            .sender
            .as_ref()
            .ok_or_else(|| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionClosed.code())
            })?
            .send(SessionCommand::ForgetInputFrames { response })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionUnavailable.code())
            });
        if let Err(error) = sent {
            return finish_after_result(&mut state, Err(error));
        }
        match receiver.recv() {
            Ok(result) => result,
            Err(_) => finish_after_result(
                &mut state,
                Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                )),
            ),
        }
    }

    fn request<T>(
        &self,
        command: impl FnOnce(SyncSender<ExecutionKernelResult<T>>) -> SessionCommand,
    ) -> ExecutionKernelResult<T> {
        let mut state =
            self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
        ensure_open(&state)?;
        let (response, receiver) = mpsc::sync_channel(1);
        let sent = state
            .sender
            .as_ref()
            .ok_or_else(|| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionClosed.code())
            })?
            .send(command(response))
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionUnavailable.code())
            });
        if let Err(error) = sent {
            return finish_after_result(&mut state, Err(error));
        }
        match receiver.recv() {
            Ok(result) => result,
            Err(_) => finish_after_result(
                &mut state,
                Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                )),
            ),
        }
    }

    /// Retires independent backends under the original owner's close authority while
    /// preserving this session and its generation. Paired Nemu keeps its owner.
    pub(crate) fn prepare_application_resources(
        &self,
        authority: DeviceCloseAuthority,
        input_check: Option<Arc<dyn InputOperationCheck>>,
    ) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
        let mut state =
            self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
        ensure_open(&state)?;
        let (response, receiver) = mpsc::sync_channel(1);
        let sent = state
            .sender
            .as_ref()
            .ok_or_else(|| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionClosed.code())
            })?
            .send(SessionCommand::PrepareApplication {
                authority,
                input_check,
                response,
            })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionUnavailable.code())
            });
        if let Err(error) = sent {
            return finish_after_result(&mut state, Err(error));
        }
        match receiver.recv() {
            Ok(result) => result,
            Err(_) => finish_after_result(
                &mut state,
                Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                )),
            ),
        }
    }

    pub fn control_application(
        &self,
        action: ApplicationLifecycleAction,
        step: Arc<FencedWrite>,
    ) -> ExecutionKernelResult<()> {
        match self.control_application_retained(action, step) {
            Ok(()) => Ok(()),
            Err(primary) => {
                let error = match self.close_with_authority(DeviceCloseAuthority::LocalOnly) {
                    Ok(_) => primary,
                    Err(cleanup) => ExecutionKernelError::merge_cleanup(primary, cleanup),
                };
                let mut state =
                    self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
                finish_after_result(&mut state, Err(error))
            }
        }
    }

    pub(crate) fn control_application_retained(
        &self,
        action: ApplicationLifecycleAction,
        step: Arc<FencedWrite>,
    ) -> ExecutionKernelResult<()> {
        let mut state =
            self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
        ensure_open(&state)?;
        let (response, receiver) = mpsc::sync_channel(1);
        let send_result = state
            .sender
            .as_ref()
            .ok_or_else(|| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionClosed.code())
            })?
            .send(SessionCommand::ApplicationLifecycle {
                action,
                step,
                response,
            })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionUnavailable.code())
            });
        if let Err(error) = send_result {
            return finish_after_result(&mut state, Err(error));
        }
        match receiver.recv() {
            Ok(result) => result,
            Err(_) => finish_after_result(
                &mut state,
                Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                )),
            ),
        }
    }

    pub(crate) fn observe_geometry(
        &self,
        deadline: Instant,
    ) -> ExecutionKernelResult<CaptureGeometryObservation> {
        let state = self.geometry_state(deadline)?;
        geometry_remaining(deadline)?;
        let (response, receiver) = mpsc::sync_channel(1);
        state
            .sender
            .as_ref()
            .ok_or_else(|| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionClosed.code())
            })?
            .try_send(SessionCommand::ObserveGeometry { deadline, response })
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => geometry_unavailable(
                    ExecutionKernelCode::CaptureGeometryQueueFull.code(),
                    "the existing session command queue is full",
                ),
                mpsc::TrySendError::Disconnected(_) => ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionUnavailable.code(),
                ),
            })?;
        drop(state);
        match receiver.recv_timeout(geometry_remaining(deadline)?) {
            Ok(Ok(observation)) => {
                geometry_remaining(deadline)?;
                Ok(observation)
            }
            Ok(Err(error)) => Err(error),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(geometry_unavailable(
                ExecutionKernelCode::CaptureGeometryDeadlineElapsed.code(),
                "the geometry reply did not arrive within the task deadline",
            )),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(ExecutionKernelError::fatal(
                ExecutionKernelCode::ExecutionSessionResponseLost.code(),
            )),
        }
    }

    pub(crate) fn validate_geometry_open(&self, deadline: Instant) -> ExecutionKernelResult<()> {
        self.geometry_state(deadline).map(drop)
    }

    fn geometry_state(
        &self,
        deadline: Instant,
    ) -> ExecutionKernelResult<MutexGuard<'_, SessionState>> {
        geometry_remaining(deadline)?;
        let state = self.state.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => geometry_unavailable(
                ExecutionKernelCode::CaptureGeometrySessionBusy.code(),
                "the existing session state is busy",
            ),
            TryLockError::Poisoned(_) => ExecutionKernelError::fatal(
                ExecutionKernelCode::ExecutionSessionStatePoisoned.code(),
            ),
        })?;
        if state.closed || state.sender.is_none() {
            return Err(state
                .close_result
                .as_ref()
                .and_then(|result| result.as_ref().err())
                .cloned()
                .unwrap_or_else(|| {
                    geometry_unavailable(
                        ExecutionKernelCode::CaptureGeometrySessionClosed.code(),
                        "the producing session is closed",
                    )
                }));
        }
        geometry_remaining(deadline)?;
        Ok(state)
    }

    pub fn close(&self) -> ExecutionKernelResult<()> {
        self.close_with_authority(DeviceCloseAuthority::LocalOnly)
            .map(|_| ())
    }

    pub(crate) fn close_with_authority(
        &self,
        authority: DeviceCloseAuthority,
    ) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
        self.close_with_input_check(authority, None)
    }

    pub(crate) fn close_with_input_check(
        &self,
        authority: DeviceCloseAuthority,
        input_check: Option<Arc<dyn InputOperationCheck>>,
    ) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
        let mut state =
            self.lock_state(ExecutionKernelCode::ExecutionSessionStatePoisoned.code())?;
        if let Some(result) = &state.close_result {
            return result.clone();
        }
        state.closed = true;
        let Some(sender) = state.sender.take() else {
            let result =
                join_session(&mut state).map(|()| ExecutionResourceCloseOutcome::confirmed(0));
            state.close_result = Some(result.clone());
            return result;
        };
        let (response, receiver) = mpsc::sync_channel(1);
        let send_result = sender
            .send(SessionCommand::Close {
                authority,
                input_check,
                response,
            })
            .map_err(|_| {
                ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionUnavailable.code())
            });
        drop(sender);
        let close_result = send_result.and_then(|()| {
            receiver.recv().map_err(|_| {
                ExecutionKernelError::fatal(
                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                )
            })?
        });
        let result = match (close_result, join_session(&mut state)) {
            (Ok(outcome), Ok(())) => Ok(outcome),
            (Err(error), Ok(())) => Err(error),
            (Ok(outcome), Err(error)) => {
                Err(error.with_close_outcome(&outcome).with_close_recording())
            }
            (Err(primary), Err(secondary)) => Err(ExecutionKernelError::merge(primary, secondary)),
        };
        state.close_result = Some(result.clone());
        result
    }

    fn lock_state(&self, code: Code) -> ExecutionKernelResult<MutexGuard<'_, SessionState>> {
        self.state
            .lock()
            .map_err(|_| ExecutionKernelError::fatal(code))
    }
}

impl Drop for ExecutionSession {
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

fn ensure_open(state: &SessionState) -> ExecutionKernelResult<()> {
    if state.closed || state.sender.is_none() {
        Err(ExecutionKernelError::fatal(
            ExecutionKernelCode::ExecutionSessionClosed.code(),
        ))
    } else {
        Ok(())
    }
}

pub(crate) fn geometry_unavailable(code: Code, detail: &'static str) -> ExecutionKernelError {
    ExecutionKernelError::device(code, &DeviceError::transient(detail))
}

pub(crate) fn geometry_remaining(deadline: Instant) -> ExecutionKernelResult<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| {
            geometry_unavailable(
                ExecutionKernelCode::CaptureGeometryDeadlineElapsed.code(),
                "the original task deadline has elapsed",
            )
        })
}

fn finish_after_result<T>(
    state: &mut SessionState,
    result: ExecutionKernelResult<T>,
) -> ExecutionKernelResult<T> {
    if result.is_ok() {
        return result;
    }
    state.closed = true;
    state.sender.take();
    let join = join_session(state);
    state.close_result = Some(match &join {
        Err(error) => Err(error.clone()),
        Ok(()) => match &result {
            Err(error) => Err(error.clone()),
            Ok(_) => Ok(ExecutionResourceCloseOutcome::confirmed(0)),
        },
    });
    match (result, join) {
        (Err(primary), Err(secondary)) => Err(ExecutionKernelError::merge(primary, secondary)),
        (Err(primary), Ok(())) => Err(primary),
        (Ok(value), _) => Ok(value),
    }
}

fn join_session(state: &mut SessionState) -> ExecutionKernelResult<()> {
    let Some(join) = state.join.take() else {
        return Ok(());
    };
    join.join().map_err(|_| {
        ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionSessionPanicked.code())
    })?
}

fn run_session(
    provider: Arc<dyn ExecutionBackendProvider>,
    instance_alias: String,
    receiver: Receiver<SessionCommand>,
    backends: &mut SessionBackends,
    generation: u64,
    needs_close: &AtomicBool,
    tap: &FrameTapPoint,
) -> ExecutionKernelResult<()> {
    let mut input_frames = InputFrames::default();
    // Workflow #515 S2a: when this session's last input completed, `None` before its first one.
    // It outlives the lease that sent the input and the backends it went through: a frame of
    // before the input is as old for the next lease, and a capture backend opened later meets it
    // with its first frame. A session started later begins without one for the same reason: its
    // capture backend opens after the input.
    let mut last_input: Option<Instant> = None;
    // The console's live view, S3: the stream this worker handed its tap point, withdrawn when the
    // worker ends, whichever way it ends (its drop).
    let mut stream_hand_over = StreamHandOver::new(tap);
    while let Ok(command) = receiver.recv() {
        match command {
            SessionCommand::Input {
                action,
                frame,
                check,
                step,
                response,
            } => {
                let result = execute_input(
                    provider.as_ref(),
                    &instance_alias,
                    backends,
                    action,
                    frame,
                    frame.and_then(|reference| input_frames.committed(reference)),
                    check,
                    &step,
                );
                // Workflow #515 S2a: only an input that was done bounds the captures after it. One
                // its backend refused before it sent anything changed nothing on the screen, and
                // after any other failure this worker takes no capture. The moment is the one the
                // input returned at: a frame no older than that is all the bound promises, never
                // that the frame shows what the input did ([`floor_after_input`]).
                if result.is_ok() {
                    last_input = Some(provider.session_now());
                }
                drop(step);
                let result = result
                    .map(|mut outcome| {
                        for observation in &mut outcome.backend_open_observations {
                            observation.report.session_generation = generation;
                        }
                        outcome
                    })
                    .map_err(|error| error.with_backend_session_generation(generation));
                let answer = match result {
                    Err(error) if !error.input_refused_holding_nothing() => {
                        // Workflow #191 H: marked first; the Host may end the lease on this reply.
                        needs_close.store(true, Ordering::Release);
                        if response.send(Err(error.clone())).is_err() {
                            return Err(close_after_failure(
                                backends.take(),
                                ExecutionKernelError::merge(
                                    error,
                                    ExecutionKernelError::fatal(
                                        ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                                    ),
                                ),
                                ResourceCloseOrder::InputFirst,
                                DeviceCloseAuthority::LocalOnly,
                            ));
                        }
                        return close_retained_after_failure(
                            &receiver,
                            needs_close,
                            backends,
                            error,
                            ResourceCloseOrder::InputFirst,
                        );
                    }
                    // Since 0.12.188: an input its backend refused before it sent anything, because it
                    // does not perform it, closes nothing: the session goes on, as after a success.
                    answer => answer,
                };
                if response.send(answer).is_err() {
                    return Err(close_after_failure(
                        backends.take(),
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                        ResourceCloseOrder::CaptureFirst,
                        DeviceCloseAuthority::LocalOnly,
                    ));
                }
            }
            SessionCommand::Capture {
                links,
                delivery,
                memory,
                floor,
                response,
            } => {
                let owner = match delivery {
                    CaptureDelivery::Shared(owner) => owner,
                    CaptureDelivery::Control => FrameOwner::Lease,
                };
                input_frames.capture_started(owner);
                let result = execute_capture(
                    provider.as_ref(),
                    &instance_alias,
                    backends,
                    memory.as_ref(),
                    floor_after_input(floor, last_input),
                )
                .map(|mut frame| {
                    for observation in &mut frame.backend_open_observations {
                        observation.report.session_generation = generation;
                    }
                    frame
                })
                .map_err(|error| error.with_backend_session_generation(generation));
                if let (Some(frame_id), Ok(frame)) = (links.frame_id, &result) {
                    input_frames.owned(owner).pending =
                        Some(InputFrameContext::captured(frame_id, frame));
                }
                // The console's live view, S2: the frame the backend gave, handed to the tap
                // before the answer. Without a view its size and backend are noted (three atomic
                // stores) and one flag is read; with one, it is copied into a spare frame the
                // view's writer made, never into memory allocated here. The frame, the answer and
                // every record stay as they are whatever the tap does; the time a copy takes is
                // inside the capture's own span, never inside `capture_acquire_us`.
                // S3 (the coordinator's rulings of 12-20 on S3, item 1): here alone, the worker
                // looks at its capture backend's live stream and hands the point another one when
                // it changed. A backend that keeps no stream costs one call answering none and one
                // comparison: no lock, no allocation.
                if let (CaptureDelivery::Shared(_), Ok(frame)) = (delivery, &result) {
                    tap.offer(frame, links);
                    stream_hand_over.look(backends.capture().and_then(CaptureBackend::live_stream));
                }
                match result {
                    Ok(frame) => response.send(Ok(frame)).map_err(|_| {
                        close_after_failure(
                            backends.take(),
                            ExecutionKernelError::fatal(
                                ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                            ),
                            ResourceCloseOrder::CaptureFirst,
                            DeviceCloseAuthority::LocalOnly,
                        )
                    })?,
                    // Workflow #479 F-3a (the coordinator's ruling 3 on #479 F-3): the backend
                    // refused the picture it took as no frame (an all-black picture) and stays
                    // open holding nothing, so the session goes on: nothing is marked for close
                    // or retained, and the next capture uses the same backend. Fix round 1: only
                    // when nothing of the failure is unconfirmed; one that carries the mark beside
                    // an unconfirmed resource takes the arm below, as every failed capture does.
                    Err(error) if error.frame_refused_holding_nothing() => {
                        response.send(Err(error.clone())).map_err(|_| {
                            close_after_failure(
                                backends.take(),
                                ExecutionKernelError::merge(
                                    error,
                                    ExecutionKernelError::fatal(
                                        ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                                    ),
                                ),
                                ResourceCloseOrder::CaptureFirst,
                                DeviceCloseAuthority::LocalOnly,
                            )
                        })?
                    }
                    Err(error) => {
                        // Workflow #191 H: marked first; the Host may end the lease on this reply.
                        needs_close.store(true, Ordering::Release);
                        if response.send(Err(error.clone())).is_err() {
                            return Err(close_after_failure(
                                backends.take(),
                                ExecutionKernelError::merge(
                                    error,
                                    ExecutionKernelError::fatal(
                                        ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                                    ),
                                ),
                                ResourceCloseOrder::CaptureFirst,
                                DeviceCloseAuthority::LocalOnly,
                            ));
                        }
                        return close_retained_after_failure(
                            &receiver,
                            needs_close,
                            backends,
                            error,
                            ResourceCloseOrder::CaptureFirst,
                        );
                    }
                }
            }
            SessionCommand::OpenBackends {
                memory,
                deadline,
                response,
            } => {
                let capture_opens = matches!(
                    backends,
                    SessionBackends::Pending | SessionBackends::Independent { capture: None, .. }
                );
                if capture_opens {
                    input_frames = InputFrames::default();
                }
                let result = open_backends(
                    provider.as_ref(),
                    &instance_alias,
                    backends,
                    &memory,
                    deadline,
                    floor_after_input(None, last_input),
                )
                .map(|mut observations| {
                    for observation in &mut observations {
                        observation.report.session_generation = generation;
                    }
                    observations
                })
                .map_err(|error| error.with_backend_session_generation(generation));
                match result {
                    Ok(observations) => response.send(Ok(observations)).map_err(|_| {
                        close_after_failure(
                            backends.take(),
                            ExecutionKernelError::fatal(
                                ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                            ),
                            ResourceCloseOrder::CaptureFirst,
                            DeviceCloseAuthority::LocalOnly,
                        )
                    })?,
                    Err(error) => {
                        // Workflow #191 H: marked first; the Host may end the lease on this reply.
                        needs_close.store(true, Ordering::Release);
                        if response.send(Err(error.clone())).is_err() {
                            return Err(close_after_failure(
                                backends.take(),
                                ExecutionKernelError::merge(
                                    error,
                                    ExecutionKernelError::fatal(
                                        ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                                    ),
                                ),
                                ResourceCloseOrder::CaptureFirst,
                                DeviceCloseAuthority::LocalOnly,
                            ));
                        }
                        return close_retained_after_failure(
                            &receiver,
                            needs_close,
                            backends,
                            error,
                            ResourceCloseOrder::CaptureFirst,
                        );
                    }
                }
            }
            SessionCommand::ReadScreen { response } => {
                let result = read_input_screen(provider.as_ref(), &instance_alias, backends)
                    .map(|mut read| {
                        for observation in &mut read.backend_open_observations {
                            observation.report.session_generation = generation;
                        }
                        read
                    })
                    .map_err(|error| error.with_backend_session_generation(generation));
                match result {
                    Err(error) if !error.input_refused_holding_nothing() => {
                        // Workflow #191 H: marked first; the Host may end the lease on this reply.
                        needs_close.store(true, Ordering::Release);
                        if response.send(Err(error.clone())).is_err() {
                            return Err(close_after_failure(
                                backends.take(),
                                ExecutionKernelError::merge(
                                    error,
                                    ExecutionKernelError::fatal(
                                        ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                                    ),
                                ),
                                ResourceCloseOrder::InputFirst,
                                DeviceCloseAuthority::LocalOnly,
                            ));
                        }
                        return close_retained_after_failure(
                            &receiver,
                            needs_close,
                            backends,
                            error,
                            ResourceCloseOrder::InputFirst,
                        );
                    }
                    // As after an input its backend does not perform, a backend that reads no
                    // screen closes nothing: the session goes on, as after a screen read.
                    answer => response.send(answer).map_err(|_| {
                        close_after_failure(
                            backends.take(),
                            ExecutionKernelError::fatal(
                                ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                            ),
                            ResourceCloseOrder::CaptureFirst,
                            DeviceCloseAuthority::LocalOnly,
                        )
                    })?,
                }
            }
            SessionCommand::CommitFrame {
                reference,
                owner,
                response,
            } => {
                let owned = input_frames.owned(owner);
                let result = if let Some(frame) = owned
                    .pending
                    .take()
                    .filter(|frame| frame.reference == reference)
                {
                    owned.committed = Some(frame.clone());
                    Ok(frame)
                } else {
                    owned.committed = None;
                    Err(ExecutionKernelError::fatal(
                        ExecutionKernelCode::InputFrameCaptureMismatch.code(),
                    ))
                };
                if response.send(result).is_err() {
                    return Err(close_after_failure(
                        backends.take(),
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                        ResourceCloseOrder::CaptureFirst,
                        DeviceCloseAuthority::LocalOnly,
                    ));
                }
            }
            SessionCommand::ResolveFrame {
                reference,
                response,
            } => {
                let result = input_frames.committed(reference).cloned().ok_or_else(|| {
                    ExecutionKernelError::fatal(ExecutionKernelCode::InputFrameNotCommitted.code())
                });
                if response.send(result).is_err() {
                    return Err(close_after_failure(
                        backends.take(),
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                        ResourceCloseOrder::CaptureFirst,
                        DeviceCloseAuthority::LocalOnly,
                    ));
                }
            }
            SessionCommand::ForgetInputFrames { response } => {
                input_frames = InputFrames::default();
                if response.send(Ok(())).is_err() {
                    return Err(close_after_failure(
                        backends.take(),
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                        ResourceCloseOrder::CaptureFirst,
                        DeviceCloseAuthority::LocalOnly,
                    ));
                }
            }
            SessionCommand::ObserveGeometry { deadline, response } => {
                let result = (|| {
                    geometry_remaining(deadline)?;
                    let backend = match backends {
                        SessionBackends::CloseFailed(error) => return Err(error.as_ref().clone()),
                        SessionBackends::Independent {
                            capture: Some(backend),
                            ..
                        } => backend.as_mut(),
                        SessionBackends::Nemu(pair) => pair.capture.as_mut(),
                        SessionBackends::Pending
                        | SessionBackends::Independent { capture: None, .. } => {
                            return Ok(CaptureGeometryObservation::Unknown(
                                CaptureGeometryUnknownReason::ProducerObservationAbsent,
                            ));
                        }
                    };
                    let observation = backend.observe_geometry(deadline).map_err(|error| {
                        ExecutionKernelError::device(
                            ExecutionKernelCode::CaptureGeometryReadFailed.code(),
                            &error,
                        )
                    })?;
                    geometry_remaining(deadline)?;
                    Ok(observation)
                })();
                if let Err(mpsc::SendError(result)) = response.send(result) {
                    let primary = match result {
                        // An expired caller has already returned Unavailable. A late value
                        // does not establish a successful Task check or admit cleanup.
                        Ok(_) if Instant::now() >= deadline => continue,
                        Ok(_) => ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                        Err(primary) => primary,
                    };
                    // Preserve backend errors and unexpected reply loss for the owner's Close.
                    let cleanup = close_retained_after_failure(
                        &receiver,
                        needs_close,
                        backends,
                        primary.clone(),
                        ResourceCloseOrder::CaptureFirst,
                    );
                    return Err(match cleanup {
                        Ok(()) => primary,
                        Err(cleanup) => ExecutionKernelError::merge(primary, cleanup),
                    });
                }
            }
            SessionCommand::PrepareApplication {
                authority,
                input_check,
                response,
            } => {
                input_frames = InputFrames::default();
                // This call drops every witness/check reference before the response; Host
                // must finish ResourceClose before it can issue the Business step.
                let result = prepare_application_backends(backends, authority, input_check);
                match result {
                    Ok(outcome) => {
                        if response.send(Ok(outcome)).is_err() {
                            return Err(close_after_failure(
                                backends.take(),
                                ExecutionKernelError::fatal(
                                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                                ),
                                ResourceCloseOrder::CaptureFirst,
                                DeviceCloseAuthority::LocalOnly,
                            ));
                        }
                    }
                    Err(error) => {
                        needs_close.store(true, Ordering::Release);
                        if response.send(Err(error.clone())).is_err() {
                            return Err(close_after_failure(
                                backends.take(),
                                ExecutionKernelError::merge(
                                    error,
                                    ExecutionKernelError::fatal(
                                        ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                                    ),
                                ),
                                ResourceCloseOrder::CaptureFirst,
                                DeviceCloseAuthority::LocalOnly,
                            ));
                        }
                        return close_retained_after_failure(
                            &receiver,
                            needs_close,
                            backends,
                            error,
                            ResourceCloseOrder::CaptureFirst,
                        );
                    }
                }
            }
            SessionCommand::ApplicationLifecycle {
                action,
                step,
                response,
            } => {
                input_frames = InputFrames::default();
                let invalidation = match backends {
                    SessionBackends::Nemu(pair) => {
                        pair.owner.invalidate_display().map_err(|error| {
                            ExecutionKernelError::device(
                                ExecutionKernelCode::ApplicationFrameInvalidationFailed.code(),
                                &error,
                            )
                        })
                    }
                    SessionBackends::Pending
                    | SessionBackends::Independent {
                        input: None,
                        capture: None,
                        ..
                    } => Ok(()),
                    SessionBackends::CloseFailed(error) => Err(error.as_ref().clone()),
                    SessionBackends::Independent { .. } => Err(ExecutionKernelError::fatal(
                        ExecutionKernelCode::ApplicationResourceCloseRequired.code(),
                    )),
                };
                if let Err(error) = invalidation {
                    drop(step);
                    // Workflow #191 H: marked first; the Host may end the lease on this reply.
                    needs_close.store(true, Ordering::Release);
                    if response.send(Err(error.clone())).is_err() {
                        return Err(close_after_failure(
                            backends.take(),
                            ExecutionKernelError::merge(
                                error,
                                ExecutionKernelError::fatal(
                                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                                ),
                            ),
                            ResourceCloseOrder::CaptureFirst,
                            DeviceCloseAuthority::LocalOnly,
                        ));
                    }
                    return close_retained_after_failure(
                        &receiver,
                        needs_close,
                        backends,
                        error,
                        ResourceCloseOrder::CaptureFirst,
                    );
                }
                let result = provider
                    .control_application(&step, &instance_alias, action)
                    .map_err(|error| {
                        ExecutionKernelError::device(
                            SharedCode::ApplicationBackendOperationFailed.code(),
                            &error,
                        )
                    });
                drop(step);
                if let Err(error) = result {
                    // Workflow #191 H: marked first; the Host may end the lease on this reply.
                    needs_close.store(true, Ordering::Release);
                    if response.send(Err(error.clone())).is_err() {
                        return Err(close_after_failure(
                            backends.take(),
                            ExecutionKernelError::merge(
                                error,
                                ExecutionKernelError::fatal(
                                    ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                                ),
                            ),
                            ResourceCloseOrder::CaptureFirst,
                            DeviceCloseAuthority::LocalOnly,
                        ));
                    }
                    return close_retained_after_failure(
                        &receiver,
                        needs_close,
                        backends,
                        error,
                        ResourceCloseOrder::CaptureFirst,
                    );
                }
                if response.send(Ok(())).is_err() {
                    return Err(close_after_failure(
                        backends.take(),
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                        ResourceCloseOrder::CaptureFirst,
                        DeviceCloseAuthority::LocalOnly,
                    ));
                }
            }
            SessionCommand::Close {
                authority,
                input_check,
                response,
            } => {
                let result = close_resources(
                    backends.take(),
                    authority,
                    ResourceCloseOrder::CaptureFirst,
                    input_check,
                )
                .map_err(ExecutionKernelError::with_close_recording);
                if response.send(result.clone()).is_err() {
                    return match result {
                        Ok(outcome) => Err(ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        )
                        .with_close_outcome(&outcome)
                        .with_close_recording()),
                        Err(error) => Err(ExecutionKernelError::merge(
                            error,
                            ExecutionKernelError::fatal(
                                ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                            ),
                        )),
                    };
                }
                return result.map(|_| ());
            }
        }
    }
    close_resources(
        backends.take(),
        DeviceCloseAuthority::LocalOnly,
        ResourceCloseOrder::CaptureFirst,
        None,
    )
    .map(|_| ())
}

fn close_retained_after_failure(
    receiver: &Receiver<SessionCommand>,
    needs_close: &AtomicBool,
    backends: &mut SessionBackends,
    primary: ExecutionKernelError,
    order: ResourceCloseOrder,
) -> ExecutionKernelResult<()> {
    needs_close.store(true, Ordering::Release);
    // Keep the actual backends here until the Host chooses close admission.
    let mut geometry_response_lost = false;
    loop {
        match receiver.recv() {
            Ok(SessionCommand::PrepareApplication {
                authority,
                input_check,
                response,
            }) => {
                drop(input_check);
                drop(authority);
                // An earlier failure cannot be replaced by application preparation. Keep
                // its actual backends/result until the original owner's terminal Close.
                if response.send(Err(primary.clone())).is_ok() {
                    continue;
                }
                return Err(close_after_failure(
                    backends.take(),
                    ExecutionKernelError::merge(
                        primary,
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                    ),
                    order,
                    DeviceCloseAuthority::LocalOnly,
                ));
            }
            // Workflow #191 H: handled here explicitly; the catch-all below would close the
            // backends locally and bypass the Host's fenced close.
            Ok(SessionCommand::ForgetInputFrames { response }) => {
                if response
                    .send(Err(ExecutionKernelError::device(
                        ExecutionKernelCode::ExecutionSessionClosePending.code(),
                        &DeviceError::transient(
                            "input frames are unavailable while their owner closes the session",
                        ),
                    )))
                    .is_ok()
                {
                    continue;
                }
                return Err(close_after_failure(
                    backends.take(),
                    primary,
                    order,
                    DeviceCloseAuthority::LocalOnly,
                ));
            }
            Ok(
                SessionCommand::CommitFrame { response, .. }
                | SessionCommand::ResolveFrame { response, .. },
            ) => {
                if response
                    .send(Err(ExecutionKernelError::device(
                        ExecutionKernelCode::ExecutionSessionClosePending.code(),
                        &DeviceError::transient(
                            "input frame is unavailable while its owner closes the session",
                        ),
                    )))
                    .is_ok()
                {
                    continue;
                }
                return Err(close_after_failure(
                    backends.take(),
                    primary,
                    order,
                    DeviceCloseAuthority::LocalOnly,
                ));
            }
            // Since 0.12.206: refused for the same reason, never through the catch-all below.
            Ok(SessionCommand::ReadScreen { response }) => {
                if response
                    .send(Err(ExecutionKernelError::device(
                        ExecutionKernelCode::ExecutionSessionClosePending.code(),
                        &DeviceError::transient(
                            "the screen is unavailable while its owner closes the session",
                        ),
                    )))
                    .is_ok()
                {
                    continue;
                }
                return Err(close_after_failure(
                    backends.take(),
                    primary,
                    order,
                    DeviceCloseAuthority::LocalOnly,
                ));
            }
            // Since 0.12.206: a window's press on a named screen too. Nothing was pressed, and the
            // close stays with the owner of the work that failed; the catch-all below would close
            // the backends here, a Nemu one without the authority its disconnect needs.
            Ok(SessionCommand::Input {
                check: InputChecks::Screen(check, _),
                step,
                response,
                ..
            }) => {
                // As before every answer to an input: its caller ends the step on it.
                drop(check);
                drop(step);
                if response.send(Err(closing_screen_session())).is_ok() {
                    continue;
                }
                return Err(close_after_failure(
                    backends.take(),
                    ExecutionKernelError::merge(
                        primary,
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                    ),
                    order,
                    DeviceCloseAuthority::LocalOnly,
                ));
            }
            Ok(SessionCommand::Close {
                authority,
                input_check,
                response,
            }) => {
                let result = close_resources(backends.take(), authority, order, input_check);
                let primary = if geometry_response_lost {
                    ExecutionKernelError::merge(
                        primary,
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                    )
                } else {
                    primary
                };
                let result = match result {
                    Ok(outcome)
                        if primary.resource_quiescence()
                            == Some(ResourceQuiescence::Unconfirmed)
                            || geometry_response_lost =>
                    {
                        Err(primary
                            .clone()
                            .with_close_outcome(&outcome)
                            .with_close_recording())
                    }
                    Ok(outcome) => Ok(outcome.with_confirmed_failure(&primary)),
                    Err(cleanup) => Err(ExecutionKernelError::merge_cleanup(
                        primary.clone(),
                        cleanup,
                    )
                    .with_close_recording()),
                };
                if response.send(result.clone()).is_err() {
                    return Err(match result {
                        Ok(outcome) => ExecutionKernelError::merge(
                            primary,
                            ExecutionKernelError::fatal(
                                ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                            ),
                        )
                        .with_close_outcome(&outcome)
                        .with_close_recording(),
                        Err(cleanup) => ExecutionKernelError::merge(
                            cleanup,
                            ExecutionKernelError::fatal(
                                ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                            ),
                        ),
                    });
                }
                return result.map(|_| ());
            }
            Ok(SessionCommand::Capture { response, .. }) => {
                // A concurrent observer can already be waiting behind the failed input.
                // Refuse that observation without consuming the input owner's close handoff.
                if response
                    .send(Err(ExecutionKernelError::device(
                        ExecutionKernelCode::ExecutionSessionClosePending.code(),
                        &DeviceError::transient(
                            "capture is unavailable while the resource owner closes the session",
                        ),
                    )))
                    .is_ok()
                {
                    continue;
                }
                return Err(close_after_failure(
                    backends.take(),
                    ExecutionKernelError::merge(
                        primary,
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                        ),
                    ),
                    order,
                    DeviceCloseAuthority::LocalOnly,
                ));
            }
            Ok(SessionCommand::ObserveGeometry { deadline, response }) => {
                let rejected = response.send(Err(geometry_unavailable(
                    ExecutionKernelCode::ExecutionSessionClosePending.code(),
                    "geometry is unavailable while the resource owner closes the session",
                )));
                if rejected.is_err() && Instant::now() < deadline {
                    geometry_response_lost = true;
                }
                // Expired observers cannot consume the close handoff; unexpected reply loss
                // is returned with the original primary after the owner's Close.
                continue;
            }
            _ => {
                return Err(close_after_failure(
                    backends.take(),
                    primary,
                    order,
                    DeviceCloseAuthority::LocalOnly,
                ));
            }
        }
    }
}

fn observed_open_error(
    code: Code,
    entry: actingcommand_contract::BackendOpenEntry,
    mut error: DeviceError,
) -> ExecutionKernelError {
    if error.backend_open_observations().is_empty() {
        let mut report = actingcommand_contract::BackendOpenReport::unobserved(entry);
        report.status = actingcommand_contract::BackendObservationStatus::Failed;
        error = error.with_backend_open_observation(
            actingcommand_device::BackendOpenObservation::new(report),
        );
    }
    ExecutionKernelError::device_acquisition(code, &error)
}

/// A control frame lost its original session or its seat before a press.
pub(crate) fn missing_control_frame() -> ExecutionKernelError {
    let stopped =
        DeviceError::fatal("the control frame is no longer committed on its original session")
            .with_input_unsupported();
    ExecutionKernelError::device(ExecutionKernelCode::InputFrameNotCommitted.code(), &stopped)
}

/// Since 0.12.206: the session whose screen a window's press was named on is gone, or closed just as
/// the press came to it; nothing was pressed and no other session was opened for it.
pub(crate) fn missing_screen_session() -> ExecutionKernelError {
    let stopped = DeviceError::transient("the session whose screen was read is closed")
        .with_input_unsupported();
    ExecutionKernelError::device(ExecutionKernelCode::ExecutionSessionClosed.code(), &stopped)
}

/// Since 0.12.206: the session whose screen a window's press was named on waits for its owner's
/// close after a failure; nothing was pressed, and that close is its owner's alone.
fn closing_screen_session() -> ExecutionKernelError {
    let stopped =
        DeviceError::transient("the session whose screen was read waits for its owner's close")
            .with_input_unsupported();
    ExecutionKernelError::device(
        ExecutionKernelCode::ExecutionSessionClosePending.code(),
        &stopped,
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_input(
    provider: &dyn ExecutionBackendProvider,
    instance_alias: &str,
    backends: &mut SessionBackends,
    action: PreparedInputAction,
    frame: Option<InputFrameReference>,
    committed_frame: Option<&InputFrameContext>,
    checks: InputChecks,
    witness: &FencedWrite,
) -> ExecutionKernelResult<ExecutionInputOutcome> {
    let (check, window, screen) = match checks {
        InputChecks::Native(check) => (check, false, None),
        InputChecks::Window(check) => {
            if committed_frame.is_none() {
                return Err(missing_control_frame());
            }
            (Some(check), true, None)
        }
        InputChecks::Screen(check, screen) => (Some(check), true, Some(screen)),
    };
    let mut observations = backends.prepare(provider, instance_alias, None)?;
    let execute = || -> ExecutionKernelResult<ExecutionInputOutcome> {
        let context = match backends {
            SessionBackends::Nemu(..) => {
                let check = check.ok_or_else(|| {
                    ExecutionKernelError::fatal(
                        ExecutionKernelCode::NemuInputFencingRequired.code(),
                    )
                });
                // HS-4 (#402, design §4.4): the reset presses nothing, so it reads no frame; it
                // runs under its step's check alone, as (since 0.12.190) a text and every key but
                // the back key do. Every other input runs on its step's committed frame, but
                // (since 0.12.206) a press on the screen it names.
                let geometry = if screen.is_some() || nemu_input_without_frame(&action) {
                    None
                } else {
                    let reference = frame.ok_or_else(|| {
                        ExecutionKernelError::fatal(SharedCode::NemuInputFrameRequired.code())
                    })?;
                    let committed = committed_frame
                        .filter(|value| value.reference == reference)
                        .ok_or_else(|| {
                            ExecutionKernelError::fatal(
                                ExecutionKernelCode::InputFrameNotCommitted.code(),
                            )
                        })?;
                    if committed.geometry.is_none() {
                        return Err(ExecutionKernelError::fatal(
                            ExecutionKernelCode::NemuInputFrameSourceMissing.code(),
                        ));
                    }
                    committed.geometry.clone()
                };
                Some(InputExecutionContext {
                    geometry,
                    check: check?,
                })
            }
            SessionBackends::Independent { .. } if window => {
                check.map(|check| InputExecutionContext {
                    geometry: None,
                    check,
                })
            }
            _ => None,
        };
        let backend = input_backend(provider, instance_alias, backends, &mut observations)?;
        // Workflow #515 ACIPB-WIRE: the frame this input rests on, when it names one the session
        // committed; a backend that presses only on that frame's screen (ACIPB) keeps it.
        backend.rest_on(
            frame
                .and_then(|reference| committed_frame.filter(|value| value.reference == reference))
                .map(|committed| committed.shape()),
        );
        let recovery = backend.take_adb_recovery();
        let started = Instant::now();
        let executed = context
            .as_ref()
            .map_or(Ok(()), |context| context.check.before_press(None))
            .and_then(|()| match screen {
                Some(screen) => {
                    press_on_screen(backend, witness, &action, screen, context.as_ref())
                }
                None => execute_action(backend, witness, &action, context.as_ref()),
            });
        let touch_response_us = Instant::now()
            .checked_duration_since(started)
            .and_then(|span| u64::try_from(span.as_micros()).ok());
        observations.extend(backend.take_backend_open_observations());
        executed.map_err(|mut error| {
            observations.extend(error.take_backend_open_observations());
            let error = match &recovery {
                Some(report) => error.with_adb_recovery(report.clone()),
                None => error,
            };
            ExecutionKernelError::device(SharedCode::InputBackendOperationFailed.code(), &error)
        })?;
        Ok(ExecutionInputOutcome {
            touch_response_us,
            backend_open_observations: Vec::new(),
            selection: backend.selection_context(),
            recovery: recovery.as_ref().map(crate::error::adb_recovery_record),
        })
    };
    let result = execute();
    match result {
        Ok(mut outcome) => {
            outcome.backend_open_observations = observations;
            Ok(outcome)
        }
        Err(error) => Err(error.with_backend_open_observations(&observations)),
    }
}

/// The session's input backend, opened through the provider when the session holds none, its open
/// added to `observations`.
fn input_backend<'a>(
    provider: &dyn ExecutionBackendProvider,
    instance_alias: &str,
    backends: &'a mut SessionBackends,
    observations: &mut Vec<actingcommand_device::BackendOpenObservation>,
) -> ExecutionKernelResult<&'a mut (dyn InputBackend + 'static)> {
    match backends {
        SessionBackends::CloseFailed(error) => Err(error.as_ref().clone()),
        SessionBackends::Independent { input, .. } => {
            if input.is_none() {
                let opened = provider.open_input(instance_alias).map_err(|error| {
                    observed_open_error(
                        DeviceSelfCheckFailure::InputBackendOpenFailed.code(),
                        actingcommand_contract::BackendOpenEntry::Input,
                        error,
                    )
                })?;
                observations.push(opened.observation);
                *input = Some(opened.backend);
            }
            Ok(input
                .as_mut()
                .ok_or_else(|| {
                    ExecutionKernelError::fatal(ExecutionKernelCode::InputBackendMissing.code())
                })?
                .as_mut())
        }
        SessionBackends::Nemu(pair) => Ok(pair.input.as_mut()),
        SessionBackends::Pending => Err(ExecutionKernelError::fatal(
            ExecutionKernelCode::InputBackendMissing.code(),
        )),
    }
}

/// Since 0.12.206: the screen the session's input backend answers, with the opens it took. The
/// capture backend is not opened for it; a Nemu pair's, opened with its input, takes no frame.
fn read_input_screen(
    provider: &dyn ExecutionBackendProvider,
    instance_alias: &str,
    backends: &mut SessionBackends,
) -> ExecutionKernelResult<InputScreenRead> {
    let mut observations = backends.prepare(provider, instance_alias, None)?;
    let screen =
        input_backend(provider, instance_alias, backends, &mut observations).and_then(|backend| {
            let screen = backend.read_screen();
            observations.extend(backend.take_backend_open_observations());
            screen.map_err(|mut error| {
                observations.extend(error.take_backend_open_observations());
                ExecutionKernelError::device(SharedCode::InputBackendOperationFailed.code(), &error)
            })
        });
    match screen {
        Ok(screen) => Ok(InputScreenRead {
            screen,
            backend_open_observations: observations,
        }),
        Err(error) => Err(error.with_backend_open_observations(&observations)),
    }
}

/// Workflow #515 S2a (`contracts/backend-open-observation.md`, "Stream backends and frame
/// freshness"): the floor a capture hands its backend. This session's worker is the one place
/// every input and every capture of the instance goes through, whoever asked for it, so all of
/// them are bounded here: `after` is the later of the caller's own (`asked`) and the moment the
/// session's last input completed (`last_input`); the caller's sequence goes on as it came. A
/// session that made no input adds nothing: `asked` goes on unchanged, `None` included.
///
/// Which moment, on which clock. `last_input` is read by the worker right after the input
/// backend's call returned, so it is never earlier than the last contact that backend sent. That
/// is the safe side: a floor a little late only asks for a newer frame, one too early would let a
/// frame of before the input through. It is read through
/// [`ExecutionBackendProvider::session_now`], in production the host's monotonic clock: the clock
/// a run reads its own floor on, and the one a stream backend stamps a frame's arrival with
/// (`FrameStreamStamp::received_at`). When a frame was taken is on the device's clock, which is
/// another one; bringing it to this clock is the stream backend's own work and is not done here.
///
/// What the floor promises: a frame no older than the moment the input returned, and nothing of
/// the input's effect. A touch backend that writes its contacts into a pipe returns with no answer
/// from the device, so the last contact can land a little after that moment, and the application
/// draws what it does later still. A frame that meets the floor may therefore show the screen of
/// before the effect; seeing the effect is for whoever recognizes the frames.
///
/// Why no snapshot backend's result changes: its `capture_fresh` is its `capture_timed`, which
/// reads no floor and acquires after the call, so after the input too, this one thread doing both
/// in order. The frame its open primed is given back for any floor, and never predates an input:
/// the command that opens a capture backend with a prime takes that frame itself.
fn floor_after_input(
    asked: Option<actingcommand_device::CaptureFloor>,
    last_input: Option<Instant>,
) -> Option<actingcommand_device::CaptureFloor> {
    let Some(completed) = last_input else {
        return asked;
    };
    Some(actingcommand_device::CaptureFloor {
        after: asked.and_then(|floor| floor.after).max(Some(completed)),
        after_sequence: asked.and_then(|floor| floor.after_sequence),
    })
}

fn execute_capture(
    provider: &dyn ExecutionBackendProvider,
    instance_alias: &str,
    backends: &mut SessionBackends,
    memory: Option<&actingcommand_device::FrameMemoryBudget>,
    floor: Option<actingcommand_device::CaptureFloor>,
) -> ExecutionKernelResult<Frame> {
    let mut observations = backends.prepare(provider, instance_alias, memory)?;
    let mut execute = || -> ExecutionKernelResult<Frame> {
        let backend = match backends {
            SessionBackends::CloseFailed(error) => return Err(error.as_ref().clone()),
            SessionBackends::Independent { capture, .. } => {
                if capture.is_none() {
                    let opened =
                        provider
                            .open_capture(instance_alias, memory)
                            .map_err(|error| {
                                observed_open_error(
                                    DeviceSelfCheckFailure::CaptureBackendOpenFailed.code(),
                                    actingcommand_contract::BackendOpenEntry::Capture,
                                    error,
                                )
                            })?;
                    observations.push(opened.observation);
                    *capture = Some(opened.backend);
                }
                capture
                    .as_mut()
                    .ok_or_else(|| {
                        ExecutionKernelError::fatal(
                            ExecutionKernelCode::CaptureBackendMissing.code(),
                        )
                    })?
                    .as_mut()
            }
            SessionBackends::Nemu(pair) => pair.capture.as_mut(),
            SessionBackends::Pending => {
                return Err(ExecutionKernelError::fatal(
                    ExecutionKernelCode::CaptureBackendMissing.code(),
                ));
            }
        };
        // Workflow #479 IOS-RUN: a backend that reaches its device anew for each frame (its open
        // reached nothing) has its connection checked by this frame as well.
        let connects_per_frame = backend.connects_per_frame();
        // #398 R1 §5.2 (RD-3i): a snapshot backend meets any floor (`capture_fresh` is its
        // `capture_timed`); a stream backend delivers only a frame newer than the floor.
        let captured = backend.capture_fresh(floor);
        // These reports have not left this Capture request. A reused session has
        // no new open occurrence, so its historical report is never rewritten.
        for observation in &mut observations {
            use actingcommand_contract::{
                BackendObservationStatus, BackendOpenEntry, BackendOpenSource,
            };
            let report = &mut observation.report;
            if matches!(
                report.entry,
                BackendOpenEntry::Capture | BackendOpenEntry::NemuPair
            ) && report.source == BackendOpenSource::Native
            {
                report.capture_check = match &captured {
                    Ok(frame) if frame.validate_layout().is_ok() => {
                        report.frame_width = Some(frame.width);
                        report.frame_height = Some(frame.height);
                        BackendObservationStatus::Passed
                    }
                    _ => BackendObservationStatus::Failed,
                };
                // A frame that passed its check reached the device; one that did not says
                // nothing of the connection, whose status stays as the open reported it.
                if connects_per_frame
                    && report.capture_check == BackendObservationStatus::Passed
                    && report.connection == BackendObservationStatus::Unknown
                {
                    report.connection = BackendObservationStatus::Passed;
                }
            }
        }
        captured
            .and_then(|mut frame| {
                // Workflow #515 S2a: the opens the backend made itself inside this capture (a
                // stream it started again) come on its frame and are kept, after this command's
                // own. They are taken before the memory admission, so a frame refused there leaves
                // them on the failure, as a failed capture's error brings its own. The loop above
                // completes the provider's opens alone; what a backend reports of its own open,
                // its check included, stays as the backend made it.
                observations.append(&mut frame.backend_open_observations);
                if let Some(memory) = memory {
                    frame.admit_memory(memory)?;
                }
                Ok(frame)
            })
            .map_err(|error| {
                ExecutionKernelError::device(
                    SharedCode::CaptureBackendOperationFailed.code(),
                    &error,
                )
            })
    };
    let result = execute();
    match result {
        Ok(mut frame) => {
            frame.backend_open_observations = observations;
            Ok(frame)
        }
        Err(error) => Err(error.with_backend_open_observations(&observations)),
    }
}

/// Workflow #191 ps2: the explicit open behind [`ExecutionSession::open_backends`]. It opens what
/// the lazy paths open, each only when absent: the Nemu pair, else the input and then the capture
/// backend. A capture opened here gives its first frame at once, exactly as the first lazy
/// capture does, so its report carries that frame's check and size and no primed frame outlives
/// this command; the frame itself is dropped. `floor` (Workflow #515 S2a) bounds that frame as
/// every capture's ([`floor_after_input`]).
fn open_backends(
    provider: &dyn ExecutionBackendProvider,
    instance_alias: &str,
    backends: &mut SessionBackends,
    memory: &actingcommand_device::FrameMemoryBudget,
    deadline: Option<Instant>,
    floor: Option<actingcommand_device::CaptureFloor>,
) -> ExecutionKernelResult<Vec<actingcommand_device::BackendOpenObservation>> {
    let before_open = |observations: &[actingcommand_device::BackendOpenObservation]| {
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            Err(ExecutionKernelError::fatal(
                ExecutionKernelCode::PreparationDeadlineExceeded.code(),
            )
            .with_backend_open_observations(observations))
        } else {
            Ok(())
        }
    };
    before_open(&[])?;
    let capture_opens = matches!(
        backends,
        SessionBackends::Pending | SessionBackends::Independent { capture: None, .. }
    );
    let mut observations = backends.prepare(provider, instance_alias, Some(memory))?;
    if let SessionBackends::Independent { input, .. } = backends
        && input.is_none()
    {
        before_open(&observations)?;
        match provider.open_input(instance_alias) {
            Ok(opened) => {
                observations.push(opened.observation);
                *input = Some(opened.backend);
            }
            Err(error) => {
                return Err(observed_open_error(
                    DeviceSelfCheckFailure::InputBackendOpenFailed.code(),
                    actingcommand_contract::BackendOpenEntry::Input,
                    error,
                )
                .with_backend_open_observations(&observations));
            }
        }
    }
    if capture_opens {
        before_open(&observations)?;
        match execute_capture(provider, instance_alias, backends, Some(memory), floor) {
            Ok(mut frame) => observations.append(&mut frame.backend_open_observations),
            Err(error) => return Err(error.with_backend_open_observations(&observations)),
        }
    }
    Ok(observations)
}

/// HS-4 (#402, design §4.4): whether the Nemu input performs `action` without a frame (the
/// reset and, since 0.12.190, a text and every key but the back key).
fn nemu_input_without_frame(action: &PreparedInputAction) -> bool {
    matches!(
        action,
        PreparedInputAction::Direct(direct)
            if NemuInputSupport::of(direct) == NemuInputSupport::WithoutFrame
    )
}

fn execute_action(
    backend: &mut dyn InputBackend,
    witness: &FencedWrite,
    action: &PreparedInputAction,
    context: Option<&InputExecutionContext>,
) -> DeviceResult<()> {
    match action {
        PreparedInputAction::Direct(InputAction::Tap { x, y }) => match context {
            Some(context) => backend.tap_in_frame(witness, *x, *y, context),
            None => backend.tap(witness, *x, *y),
        },
        // HS-4 (#402): a backend that takes the step's context (the Nemu input) presses the long
        // tap and the swipe on its frame, under its check.
        PreparedInputAction::Direct(InputAction::LongTap { x, y, duration_ms }) => match context {
            Some(context) => backend.long_tap_in_frame(witness, *x, *y, *duration_ms, context),
            None => backend.long_tap(witness, *x, *y, *duration_ms),
        },
        PreparedInputAction::Direct(InputAction::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        }) => match context {
            Some(context) => {
                backend.swipe_in_frame(witness, (*x1, *y1), (*x2, *y2), *duration_ms, context)
            }
            None => backend.swipe(witness, *x1, *y1, *x2, *y2, *duration_ms),
        },
        PreparedInputAction::SegmentedSwipe(plan) => {
            if !backend.supports_segmented_swipe() {
                return Err(segmented_swipe_capability_error());
            }
            match context {
                Some(context) => backend.segmented_swipe_prepared_in_frame(witness, plan, context),
                None => backend.segmented_swipe_prepared(witness, plan),
            }
        }
        // Workflow #463 KB-1: the Nemu input takes the key with its step's context; since 0.12.190
        // it sends a key and a text through the instance's adb, under that context's check.
        PreparedInputAction::Direct(InputAction::Key { key }) => match context {
            Some(context) => backend.key_in_frame(witness, key, context),
            None => backend.key(witness, key),
        },
        PreparedInputAction::Direct(InputAction::Text { text }) => match context {
            Some(context) => backend.text_with_check(witness, text, context),
            None => backend.text(witness, text),
        },
        PreparedInputAction::Direct(InputAction::Reset) => match context {
            Some(context) => backend.reset_with_check(witness, context),
            None => backend.reset(witness),
        },
        PreparedInputAction::Direct(
            InputAction::SingleTouchDragWithVerticalBrakeV1 { .. }
            | InputAction::SingleTouchDragWithPauseAndBrakeV1 { .. }
            | InputAction::SingleTouchPathDragV1 { .. },
        ) => Err(DeviceError::fatal(
            "segmented input action was not prepared",
        )),
    }
}

/// Since 0.12.206: `action` on the screen `screen` names. A drag's prepared plan is none of the
/// gestures a backend performs so, and is refused before anything is sent.
fn press_on_screen(
    backend: &mut dyn InputBackend,
    witness: &FencedWrite,
    action: &PreparedInputAction,
    screen: InputScreen,
    context: Option<&InputExecutionContext>,
) -> DeviceResult<()> {
    match (action, context) {
        (PreparedInputAction::Direct(action), Some(context)) => {
            backend.press_on_screen(witness, action, screen, context)
        }
        _ => Err(screen_press_unsupported()),
    }
}

#[derive(Clone, Copy)]
enum ResourceCloseOrder {
    CaptureFirst,
    InputFirst,
}

fn close_after_failure(
    backends: SessionBackends,
    primary: ExecutionKernelError,
    order: ResourceCloseOrder,
    authority: DeviceCloseAuthority,
) -> ExecutionKernelError {
    match close_resources(backends, authority, order, None) {
        Ok(outcome) => primary.with_close_outcome(&outcome),
        Err(secondary) => ExecutionKernelError::merge_cleanup(primary, secondary),
    }
    .with_close_recording()
}

fn prepare_application_backends(
    backends: &mut SessionBackends,
    authority: DeviceCloseAuthority,
    input_check: Option<Arc<dyn InputOperationCheck>>,
) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
    match backends {
        SessionBackends::Pending | SessionBackends::Nemu(..) => {
            Ok(ExecutionResourceCloseOutcome::confirmed(0))
        }
        SessionBackends::CloseFailed(error) => Err(error.as_ref().clone()),
        SessionBackends::Independent { .. } => {
            let result = close_resources(
                backends.take(),
                authority,
                ResourceCloseOrder::CaptureFirst,
                input_check,
            );
            if let Err(error) = &result {
                *backends = SessionBackends::CloseFailed(Box::new(error.clone()));
            }
            result
        }
    }
}

fn close_resources(
    backends: SessionBackends,
    authority: DeviceCloseAuthority,
    order: ResourceCloseOrder,
    input_check: Option<Arc<dyn InputOperationCheck>>,
) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
    let (capture, input) = match backends {
        SessionBackends::Pending => return Ok(ExecutionResourceCloseOutcome::confirmed(0)),
        SessionBackends::CloseFailed(error) => return Err(*error),
        SessionBackends::Independent { capture, input } => (capture, input),
        SessionBackends::Nemu(pair) => {
            let NemuSessionBackends {
                owner,
                input,
                capture,
            } = pair;
            drop(input);
            drop(capture);
            return owner
                .close_once(authority, input_check)
                .map(ExecutionResourceCloseOutcome::from_device)
                .map_err(|error| {
                    ExecutionKernelError::device_close(
                        ExecutionKernelCode::NemuSessionCloseFailed.code(),
                        &error,
                    )
                });
        }
    };
    let (first, second) = match order {
        ResourceCloseOrder::CaptureFirst => (
            close_capture(capture, authority.clone()),
            close_input(input, authority),
        ),
        ResourceCloseOrder::InputFirst => (
            close_input(input, authority.clone()),
            close_capture(capture, authority),
        ),
    };
    match (first, second) {
        (Ok(first), Ok(second)) => Ok(first.combine(second)),
        (Err(error), Ok(outcome)) | (Ok(outcome), Err(error)) => {
            Err(error.with_close_outcome(&outcome))
        }
        (Err(primary), Err(secondary)) => {
            Err(ExecutionKernelError::merge_cleanup(primary, secondary))
        }
    }
}

fn close_capture(
    mut capture: Option<Box<dyn CaptureBackend>>,
    authority: DeviceCloseAuthority,
) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
    let Some(mut backend) = capture.take() else {
        return Ok(ExecutionResourceCloseOutcome::confirmed(0));
    };
    let result =
        catch_unwind(AssertUnwindSafe(|| backend.close_once(authority))).unwrap_or_else(|_| {
            Err(DeviceError::fatal("capture backend panicked during close")
                .with_resource_quiescence(DeviceResourceQuiescence::Unconfirmed, 1))
        });
    match result {
        Ok(outcome) => Ok(ExecutionResourceCloseOutcome::from_device(outcome)),
        Err(error) => {
            let quiescence = error
                .resource_quiescence()
                .unwrap_or(DeviceResourceQuiescence::Unconfirmed);
            let count = u16::from(error.resource_quiescence().is_none());
            let error = if error.resource_close_causes().is_empty() {
                error.with_resource_close_cause(
                    DeviceResourceKind::CaptureBackend,
                    DeviceResourceClosePhase::Close,
                    "capture_backend",
                    None,
                    None,
                    quiescence,
                    count,
                )
            } else {
                error
            };
            if quiescence == DeviceResourceQuiescence::Unconfirmed {
                std::mem::forget(backend);
            }
            Err(ExecutionKernelError::device_close(
                ExecutionKernelCode::CaptureBackendCloseFailed.code(),
                &error,
            ))
        }
    }
}

fn close_input(
    mut input: Option<Box<dyn InputBackend>>,
    authority: DeviceCloseAuthority,
) -> ExecutionKernelResult<ExecutionResourceCloseOutcome> {
    let Some(backend) = input.as_mut() else {
        return Ok(ExecutionResourceCloseOutcome::confirmed(0));
    };
    let result =
        catch_unwind(AssertUnwindSafe(|| backend.close_once(authority))).unwrap_or_else(|_| {
            Err(DeviceError::fatal("input backend panicked during close")
                .with_resource_quiescence(DeviceResourceQuiescence::Unconfirmed, 1))
        });
    match result {
        Ok(outcome) => Ok(ExecutionResourceCloseOutcome::from_device(outcome)),
        Err(error) => {
            let quiescence = error
                .resource_quiescence()
                .unwrap_or(DeviceResourceQuiescence::Unconfirmed);
            let count = u16::from(error.resource_quiescence().is_none());
            let error = if error.resource_close_causes().is_empty() {
                error.with_resource_close_cause(
                    DeviceResourceKind::InputBackend,
                    DeviceResourceClosePhase::Close,
                    "input_backend",
                    None,
                    None,
                    quiescence,
                    count,
                )
            } else {
                error
            };
            if quiescence == DeviceResourceQuiescence::Unconfirmed {
                std::mem::forget(input.take().expect("input backend is present"));
            }
            Err(ExecutionKernelError::device_close(
                ExecutionKernelCode::InputBackendCloseFailed.code(),
                &error,
            ))
        }
    }
}
