// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::{
    InputBackend, InputScreen, InputScreenState, InputSelectionContext, PreparedSegmentedSwipePlan,
    SegmentedSwipeEvent,
};
use actingcommand_contract::{FencedWrite, InputAction};
use std::ffi::{CString, c_char};

// HS-4 (#402): the reset, the long tap and the swipe of the Nemu input, on a fake device.
#[cfg(test)]
mod gate_hs4;
// HS-5a (#402): the paired session without its application's display, and the opener's close.
#[cfg(test)]
mod gate_hs5;
// Since 0.12.190: the keys and the texts, through the instance's adb.
mod typing;
// Workflow #463 KB-1, rewritten for 0.12.190: which keys and texts go out through adb, and how.
#[cfg(test)]
mod gate_463_kb1;
// Since 0.12.206: a gesture on the screen its caller names, with no frame, on the fake device.
#[cfg(test)]
mod gate_screen_press;

use typing::{NemuTyping, Typed};

/// Since 0.12.206: Nemu's number of the display a window's video shows, which a press on a named
/// screen must land on. The video's server is told no display and takes Android's default one, 0.
/// That Nemu's number of a display is Android's is not proven (`adb_display_mapping` `unproven`).
const VIDEO_DISPLAY: i32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NemuAppIndex(i32);

impl TryFrom<u32> for NemuAppIndex {
    type Error = DeviceError;

    fn try_from(value: u32) -> DeviceResult<Self> {
        i32::try_from(value)
            .map(Self)
            .map_err(|_| DeviceError::fatal("Nemu application index exceeds i32"))
    }
}

impl NemuAppIndex {
    /// #402 HS-2: the index as the configuration names it (a `u32` that fits `i32`, so never
    /// negative), for the record of a backend switch.
    pub const fn index(self) -> u32 {
        self.0.unsigned_abs()
    }
}

#[derive(Debug, Clone)]
pub struct NemuApplicationTarget {
    application_id: CString,
    app_index: NemuAppIndex,
}

impl NemuApplicationTarget {
    pub fn new(application_id: &str, app_index: NemuAppIndex) -> DeviceResult<Self> {
        if application_id.trim().is_empty() || application_id.len() > 256 {
            return Err(DeviceError::fatal("Nemu application identity is invalid"));
        }
        Ok(Self {
            application_id: CString::new(application_id)
                .map_err(|_| DeviceError::fatal("Nemu application identity contains NUL"))?,
            app_index,
        })
    }

    /// #402 HS-3: the application index the paired session looks the package's display up with.
    pub const fn app_index(&self) -> NemuAppIndex {
        self.app_index
    }
}

/// #402 HS-5a (design `rd-1031/backend-switch/model-hs5.md` §4.1, D1 and D2): the display a
/// paired Nemu session addresses once Nemu answered `package_display` for its application's
/// package (`nemu_get_display_id`; negative when the package has no display): that display (D1),
/// else the main display `main_display`, the one a capture-only session captures (D2: the
/// application does not run, and the session captures the desktop, as an adb one does). The
/// paired session's captures and touches go to the display this returns; the host's tests model a
/// paired open with it. A display id is never negative: a negative main display is refused, as
/// the capture refuses it.
pub fn nemu_paired_display(package_display: i32, main_display: i32) -> DeviceResult<i32> {
    let display = if package_display >= 0 {
        package_display
    } else {
        main_display
    };
    if display < 0 {
        return Err(
            DeviceError::fatal(format!("Nemu IPC main display id {display} is negative"))
                .input_parameter_failure(),
        );
    }
    Ok(display)
}

/// #402 HS-5a (D1–D3): where a paired session's display came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisplaySource {
    /// The application package's own display (`nemu_get_display_id`).
    Package,
    /// The main display: the package had none.
    Main,
}

/// #402 HS-3 (design HS-M §4.1 item 3): the `MuMuManager.exe` and the MuMu index through which a
/// paired open of `capture` reads its application's state, for an instance without a discovery
/// binding: the MuMu root the capture's own resolution finds and the one `MuMuManager.exe` under
/// it (as the paired open's version check finds it), and the index the capture names or derives
/// from its target's port by the base-port rule. Resolves paths only; dispatches nothing.
pub fn nemu_application_state_source(
    capture: &CaptureBackendConfig,
) -> DeviceResult<(std::path::PathBuf, u16)> {
    let prepared = prepare_capture_backend_config(capture.clone())?;
    if let Some(reason) = &prepared.nemu.mumu_identity_unavailable {
        return Err(DeviceError::fatal(reason.message.clone()));
    }
    let root = prepared
        .nemu
        .nemu_folder
        .as_ref()
        .ok_or_else(|| DeviceError::fatal("Nemu input installation identity is missing"))?;
    let manager = mumu_manager_in_root(root)?;
    let index = prepared
        .nemu
        .instance_id
        .or_else(|| serial_to_nemu_instance_id(&prepared.target.adb_arg()))
        .and_then(|index| u16::try_from(index).ok())
        .ok_or_else(|| {
            DeviceError::fatal(format!(
                "cannot derive the MuMu instance index from target {}",
                prepared.target.label()
            ))
        })?;
    Ok((manager, index))
}

#[derive(Debug, Clone)]
pub struct NemuInputConfig {
    pub command_timeout: Duration,
    pub shutdown_timeout: Duration,
    pub tap_hold: Duration,
    /// Since 0.12.190: the instance's adb and its target, the ones its application commands run
    /// on, which its keys and its texts go out through.
    pub adb: AdbConfig,
    pub target: DeviceTarget,
}

#[derive(Debug, Clone, Copy)]
pub enum InputCheckPhase {
    Continue,
    FinalUp,
}

/// Reads the existing Runtime lease and deadline; this interface grants no authority.
///
/// ISO-2b (#419 R1, ISO-M row E08): a check that stops the input because the work that admitted
/// it ended (its deadline, its lease, its cancellation) answers
/// [`DeviceError::input_check_stopped`] with the [`InputCheckStop`], not a device failure; the
/// touch protocol carries that answer to its caller unchanged.
pub trait InputOperationCheck: Send + Sync {
    fn check(&self, phase: InputCheckPhase) -> DeviceResult<Duration>;

    /// An extra check of a window's one-use frame. The kernel checks after opening
    /// the backend (`None`); the device supplies its actual plan just before first
    /// contact. Never interrupt the admitted contact's moves or final lift here.
    fn before_press(&self, _planned: Option<Duration>) -> DeviceResult<()> {
        Ok(())
    }

    /// The native screen check failed before any contact. A window can refuse
    /// this frame without treating a changed display as a failed device.
    fn stale_frame(&self, error: DeviceError) -> DeviceError {
        error
    }
}

/// ISO-2b (#419 R1, ISO-M row E08): why an input's operation check stopped it. The device was
/// not at fault: the work that admitted the input ended, so its owner ends that work with its
/// own code instead of reading a device failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputCheckStop {
    /// The deadline of the work that admitted the input passed.
    Deadline,
    /// The lease or step that admitted the input no longer admits it.
    Lease,
    /// The work that admitted the input was asked to stop.
    Cancelled,
}

#[derive(Clone)]
pub struct InputExecutionContext {
    pub geometry: Option<Arc<NemuFrameGeometry>>,
    pub check: Arc<dyn InputOperationCheck>,
}

#[derive(Debug, Clone)]
pub struct NemuFrameGeometry {
    owner: Arc<()>,
    generation: u64,
    display_id: i32,
    width: u32,
    height: u32,
}

impl PartialEq for NemuFrameGeometry {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && self.generation == other.generation
            && self.display_id == other.display_id
            && self.width == other.width
            && self.height == other.height
    }
}

impl Eq for NemuFrameGeometry {}

impl NemuFrameGeometry {
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

pub struct NemuSessionBackends {
    pub owner: Arc<NemuIpcSession>,
    pub input: Box<dyn InputBackend>,
    pub capture: Box<dyn CaptureBackend>,
}

pub struct NemuIpcSession {
    backend: Mutex<NemuIpcBackend>,
    input_config: NemuInputConfig,
    resources: Arc<crate::DeviceCloseOccurrence>,
}

impl NemuIpcSession {
    /// Opens the paired owner. With a frame budget (a Capture command's open) the capture view
    /// primes its first frame through the owner exactly like an explicit capture backend
    /// (Workflow #317 sc2): the report's `capture_check` and frame dimensions come from that
    /// frame and the first `capture()` returns it. Without one no frame is acquired: an Input
    /// command's open, whose input on a frame has none committed and fails afterwards, and since
    /// 0.12.206 the open of a screen's read, after which a press on a named screen goes on. #503
    /// NEMU-VER: it reads no `MuMuManager version`; its caller has read it for the binding
    /// ([`read_nemu_input_version`]).
    pub fn open(
        capture: CaptureBackendConfig,
        application: NemuApplicationTarget,
        input: NemuInputConfig,
        memory: Option<&crate::FrameMemoryBudget>,
    ) -> DeviceResult<crate::OpenedBackend<NemuSessionBackends>> {
        if capture.requested != CaptureBackendChoice::NemuIpc
            || input.command_timeout.is_zero()
            || input.shutdown_timeout.is_zero()
            || input.tap_hold.is_zero()
        {
            return Err(DeviceError::fatal(
                "Nemu paired session configuration is invalid",
            ));
        }
        let configured_adb = capture.adb_config.adb_path.clone();
        // Workflow #398 RD-1a (L1): the selection names the targets by their labels.
        let configured_serial = capture.target.configured_label();
        let capture = prepare_capture_backend_config(capture)?;
        // #503 NEMU-VER: the `MuMuManager version` the Nemu input requires is read by the open's
        // caller once per binding, before this open ([`read_nemu_input_version`]); the open still
        // requires the installation it reads it in.
        if capture.nemu.nemu_folder.is_none() {
            return Err(DeviceError::fatal(
                "Nemu input installation identity is missing",
            ));
        }
        let serial = capture.target.label();
        let selection = Arc::new(CaptureSelectionContext {
            requested: CaptureBackendChoice::NemuIpc,
            configured_adb,
            configured_serial,
            resolved_adb: capture.adb_config.adb_path.clone(),
            selected_serial: serial.clone(),
            mumu: capture.resolved_mumu.clone(),
            nemu_frame: None,
        });
        let typing = NemuTyping::new(&input);
        let backend = NemuIpcBackend::new_with_input(
            capture.target,
            capture.nemu,
            capture.capture_timeout,
            Some(NemuInputState::new(application, input.clone())),
        )?;
        let mut report = actingcommand_contract::BackendOpenReport::unobserved(
            actingcommand_contract::BackendOpenEntry::NemuPair,
        );
        report.source = actingcommand_contract::BackendOpenSource::Native;
        report.requested = "nemu_ipc".into();
        report.selected = Some("nemu_ipc".into());
        report.status = actingcommand_contract::BackendObservationStatus::Passed;
        report.connection = actingcommand_contract::BackendObservationStatus::Passed;
        report.input_check = actingcommand_contract::BackendObservationStatus::Passed;
        report.frame_width = Some(backend.frame_width);
        report.frame_height = Some(backend.frame_height);
        report.serial_configured = Some(selection.configured_serial.is_some());
        report.installation_source = selection.mumu.as_ref().map(|context| context.source.into());
        let owner = Arc::new(Self {
            resources: Arc::clone(&backend.worker.as_ref().expect("new Nemu worker").resources),
            backend: Mutex::new(backend),
            input_config: input,
        });
        let capture: Box<dyn CaptureBackend> = Box::new(NemuCaptureView {
            owner: Arc::clone(&owner),
            selection,
            vendor_stdio: Vec::new(),
            detached: false,
        });
        let capture = if memory.is_some() {
            match prime_capture_backend(CaptureBackendName::NemuIpc, capture, memory) {
                Ok((primed, _probe_message, _vendor_stdio)) => {
                    if let Some((width, height)) = primed.opened_dimensions() {
                        report.capture_check =
                            actingcommand_contract::BackendObservationStatus::Passed;
                        report.frame_width = Some(width);
                        report.frame_height = Some(height);
                    }
                    primed
                }
                Err(primary) => {
                    // The prime closed only the view; the owner's worker is closed here, by its
                    // opener (#402 HS-5a R1: the session was never handed over).
                    let primary = match owner.release_unhanded() {
                        Ok(outcome) => primary.with_close_outcome(&outcome),
                        Err(cleanup) => primary.merge_resource_cleanup(cleanup),
                    };
                    if let Some(check) = primary.capture_probe_check() {
                        check.apply_failure(&mut report, &primary);
                    }
                    return Err(crate::observe_open_failure(report, primary));
                }
            }
        } else {
            capture
        };
        Ok(crate::OpenedBackend::new(
            NemuSessionBackends {
                owner: Arc::clone(&owner),
                input: Box::new(NemuInputView {
                    owner,
                    serial,
                    typing,
                    detached: false,
                }),
                capture,
            },
            report,
        ))
    }

    fn lock(&self) -> DeviceResult<std::sync::MutexGuard<'_, NemuIpcBackend>> {
        self.backend.lock().map_err(|_| {
            contact_unconfirmed("Nemu session state is poisoned")
                .with_backend_resource_owner(&self.resources)
        })
    }

    pub fn invalidate_display(&self) -> DeviceResult<()> {
        self.lock()?
            .worker
            .as_mut()
            .ok_or_else(|| DeviceError::fatal("Nemu session is closed"))?
            .request(NemuIpcCommand::InvalidateDisplay)
    }

    /// Since 0.12.206: the display the session addresses now and its size, within the worker's
    /// own bound of a request, as its open's probe.
    fn read_screen(&self) -> DeviceResult<InputScreenState> {
        self.lock()?
            .worker
            .as_mut()
            .ok_or_else(|| DeviceError::fatal("Nemu session is closed"))?
            .request(NemuIpcCommand::ReadScreen)
    }

    pub fn close_once(
        &self,
        authority: DeviceCloseAuthority,
        input_check: Option<Arc<dyn InputOperationCheck>>,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.close_worker(|worker| worker.shutdown_with_input_check(authority, input_check))
    }

    /// #402 HS-5a (R1): the close of a session whose open failed before it was handed over, by
    /// its opener.
    fn release_unhanded(&self) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.close_worker(NemuIpcWorker::release_unhanded)
    }

    fn close_worker(
        &self,
        close: impl FnOnce(&mut NemuIpcWorker) -> DeviceResult<DeviceResourceCloseOutcome>,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        let mut backend = self.lock()?;
        if let Some(result) = &backend.close_result {
            return result.clone();
        }
        let result = match backend.worker.as_mut() {
            Some(worker) => close(worker),
            None => Ok(DeviceResourceCloseOutcome::confirmed(0)),
        };
        if result.is_ok() {
            backend.worker.take();
        }
        backend.close_result = Some(result.clone());
        result
    }

    fn input<T: Send + 'static>(
        &self,
        context: &InputExecutionContext,
        command: impl FnOnce(mpsc::Sender<DeviceResult<T>>) -> NemuIpcCommand,
    ) -> DeviceResult<T> {
        let timeout = context
            .check
            .check(InputCheckPhase::Continue)?
            .min(self.input_config.command_timeout);
        self.lock()?
            .worker
            .as_mut()
            .ok_or_else(|| DeviceError::fatal("Nemu session is closed"))?
            .request_with_timeout(command, timeout)
    }
}

struct NemuCaptureView {
    owner: Arc<NemuIpcSession>,
    selection: Arc<CaptureSelectionContext>,
    vendor_stdio: Vec<VendorStdioCapture>,
    detached: bool,
}

impl CaptureBackend for NemuCaptureView {
    fn capture_timed(&mut self) -> DeviceResult<Frame> {
        self.capture()
    }

    fn capture(&mut self) -> DeviceResult<Frame> {
        if self.detached {
            return Err(DeviceError::fatal("Nemu capture view is detached"));
        }
        let mut backend = self.owner.lock()?;
        let mut frame = backend.capture_timed()?;
        self.vendor_stdio = backend.vendor_stdio.clone();
        let mut selection = self.selection.as_ref().clone();
        selection.nemu_frame = frame
            .selection
            .as_ref()
            .and_then(|value| value.nemu_frame.clone());
        frame.selection = Some(Arc::new(selection));
        Ok(frame)
    }

    fn observe_geometry(&mut self, deadline: Instant) -> DeviceResult<CaptureGeometryObservation> {
        if self.detached {
            return Err(DeviceError::fatal("Nemu capture view is detached"));
        }
        self.owner.lock()?.observe_geometry(deadline)
    }

    fn close_once(&mut self, _: DeviceCloseAuthority) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.detached = true;
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }

    fn vendor_stdio(&self) -> &[VendorStdioCapture] {
        &self.vendor_stdio
    }
}

struct NemuInputView {
    owner: Arc<NemuIpcSession>,
    serial: String,
    /// Since 0.12.190: what sends the view's keys and texts, through the instance's adb.
    typing: NemuTyping,
    detached: bool,
}

fn unsupported() -> DeviceError {
    DeviceError::fatal("selected Nemu input capability is unavailable for this operation")
        .with_diagnostic(
            DeviceErrorCategory::Protocol,
            crate::codes::DeviceStage::InputNemuCapability.location(),
        )
}

/// Since 0.12.190: the refusal of a key or a text the view does not send ([`Typed`]), made before
/// anything is sent: the input capability's ([`DeviceError::with_input_unsupported`]), which the
/// Runtime answers as a denial.
fn not_typed() -> DeviceError {
    unsupported().with_input_unsupported()
}

/// HS-4 (#402, design `rd-1031/backend-switch/model-backend-switch.md` §4.2, §4.4): what the Nemu
/// input does with an input action. Every action it performs runs under the Runtime's check of its
/// step (its lease, its deadline, its cancellation); every touch also on the committed frame its
/// step decided on, bound by that frame's geometry fence and by the deadline. Since 0.12.190 the
/// touches go through the emulator library and the keys and the texts through the instance's adb,
/// all to the display the session addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NemuInputSupport {
    /// Performed on the step's committed frame: the tap, the long tap, the swipe, the three
    /// segmented drags and (Workflow #463 KB-1) the back key by any of its spellings (`04` is `4`),
    /// which that frame's fence holds as it did before the key went through adb.
    InFrame,
    /// Performed without a frame: the reset, which only lifts a contact whose lift was not
    /// confirmed, and (since 0.12.190) a text and every key but the back key, as on the other
    /// backends that send them.
    WithoutFrame,
    /// Not performed: a key that is not spelled as Android's key code, and a text that
    /// `adb shell input text` cannot type as it is (an empty one, one with a character that is not
    /// printable ASCII, or with the two characters `%s`, which it types as a space).
    Unsupported,
}

impl NemuInputSupport {
    pub fn of(action: &InputAction) -> Self {
        match action {
            InputAction::Tap { .. }
            | InputAction::LongTap { .. }
            | InputAction::Swipe { .. }
            | InputAction::SingleTouchDragWithVerticalBrakeV1 { .. }
            | InputAction::SingleTouchDragWithPauseAndBrakeV1 { .. }
            | InputAction::SingleTouchPathDragV1 { .. } => Self::InFrame,
            InputAction::Key { key } => match Typed::key(key) {
                Some(typed) if typed.on_frame() => Self::InFrame,
                Some(_) => Self::WithoutFrame,
                None => Self::Unsupported,
            },
            InputAction::Text { text } if Typed::text(text).is_some() => Self::WithoutFrame,
            InputAction::Text { .. } => Self::Unsupported,
            InputAction::Reset => Self::WithoutFrame,
        }
    }
}

/// HS-4 (#402, §4.4): a long tap as one contact: the press at `point`, the hold of
/// `duration_ms` and the release.
fn long_tap_events(point: (i32, i32), duration_ms: u64) -> Vec<SegmentedSwipeEvent> {
    vec![
        SegmentedSwipeEvent::Down(point),
        SegmentedSwipeEvent::Hold(duration_ms),
        SegmentedSwipeEvent::Up,
    ]
}

/// Since 0.12.206: `action` on a named screen as one contact, the one it is on a frame: the tap
/// holds the pair's `tap_hold`. Every input but a tap, a long tap and a swipe is refused.
fn screen_events(
    action: &InputAction,
    tap_hold: Duration,
) -> DeviceResult<Vec<SegmentedSwipeEvent>> {
    Ok(match action {
        InputAction::Tap { x, y } => {
            let hold = u64::try_from(tap_hold.as_millis()).map_err(|_| unsupported())?;
            long_tap_events((*x, *y), hold)
        }
        InputAction::LongTap { x, y, duration_ms } => long_tap_events((*x, *y), *duration_ms),
        InputAction::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        } => crate::input::linear_swipe_events((*x1, *y1), (*x2, *y2), *duration_ms),
        _ => return Err(crate::screen_press_unsupported()),
    })
}

impl NemuInputView {
    fn require_attached(&self) -> DeviceResult<()> {
        if self.detached {
            return Err(DeviceError::fatal("Nemu input view is detached"));
        }
        Ok(())
    }

    /// HS-4: `events` as one contact on the step's frame, through the worker's geometry fence
    /// and deadline, as the tap's.
    fn events_in_frame(
        &self,
        events: Vec<SegmentedSwipeEvent>,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.require_attached()?;
        self.owner
            .input(context, |response| NemuIpcCommand::InputEvents {
                events,
                context: context.clone(),
                response,
            })
    }

    /// Since 0.12.190: `typed` through the instance's adb ([`NemuTyping::send`]), under the step's
    /// check, to the display the session answers it goes to ([`typing_display`]); `None` is a key or
    /// a text the view does not send.
    fn send_typed(
        &mut self,
        witness: &FencedWrite,
        typed: Option<Typed>,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.require_attached()?;
        let typed = typed.ok_or_else(not_typed)?;
        let owner = &self.owner;
        self.typing.send(witness, &typed, context, || {
            owner.input(context, |response| NemuIpcCommand::InputDisplay {
                on_frame: typed.on_frame(),
                context: context.clone(),
                response,
            })
        })
    }
}

impl InputBackend for NemuInputView {
    fn selection_context(&self) -> Option<InputSelectionContext> {
        Some(InputSelectionContext {
            backend: crate::TouchBackendName::NemuIpc,
            serial: self.serial.clone(),
        })
    }
    /// Since 0.12.206: the display the session addresses now: its size and whether it is the one
    /// a window's video shows. Nemu answers no rotation.
    fn read_screen(&mut self) -> DeviceResult<InputScreenState> {
        self.require_attached()?;
        self.owner.read_screen()
    }
    /// Since 0.12.206: a gesture on the screen `screen` names, with no frame: through the worker's
    /// screen fence and the deadline, as every touch.
    fn press_on_screen(
        &mut self,
        _witness: &FencedWrite,
        action: &InputAction,
        screen: InputScreen,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.require_attached()?;
        let events = screen_events(action, self.owner.input_config.tap_hold)?;
        self.owner
            .input(context, |response| NemuIpcCommand::InputOnScreen {
                events,
                screen,
                context: context.clone(),
                response,
            })
    }
    fn tap(&mut self, _: &FencedWrite, _: i32, _: i32) -> DeviceResult<()> {
        Err(unsupported())
    }
    fn long_tap(&mut self, _: &FencedWrite, _: i32, _: i32, _: u64) -> DeviceResult<()> {
        Err(unsupported())
    }
    /// HS-4 (#402, §4.4): the press, the hold of `duration_ms` and the release, on the step's
    /// frame.
    fn long_tap_in_frame(
        &mut self,
        _witness: &FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.events_in_frame(long_tap_events((x, y), duration_ms), context)
    }
    /// HS-4 (#402, §4.4): the press at `from`, evenly timed moves to `to` and the release, on the
    /// step's frame.
    fn swipe_in_frame(
        &mut self,
        _witness: &FencedWrite,
        from: (i32, i32),
        to: (i32, i32),
        duration_ms: u64,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.events_in_frame(
            crate::input::linear_swipe_events(from, to, duration_ms),
            context,
        )
    }
    fn swipe(
        &mut self,
        _: &FencedWrite,
        _: i32,
        _: i32,
        _: i32,
        _: i32,
        _: u64,
    ) -> DeviceResult<()> {
        Err(unsupported())
    }
    fn key(&mut self, _: &FencedWrite, _: &str) -> DeviceResult<()> {
        Err(unsupported())
    }
    /// Since 0.12.190: a key through the instance's adb ([`Self::send_typed`]), the back key only
    /// while its step's frame is still the display's; the emulator library's own key calls
    /// (Workflow #463 KB-1) are no longer used.
    fn key_in_frame(
        &mut self,
        witness: &FencedWrite,
        key: &str,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.send_typed(witness, Typed::key(key), context)
    }
    fn text(&mut self, _: &FencedWrite, _: &str) -> DeviceResult<()> {
        Err(unsupported())
    }
    /// Since 0.12.190: a text through the instance's adb ([`Self::send_typed`]).
    fn text_with_check(
        &mut self,
        witness: &FencedWrite,
        text: &str,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.send_typed(witness, Typed::text(text), context)
    }
    fn reset(&mut self, _: &FencedWrite) -> DeviceResult<()> {
        Err(unsupported())
    }
    /// HS-4 (#402, §4.4): lifts a contact whose lift was not confirmed, else does nothing; it
    /// reads no frame, as maatouch's and minitouch's resets reset their contacts.
    fn reset_with_check(
        &mut self,
        _witness: &FencedWrite,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.require_attached()?;
        self.owner
            .input(context, |response| NemuIpcCommand::InputReset {
                context: context.clone(),
                response,
            })
    }
    fn supports_segmented_swipe(&self) -> bool {
        true
    }
    fn tap_in_frame(
        &mut self,
        _witness: &FencedWrite,
        x: i32,
        y: i32,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        if self.detached {
            return Err(DeviceError::fatal("Nemu input view is detached"));
        }
        self.owner
            .input(context, |response| NemuIpcCommand::InputTap {
                x,
                y,
                context: context.clone(),
                response,
            })
    }
    fn segmented_swipe_prepared_in_frame(
        &mut self,
        _witness: &FencedWrite,
        plan: &PreparedSegmentedSwipePlan,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        if self.detached {
            return Err(DeviceError::fatal("Nemu input view is detached"));
        }
        self.owner
            .input(context, |response| NemuIpcCommand::InputSegmented {
                plan: plan.clone(),
                context: context.clone(),
                response,
            })
    }
    fn close_once(&mut self, _: DeviceCloseAuthority) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.detached = true;
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Contact {
    NotStarted,
    MayBeDown,
    UpAttempted,
    Released,
}

pub(super) struct NemuInputState {
    application: NemuApplicationTarget,
    config: NemuInputConfig,
    owner: Arc<()>,
    generation: u64,
    display: Option<i32>,
    size: Option<(u32, u32)>,
    contact: Contact,
    /// #402 HS-5a: the connection's main display, the one a capture-only session captures
    /// (`NemuIpcConfig::display_id`).
    main_display: i32,
    /// #402 HS-5a (D3): where the display the last resolution took came from; a change of it
    /// invalidates as a change of the display's number does. An invalidation keeps it.
    source: Option<DisplaySource>,
}

impl NemuInputState {
    fn tap_events(&self, at: (i32, i32)) -> DeviceResult<[SegmentedSwipeEvent; 3]> {
        let hold = u64::try_from(self.config.tap_hold.as_millis()).map_err(|_| unsupported())?;
        Ok([
            SegmentedSwipeEvent::Down(at),
            SegmentedSwipeEvent::Hold(hold),
            SegmentedSwipeEvent::Up,
        ])
    }

    fn new(application: NemuApplicationTarget, config: NemuInputConfig) -> Self {
        Self {
            application,
            config,
            owner: Arc::new(()),
            generation: 1,
            display: None,
            size: None,
            contact: Contact::NotStarted,
            main_display: 0,
            source: None,
        }
    }

    /// #402 HS-5a: the input of a connection whose main display is `display`.
    pub(super) fn with_main_display(mut self, display: i32) -> Self {
        self.main_display = display;
        self
    }

    /// #503: the application package whose display the paired session looks up, as a failure of
    /// its open names it.
    pub(super) fn application_id(&self) -> String {
        self.application
            .application_id
            .to_string_lossy()
            .into_owned()
    }

    fn invalidate(&mut self) -> DeviceResult<()> {
        self.display = None;
        self.size = None;
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| DeviceError::fatal("Nemu display generation exhausted"))?;
        Ok(())
    }
}

type GetDisplay = unsafe extern "C" fn(i32, *const c_char, i32) -> i32;
type FingerDown = unsafe extern "C" fn(i32, i32, i32, i32, i32) -> i32;
type FingerUp = unsafe extern "C" fn(i32, i32, i32) -> i32;

impl NemuIpcWorkerState {
    /// #411 A50: a capture open failure's `cause`, with the instance index this worker
    /// connects to and, for a paired session, the application package whose display it looks up.
    pub(super) fn capture_open_failure(
        &self,
        cause: CaptureOpenCause,
    ) -> crate::CaptureOpenFailure {
        crate::CaptureOpenFailure {
            cause,
            application_id: self.input.as_ref().map(|input| {
                input
                    .application
                    .application_id
                    .to_string_lossy()
                    .into_owned()
            }),
            instance_index: Some(i64::from(self.instance_id)),
            elapsed: None,
            manager_version: None,
        }
    }

    pub(super) fn invalidate_display(&mut self) -> DeviceResult<()> {
        if let Some(input) = &mut self.input {
            if matches!(input.contact, Contact::MayBeDown | Contact::UpAttempted) {
                return Err(contact_unconfirmed(
                    "Nemu contact prevents display invalidation",
                ));
            }
            input.invalidate()?;
        }
        Ok(())
    }

    /// #402 HS-5a (R1): nothing was pressed on this connection: a capture-only one, or a paired
    /// one whose contact never started.
    pub(super) fn connection_unpressed(&self) -> bool {
        self.input
            .as_ref()
            .is_none_or(|input| input.contact == Contact::NotStarted)
    }

    /// The display a paired connection's next capture or touch addresses (`resolve_display`);
    /// a capture-only connection resolves nothing.
    pub(super) fn resolve_input_display(
        &mut self,
        context: Option<(&InputExecutionContext, &AtomicBool)>,
    ) -> DeviceResult<()> {
        resolve_display(self, context)
    }

    pub(super) fn input_geometry(
        &mut self,
        width: u32,
        height: u32,
    ) -> DeviceResult<Option<Arc<NemuFrameGeometry>>> {
        let Some(input) = &mut self.input else {
            return Ok(None);
        };
        if input
            .size
            .is_some_and(|previous| previous != (width, height))
        {
            input.invalidate()?;
        }
        input.display = Some(self.display_id);
        input.size = Some((width, height));
        Ok(Some(Arc::new(NemuFrameGeometry {
            owner: Arc::clone(&input.owner),
            generation: input.generation,
            display_id: self.display_id,
            width,
            height,
        })))
    }

    pub(super) fn input_tap(
        &mut self,
        x: i32,
        y: i32,
        context: &InputExecutionContext,
        stopped: &AtomicBool,
    ) -> DeviceResult<()> {
        let events = self
            .input
            .as_ref()
            .ok_or_else(unsupported)?
            .tap_events((x, y))?;
        perform_events(self, &events, context, stopped)
    }

    pub(super) fn input_segmented(
        &mut self,
        plan: &PreparedSegmentedSwipePlan,
        context: &InputExecutionContext,
        stopped: &AtomicBool,
    ) -> DeviceResult<()> {
        plan.action().validate()?;
        perform_events(self, plan.events(), context, stopped)
    }

    /// HS-4 (#402): a long tap or a swipe, the events its view planned.
    pub(super) fn input_gesture(
        &mut self,
        events: &[SegmentedSwipeEvent],
        context: &InputExecutionContext,
        stopped: &AtomicBool,
    ) -> DeviceResult<()> {
        perform_events(self, events, context, stopped)
    }

    /// Since 0.12.206: a gesture on the screen `screen` names, the events its view planned.
    pub(super) fn input_on_screen(
        &mut self,
        events: &[SegmentedSwipeEvent],
        screen: InputScreen,
        context: &InputExecutionContext,
        stopped: &AtomicBool,
    ) -> DeviceResult<()> {
        perform_on_screen(self, events, screen, context, stopped)
    }

    /// Since 0.12.206: the display the connection addresses now and its size ([`read_display`]).
    pub(super) fn input_screen(&mut self) -> DeviceResult<InputScreenState> {
        read_display(self)
    }

    /// HS-4 (#402): the reset.
    pub(super) fn input_reset(
        &mut self,
        context: &InputExecutionContext,
        stopped: &AtomicBool,
    ) -> DeviceResult<()> {
        reset_contact(self, context, stopped)
    }

    /// Since 0.12.190: the display a key or a text goes to ([`typing_display`]).
    pub(super) fn input_display(
        &mut self,
        on_frame: bool,
        context: &InputExecutionContext,
        stopped: &AtomicBool,
    ) -> DeviceResult<i32> {
        typing_display(self, on_frame, context, stopped)
    }

    /// The close's final up of a contact that may be down, under the close's fence and check.
    pub(super) fn close_input_contact(
        &mut self,
        authority: DeviceCloseAuthority,
        check: Option<&dyn InputOperationCheck>,
        stopped: &AtomicBool,
    ) -> DeviceResult<()> {
        match self.input.as_ref().map(|input| input.contact) {
            Some(Contact::MayBeDown) => {
                if authority.resource_close_witness().is_none() {
                    return Err(contact_unconfirmed(
                        "Nemu final up requires current fenced close",
                    ));
                }
                finger_up(
                    self,
                    check.ok_or_else(|| {
                        contact_unconfirmed("Nemu final up has no current close check")
                    })?,
                    stopped,
                )
            }
            Some(Contact::UpAttempted) => {
                Err(contact_unconfirmed("Nemu final up was not confirmed"))
            }
            _ => Ok(()),
        }
    }
}

/// HS-4 (#402): one native contact call of the Nemu input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NemuTouchCall {
    /// The finger down at a point: a press, or a move of the pressed finger.
    Down(i32, i32),
    /// The finger up.
    Up,
}

/// HS-4 (#402): what one Nemu touch needs of its connection: the paired input's state, the
/// display its native calls address and that display's size, the two native contact calls with
/// the vendor output around each, and the waits between events. The worker's state makes them on
/// the vendor library; the gate tests' fake device records them, with no library and no clock.
trait NemuTouchPort {
    /// The paired input's state; `None` on a capture-only connection.
    fn touch_input(&mut self) -> Option<&mut NemuInputState>;
    /// The display the native calls address.
    fn touch_display(&self) -> i32;
    /// #402 HS-5a: the display the native calls address from now on (`resolve_display`).
    fn touch_set_display(&mut self, display: i32);
    /// #402 HS-5a: the connection's main display, the one a capture-only session captures.
    fn touch_main_display(&self) -> i32;
    /// #402 HS-5a: asks Nemu for the display of the application's package, with the vendor
    /// output around the call: its id, negative when the package has none.
    fn touch_package_display(&mut self) -> DeviceResult<i32>;
    /// Resolves the application's display and reads its size, checking the input first.
    fn touch_resolution(
        &mut self,
        context: &InputExecutionContext,
        stopped: &AtomicBool,
    ) -> DeviceResult<(u32, u32)>;
    /// Since 0.12.206: the same with no input to check, as the open's resolution probe.
    fn touch_probe(&mut self) -> DeviceResult<(u32, u32)>;
    /// Looks the native call up; a call the library lacks fails before any check.
    fn touch_require(&self, call: NemuTouchCall) -> DeviceResult<()>;
    /// Redirects the vendor output for the native call that follows.
    fn touch_resume(&mut self) -> DeviceResult<()>;
    /// Makes the native call; its return code, 0 for success.
    fn touch_native(&mut self, call: NemuTouchCall) -> DeviceResult<i32>;
    /// Reads the vendor output of the native call that returned.
    fn touch_snapshot(&mut self) -> DeviceResult<()>;
    /// Waits `duration` between two events, checking the input throughout.
    fn touch_wait(
        &mut self,
        duration: Duration,
        check: &dyn InputOperationCheck,
        stopped: &AtomicBool,
    ) -> DeviceResult<()>;
}

impl NemuTouchPort for NemuIpcWorkerState {
    fn touch_input(&mut self) -> Option<&mut NemuInputState> {
        self.input.as_mut()
    }

    fn touch_display(&self) -> i32 {
        self.display_id
    }

    fn touch_set_display(&mut self, display: i32) {
        self.display_id = display;
    }

    fn touch_main_display(&self) -> i32 {
        self.input
            .as_ref()
            .map_or(self.display_id, |input| input.main_display)
    }

    fn touch_package_display(&mut self) -> DeviceResult<i32> {
        let query = unsafe { self.symbol::<GetDisplay>(b"nemu_get_display_id\0")? };
        let _: FingerDown = unsafe { self.symbol(b"nemu_input_event_finger_touch_down\0")? };
        let _: FingerUp = unsafe { self.symbol(b"nemu_input_event_finger_touch_up\0")? };
        let input = self.input.as_ref().ok_or_else(unsupported)?;
        // The application name stays owned by `self.input`; the redirection does not touch it.
        let application_id = input.application.application_id.as_ptr();
        let app_index = input.application.app_index.0;
        self.resume_vendor_stdio()?;
        let display = unsafe { query(self.connect_id, application_id, app_index) };
        self.record_vendor_stdio_snapshot()?;
        Ok(display)
    }

    fn touch_resolution(
        &mut self,
        context: &InputExecutionContext,
        stopped: &AtomicBool,
    ) -> DeviceResult<(u32, u32)> {
        self.probe_resolution_with_input(Some((context, stopped)))
    }

    fn touch_probe(&mut self) -> DeviceResult<(u32, u32)> {
        self.probe_resolution()
    }

    fn touch_require(&self, call: NemuTouchCall) -> DeviceResult<()> {
        match call {
            NemuTouchCall::Down(..) => {
                let _: FingerDown =
                    unsafe { self.symbol(b"nemu_input_event_finger_touch_down\0")? };
            }
            NemuTouchCall::Up => {
                let _: FingerUp = unsafe { self.symbol(b"nemu_input_event_finger_touch_up\0")? };
            }
        }
        Ok(())
    }

    fn touch_resume(&mut self) -> DeviceResult<()> {
        self.resume_vendor_stdio()
    }

    fn touch_native(&mut self, call: NemuTouchCall) -> DeviceResult<i32> {
        let (connect_id, display_id) = (self.connect_id, self.display_id);
        Ok(match call {
            NemuTouchCall::Down(x, y) => {
                let down: FingerDown =
                    unsafe { self.symbol(b"nemu_input_event_finger_touch_down\0")? };
                unsafe { down(connect_id, display_id, 1, x, y) }
            }
            NemuTouchCall::Up => {
                let up: FingerUp = unsafe { self.symbol(b"nemu_input_event_finger_touch_up\0")? };
                unsafe { up(connect_id, display_id, 1) }
            }
        })
    }

    fn touch_snapshot(&mut self) -> DeviceResult<()> {
        self.record_vendor_stdio_snapshot()
    }

    fn touch_wait(
        &mut self,
        duration: Duration,
        check: &dyn InputOperationCheck,
        stopped: &AtomicBool,
    ) -> DeviceResult<()> {
        input_wait(duration, check, stopped)
    }
}

/// #402 HS-5a (design `model-hs5.md` §4.1): looks the display of the application's package up
/// (`touch_package_display`) and selects the display the paired session addresses from then on
/// ([`nemu_paired_display`]): the package's display when it has one (D1), else the main display
/// (D2), which fails nothing. D3: a display other than the last one, or the same number from the
/// other source (the main display 0, then the package's display 0), invalidates the geometry of
/// every earlier frame (`NemuInputState::invalidate`), so no touch is decided on a frame of
/// another display. A lookup that fails invalidates it too. A capture-only connection resolves
/// nothing. Every capture, every resolution probe and every touch resolves first (D4).
fn resolve_display<P: NemuTouchPort>(
    port: &mut P,
    context: Option<(&InputExecutionContext, &AtomicBool)>,
) -> DeviceResult<()> {
    if port.touch_input().is_none() {
        return Ok(());
    }
    if let Some((context, stopped)) = context {
        input_check(context.check.as_ref(), InputCheckPhase::Continue, stopped)?;
    }
    let main = port.touch_main_display();
    let chosen = port.touch_package_display().and_then(|package| {
        let source = if package >= 0 {
            DisplaySource::Package
        } else {
            DisplaySource::Main
        };
        nemu_paired_display(package, main).map(|display| (display, source))
    });
    let input = port.touch_input().ok_or_else(unsupported)?;
    let (display, source) = match chosen {
        Ok(chosen) => chosen,
        Err(error) => return merge_input_snapshot(Err(error), input.invalidate()),
    };
    if input.display.is_some_and(|previous| previous != display)
        || input.source.is_some_and(|previous| previous != source)
    {
        input.invalidate()?;
    }
    input.display = Some(display);
    input.source = Some(source);
    port.touch_set_display(display);
    Ok(())
}

/// One contact through `events` on the frame `context` names (§4.2 items 4 and 5): the frame's
/// geometry fence first, then a deadline that covers the whole gesture and the final lift, then
/// the events, a press or a move each a finger down at its point. A failure while the finger may
/// be down lifts it once more.
fn perform_events<P: NemuTouchPort>(
    port: &mut P,
    events: &[SegmentedSwipeEvent],
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<()> {
    let size = frame_fence(port, context, stopped)?;
    perform_within(port, events, size, context, stopped)
}

/// Since 0.12.206: one contact through `events` on the screen `screen` names: the screen fence in
/// the place of the frame's, then everything as [`perform_events`].
fn perform_on_screen<P: NemuTouchPort>(
    port: &mut P,
    events: &[SegmentedSwipeEvent],
    screen: InputScreen,
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<()> {
    let size = screen_fence(port, screen, context, stopped)?;
    perform_within(port, events, size, context, stopped)
}

/// What both fences let through: the events on a display of `width` x `height`, every point in
/// it, under the deadline.
fn perform_within<P: NemuTouchPort>(
    port: &mut P,
    events: &[SegmentedSwipeEvent],
    (width, height): (u32, u32),
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<()> {
    let mut delay = Duration::ZERO;
    for event in events {
        let milliseconds = match event {
            SegmentedSwipeEvent::Down(point) | SegmentedSwipeEvent::Move { point, .. } => {
                if point.0 < 0 || point.1 < 0 || point.0 as u32 >= width || point.1 as u32 >= height
                {
                    return Err(DeviceError::fatal(
                        "Nemu input point is outside the source frame",
                    ));
                }
                match event {
                    SegmentedSwipeEvent::Move {
                        delay_before_ms, ..
                    } => *delay_before_ms,
                    _ => 0,
                }
            }
            SegmentedSwipeEvent::Hold(ms) => *ms,
            SegmentedSwipeEvent::Up => 0,
        };
        delay = delay
            .checked_add(Duration::from_millis(milliseconds))
            .ok_or_else(unsupported)?;
    }
    cover_deadline(port, delay, context, stopped)?;
    let result = run_events(port, events, delay, context, stopped);
    let unreleased = result.is_err()
        && port
            .touch_input()
            .is_some_and(|input| input.contact == Contact::MayBeDown);
    match result {
        Err(primary) if unreleased => match finger_up(port, context.check.as_ref(), stopped) {
            Ok(()) => Err(primary),
            Err(secondary) => Err(primary
                .merge_resource_cleanup(secondary)
                .with_resource_quiescence(DeviceResourceQuiescence::Unconfirmed, 1)),
        },
        result => result,
    }
}

/// The frame `context` names, as every input on a frame meets it (§4.2 item 4): the input's check,
/// the committed frame's geometry against the display's now (its owner, its display generation,
/// its display and its size; a frame of another invalidates the geometry of every earlier frame)
/// and no contact left unresolved. The frame's size.
fn frame_fence<P: NemuTouchPort>(
    port: &mut P,
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<(u32, u32)> {
    input_check(context.check.as_ref(), InputCheckPhase::Continue, stopped)?;
    let geometry = context
        .geometry
        .as_ref()
        .ok_or_else(|| DeviceError::fatal("Nemu input requires the committed source frame"))?;
    let (width, height) = port.touch_resolution(context, stopped)?;
    let display_id = port.touch_display();
    let input = port.touch_input().ok_or_else(unsupported)?;
    if !Arc::ptr_eq(&input.owner, &geometry.owner)
        || input.generation != geometry.generation
        || display_id != geometry.display_id
        || (width, height) != geometry.dimensions()
    {
        input.invalidate()?;
        return Err(context.check.stale_frame(DeviceError::fatal(
            "Nemu input frame target or geometry changed",
        )));
    }
    if matches!(input.contact, Contact::MayBeDown | Contact::UpAttempted) {
        return Err(contact_unconfirmed("Nemu input contact is unresolved"));
    }
    Ok((width, height))
}

/// Since 0.12.206: the screen `screen` names, as an input on it meets it: the input's check, no
/// contact left unresolved, then the display the session addresses and its size, asked now as
/// before every touch. Another screen presses nothing and leaves the session open, its frames as
/// they were ([`DeviceError::with_input_screen_change`]). The screen's size.
fn screen_fence<P: NemuTouchPort>(
    port: &mut P,
    screen: InputScreen,
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<(u32, u32)> {
    input_check(context.check.as_ref(), InputCheckPhase::Continue, stopped)?;
    let contact = port.touch_input().ok_or_else(unsupported)?.contact;
    if matches!(contact, Contact::MayBeDown | Contact::UpAttempted) {
        return Err(contact_unconfirmed("Nemu input contact is unresolved"));
    }
    let size = port.touch_resolution(context, stopped)?;
    match screen.changed(screen_state(port, size)) {
        Some(change) => Err(DeviceError::transient(
            "the Nemu display is not the screen the input is for",
        )
        .with_input_screen_change(change)),
        None => Ok(size),
    }
}

/// Since 0.12.206: the screen's read: the display `port` addresses now, looked up as before every
/// capture and every touch, and its size. Nothing is pressed.
fn read_display<P: NemuTouchPort>(port: &mut P) -> DeviceResult<InputScreenState> {
    let size = port.touch_probe()?;
    Ok(screen_state(port, size))
}

/// Since 0.12.206: the display `port` addresses, just resolved, of `size`.
fn screen_state<P: NemuTouchPort>(port: &P, (width, height): (u32, u32)) -> InputScreenState {
    InputScreenState {
        width,
        height,
        rotation: None,
        display_id: u32::try_from(port.touch_display()).ok(),
        main_display: port.touch_display() == VIDEO_DISPLAY,
    }
}

/// Since 0.12.190: the display a key or a text goes to: the one the session addresses now, looked up
/// as every capture and every touch looks it up ([`resolve_display`]). `on_frame` (the back key)
/// holds it to its step's frame first, as a touch is held ([`frame_fence`]). A display that cannot
/// be looked up, or that answers no size, fails as it fails a touch.
fn typing_display<P: NemuTouchPort>(
    port: &mut P,
    on_frame: bool,
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<i32> {
    if on_frame {
        frame_fence(port, context, stopped)?;
    } else {
        port.touch_resolution(context, stopped)?;
    }
    Ok(port.touch_display())
}

/// The input's deadline covers `delay`, the waits of what it presses, together with the reserve
/// of the final up (§4.2 item 5).
fn cover_deadline<P: NemuTouchPort>(
    port: &mut P,
    delay: Duration,
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<()> {
    let input = port.touch_input().ok_or_else(unsupported)?;
    let reserve = input
        .config
        .shutdown_timeout
        .min(input.config.command_timeout);
    if delay.checked_add(reserve).ok_or_else(unsupported)?
        >= input_check(context.check.as_ref(), InputCheckPhase::Continue, stopped)?
    {
        // A window that already lacks the gesture's own time can report a
        // definite refusal. Keep the native deadline and lift reserve intact.
        context.check.before_press(Some(delay))?;
        return Err(DeviceError::fatal(
            "Nemu input deadline cannot cover the gesture and final up",
        ));
    }
    Ok(())
}

/// The events of one contact in order, each checked before it (§4.2 item 5).
fn run_events<P: NemuTouchPort>(
    port: &mut P,
    events: &[SegmentedSwipeEvent],
    planned: Duration,
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<()> {
    let check = context.check.as_ref();
    for event in events {
        match event {
            SegmentedSwipeEvent::Down((x, y)) => {
                finger_down(port, *x, *y, planned, context, stopped)?
            }
            SegmentedSwipeEvent::Move {
                point: (x, y),
                delay_before_ms,
            } => {
                port.touch_wait(Duration::from_millis(*delay_before_ms), check, stopped)?;
                finger_down(port, *x, *y, planned, context, stopped)?;
            }
            SegmentedSwipeEvent::Hold(ms) => {
                port.touch_wait(Duration::from_millis(*ms), check, stopped)?;
            }
            SegmentedSwipeEvent::Up => finger_up(port, check, stopped)?,
        }
    }
    Ok(())
}

fn finger_down<P: NemuTouchPort>(
    port: &mut P,
    x: i32,
    y: i32,
    planned: Duration,
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<()> {
    let call = NemuTouchCall::Down(x, y);
    port.touch_require(call)?;
    input_check(context.check.as_ref(), InputCheckPhase::Continue, stopped)?;
    let first = port.touch_input().ok_or_else(unsupported)?.contact != Contact::MayBeDown;
    port.touch_resume()?;
    // The process-wide vendor gate can wait. Check the original window after
    // that wait, and always give the gate back even when no contact was made.
    if first {
        let ready = if stopped.load(Ordering::Acquire) {
            Err(contact_unconfirmed("Nemu input receipt is unconfirmed"))
        } else {
            context.check.before_press(Some(planned))
        };
        if let Err(refusal) = ready {
            return merge_input_snapshot(Err(refusal), port.touch_snapshot());
        }
    }
    port.touch_input().ok_or_else(unsupported)?.contact = Contact::MayBeDown;
    let native = port.touch_native(call).and_then(|result| {
        if result == 0 {
            Ok(())
        } else {
            Err(DeviceError::fatal(format!(
                "Nemu finger down failed with code {result}"
            )))
        }
    });
    merge_input_snapshot(native, port.touch_snapshot())
}

fn finger_up<P: NemuTouchPort>(
    port: &mut P,
    check: &dyn InputOperationCheck,
    stopped: &AtomicBool,
) -> DeviceResult<()> {
    port.touch_require(NemuTouchCall::Up)?;
    input_check(check, InputCheckPhase::FinalUp, stopped)?;
    port.touch_input().ok_or_else(unsupported)?;
    // Workflow #191 H: the contact is released even when its output cannot be captured;
    // that failure is reported with the snapshot's.
    let resumed = port.touch_resume();
    port.touch_input().ok_or_else(unsupported)?.contact = Contact::UpAttempted;
    let native = match port.touch_native(NemuTouchCall::Up) {
        Ok(0) => {
            if let Some(input) = port.touch_input() {
                input.contact = Contact::Released;
            }
            Ok(())
        }
        Ok(result) => Err(contact_unconfirmed(&format!(
            "Nemu finger up failed with code {result}"
        ))),
        Err(error) => Err(error.with_resource_quiescence(DeviceResourceQuiescence::Unconfirmed, 1)),
    };
    merge_input_snapshot(merge_input_snapshot(native, resumed), port.touch_snapshot())
}

/// HS-4 (#402, §4.4): the reset. A contact whose lift was not confirmed (pressed, or lifted
/// without a confirmed answer) is lifted once, under the input's check; any other contact is left
/// as it is and nothing is called. It reads no frame and no display, so `context` needs no
/// geometry.
fn reset_contact<P: NemuTouchPort>(
    port: &mut P,
    context: &InputExecutionContext,
    stopped: &AtomicBool,
) -> DeviceResult<()> {
    let contact = port.touch_input().ok_or_else(unsupported)?.contact;
    if matches!(contact, Contact::MayBeDown | Contact::UpAttempted) {
        finger_up(port, context.check.as_ref(), stopped)?;
    }
    Ok(())
}

fn contact_unconfirmed(message: &str) -> DeviceError {
    DeviceError::fatal(message).with_resource_quiescence(DeviceResourceQuiescence::Unconfirmed, 1)
}

fn merge_input_snapshot(native: DeviceResult<()>, snapshot: DeviceResult<()>) -> DeviceResult<()> {
    match (native, snapshot) {
        (Err(primary), Err(secondary)) => Err(primary.merge_resource_cleanup(secondary)),
        (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
        (Ok(()), Ok(())) => Ok(()),
    }
}

pub(super) fn input_check(
    check: &dyn InputOperationCheck,
    phase: InputCheckPhase,
    stopped: &AtomicBool,
) -> DeviceResult<Duration> {
    if stopped.load(Ordering::Acquire) {
        return Err(contact_unconfirmed("Nemu input receipt is unconfirmed"));
    }
    let remaining = check.check(phase).inspect_err(|_| {
        if matches!(phase, InputCheckPhase::FinalUp) {
            stopped.store(true, Ordering::Release);
        }
    })?;
    if remaining.is_zero() {
        return Err(contact_unconfirmed("Nemu input deadline expired"));
    }
    Ok(remaining)
}

fn input_wait(
    duration: Duration,
    check: &dyn InputOperationCheck,
    stopped: &AtomicBool,
) -> DeviceResult<()> {
    let end = Instant::now()
        .checked_add(duration)
        .ok_or_else(unsupported)?;
    loop {
        let remaining = input_check(check, InputCheckPhase::Continue, stopped)?;
        let delay = end.saturating_duration_since(Instant::now());
        if delay.is_zero() {
            return Ok(());
        }
        if delay >= remaining {
            return Err(DeviceError::fatal(
                "Nemu input wait exceeds the original deadline",
            ));
        }
        thread::sleep(delay.min(Duration::from_millis(16)));
    }
}

/// The one `MuMuManager.exe` under a MuMu root (`nx_main`, or the legacy `shell`).
fn mumu_manager_in_root(root: &Path) -> DeviceResult<std::path::PathBuf> {
    let candidates = [
        root.join("nx_main/MuMuManager.exe"),
        root.join("shell/MuMuManager.exe"),
    ];
    let mut managers = candidates.into_iter().filter(|path| path.is_file());
    match (managers.next(), managers.next()) {
        (Some(manager), None) => Ok(manager),
        _ => Err(DeviceError::fatal(
            "Nemu input requires one matching MuMuManager installation",
        )),
    }
}

/// #503 NEMU-VER: the bound of the `MuMuManager version` output the Nemu input reads.
const INPUT_VERSION_OUTPUT_BYTES: usize = 4096;
/// #503 NEMU-VER: how much of that output a failure's text keeps, as a shape error of
/// `mumu_manager` keeps of a document.
const INPUT_VERSION_EXCERPT_BYTES: usize = 512;

/// #503 NEMU-VER: one `MuMuManager version` read of the installation a paired Nemu open of
/// `capture` resolves (as [`NemuIpcSession::open`] resolves it), bounded by `timeout` (the
/// instance's adb command timeout): the version, when the Nemu input accepts it. A failure of the
/// read names which way its answer could not be used
/// ([`DeviceError::manager_version_failure`]); a configuration the paired open refuses, or an
/// installation the capture does not resolve, fails as the open fails, naming none. Reads once:
/// whether to read again, and when, is the caller's.
pub fn read_nemu_input_version(
    capture: &CaptureBackendConfig,
    timeout: Duration,
) -> DeviceResult<crate::MumuManagerVersion> {
    if capture.requested != CaptureBackendChoice::NemuIpc || timeout.is_zero() {
        return Err(DeviceError::fatal(
            "Nemu paired session configuration is invalid",
        ));
    }
    let capture = prepare_capture_backend_config(capture.clone())?;
    let root = capture
        .nemu
        .nemu_folder
        .as_ref()
        .ok_or_else(|| DeviceError::fatal("Nemu input installation identity is missing"))?;
    require_input_version(root, timeout)
}

/// The output of a `MuMuManager version` read as a failure's text keeps it: at most
/// [`INPUT_VERSION_EXCERPT_BYTES`], cut at a character, `...` after a cut.
fn input_version_excerpt(output: &str) -> String {
    if output.len() <= INPUT_VERSION_EXCERPT_BYTES {
        return output.to_owned();
    }
    let mut end = INPUT_VERSION_EXCERPT_BYTES;
    while !output.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &output[..end])
}

/// One `MuMuManager version` read through the one `MuMuManager.exe` under `root`. #503 NEMU-VER:
/// each way it can fail names its [`crate::ManagerVersionProblem`] (with the exit code of a
/// program that exited with an error), and a failure of the answer keeps the output in its text.
fn require_input_version(
    root: &Path,
    timeout: Duration,
) -> DeviceResult<crate::MumuManagerVersion> {
    use crate::ManagerVersionProblem as Problem;
    let failed = |error: DeviceError, problem: Problem, exit_code: Option<i32>| {
        error.with_manager_version_failure(crate::ManagerVersionFailure::once(problem, exit_code))
    };
    let manager =
        mumu_manager_in_root(root).map_err(|error| failed(error, Problem::LaunchFailed, None))?;
    let manager = manager.as_path();
    let program = manager.to_str().ok_or_else(|| {
        failed(
            DeviceError::fatal("MuMuManager path is not valid Unicode"),
            Problem::LaunchFailed,
            None,
        )
    })?;
    let directory = manager
        .parent()
        .ok_or_else(|| failed(unsupported(), Problem::LaunchFailed, None))?;
    let output =
        crate::adb::run_text_in_directory_with_timeout(program, &["version"], timeout, directory)
            .map_err(|error| {
            let (problem, exit_code) = match (error.wait_expired(), error.adb_command()) {
                (Some(crate::DeviceWaitExpired::Command), _) => (Problem::Timeout, None),
                (_, Some(command)) => (Problem::ExitNonzero, command.exit_code),
                _ => (Problem::LaunchFailed, None),
            };
            failed(error, problem, exit_code)
        })?;
    let excerpt = input_version_excerpt(&output.stdout);
    let refused = |error: DeviceError, problem: Problem| {
        failed(error.input_parameter_failure(), problem, None)
    };
    if output.stdout_lossy_decode || output.stdout.len() > INPUT_VERSION_OUTPUT_BYTES {
        return Err(refused(
            DeviceError::fatal(format!(
                "MuMuManager version output is invalid ({} bytes): {excerpt}",
                output.stdout.len()
            )),
            Problem::OutputInvalid,
        ));
    }
    let value: serde_json::Value = serde_json::from_str(&output.stdout).map_err(|error| {
        refused(
            DeviceError::fatal(format!(
                "MuMuManager version JSON is invalid: {error}; output: {excerpt}"
            )),
            Problem::JsonInvalid,
        )
    })?;
    let version = value
        .get("version")
        .and_then(serde_json::Value::as_str)
        .and_then(crate::MumuManagerVersion::parse)
        .ok_or_else(|| {
            refused(
                unsupported().with_message(format!(
                    "MuMuManager version answered no four-part version; output: {excerpt}"
                )),
                Problem::VersionMissing,
            )
        })?;
    if version < crate::MUMU_MANAGER_MINIMUM_VERSION {
        return Err(refused(
            DeviceError::fatal(format!(
                "Nemu input requires MuMuManager version {} or later; it answered {version}",
                crate::MUMU_MANAGER_MINIMUM_VERSION
            )),
            Problem::BelowMinimum,
        ));
    }
    Ok(version)
}
