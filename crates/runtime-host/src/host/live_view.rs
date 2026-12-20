// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S2 (since 0.12.182; `runtime-client` 34, `actingd-config` 61;
//! the owner's direction that the console shows a device's screen live, in memory only; the
//! coordinator's rulings of 12-20, and of 12-20 on S2; `contracts/live-view.md`): the hub. It
//! serves the four requests of a view, keeps the table of views in memory and gives each view one
//! writer thread, which copies the frames the device's sessions take into the view's shared memory
//! surface (`actingcommand-live-view-surface`).
//!
//! - **One view, one device** (the rulings of 12-20, item 8). `OpenLiveView` names any application
//!   of the device; the view's mailbox is subscribed to the frame tap of every application of the
//!   device (`ExecutionKernel::frame_tap`), so a frame any of their sessions takes reaches the
//!   view, and its slot names the session's alias.
//! - **Nothing is recorded or kept.** No request of a view writes a record; a frame goes from the
//!   tap's mailbox, resampled to RGBA8, into the surface and nowhere else: no file, frame store,
//!   artifact, record or log. The table lives in memory and ends with the Runtime. The daemon's log
//!   has one line at each open and end of a view (`live_view_surface_mapped`,
//!   `live_view_surface_released`): how many views are open and the bytes their surfaces map,
//!   numbers alone (the rulings on S2, item 3).
//! - **The spares** (the rulings on S2, item 1). A session's worker copies a frame only into a
//!   spare frame its view's mailbox holds; the open and then the writer make them, sized by the
//!   largest latest frame of the device's applications (`FrameMailbox::keep_ready`), and a frame
//!   the writer has written goes back to them (`TappedFrame::give_back`).
//! - **The state** (`contracts/live-view.md`, "The words of a view"), read at each wake of the
//!   writer and at each request: `paused` `instance_fenced` while an application of the device is
//!   fenced, `device_lent` while one is lent, `host_busy` while the frames a second the device's
//!   performance level allows (`live_view.fps_by_level`) are 0; otherwise `following_work` while a
//!   lease holds the device, else `paused` `backend_not_streaming` (no work holds it and nothing is
//!   taken for the view in this slice). A pause means the view's own source gives nothing; a frame
//!   another reader takes meanwhile (an observation, a monitor probe) is still shown, within the
//!   cap (the rulings on S2, item 6), so only `host_busy`'s cap of 0 shows none.
//! - **The cap.** The view takes one frame each time its mailbox's gate is open; the writer opens
//!   the gate again once a second divided by the cap has passed since the frame it wrote. The cap
//!   is the request's `max_fps`, or the level's when that is lower (`performance_level`).
//! - **The answer's sizes and backend.** An original view is sized by the latest frame any session
//!   of the device took since the Runtime started, which every session notes with or without a
//!   view (the rulings on S2, item 5). `capture_backend` is the backend the named application's
//!   session uses, read off its latest frame as a run's record names it, or, before its first, the
//!   one its session's open selects (item 4).
//! - **The lease.** A view ends `expired` once the Runtime clock passes its lease unrenewed,
//!   `connection_closed` when the connection that opened it closes (`cleanup_connection`),
//!   `closed` by `CloseLiveView`, `instance_removed` once the application it named is removed,
//!   `geometry_outgrew` when a frame needs more than a slot holds, `runtime_stopping` at the
//!   shutdown and `internal_failure` when its mailbox, its spares, its writer or its thread failed.
//!   Only the connection that opened a view renews or closes it; another one's request finds it
//!   unknown (item 8). An ended view is told to `LiveViewStatus` until the connection that opened
//!   it closes.
//!
//! A view's failure ends that view alone: the frames, answers and records of the work, every
//! other view and the Runtime go on.
//!
//! **Locks** (the rulings on S2, item 10). Every lock of the host a view reads (the registry, the
//! instance table, fences, lends, the performance directives, the scheduler) is taken alone, each
//! released before the next and before any lock below. The table lock is not a leaf: an open holds
//! it while it subscribes the view's mailbox to the device's tap points (each point's list of
//! mailboxes, a leaf) and, when the view's writer does not start, while it ends the view (the
//! view's state lock, then the mailbox's own locks). A view's state lock is taken with no table
//! lock held, and under it only the mailbox's own locks (its slot and its spares, leaves). An end
//! takes the view's state lock and releases it, then the tap points' lists and the mailbox's
//! locks, then the state lock again, then the table lock. The writer threads' list is taken alone.
//! No path takes the table lock under any of these, so no two of them wait on each other.

use super::*;
use crate::codes::{HostCode, LiveViewCode, LiveViewSurfaceStep};
use crate::time::RuntimeClockSample;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::{
    CaptureBackendName, CaptureExtent, EmulatorCapability, EmulatorCapabilityImplementation,
    LIVE_VIEW_LAYOUT, LIVE_VIEW_SLOTS, LiveViewClosed, LiveViewEdge, LiveViewEnd,
    LiveViewFpsCapReason, LiveViewOpened, LiveViewPause, LiveViewRenewed, LiveViewRequest,
    LiveViewSource, LiveViewState, LiveViewStatusEntry, LiveViewStatusRead, LiveViewSurface,
    PerformanceControlLevel, RuntimeCaptureBackend,
};
use actingcommand_device::{CaptureBackendChoice, PixelFormat};
use actingcommand_execution_kernel::{
    FrameMailbox, FrameTapPoint, LatestFrame, TappedFrame, TappedGeometry,
};
use actingcommand_runtime_config::LiveViewConfig;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, UNIX_EPOCH};

/// The longest a view's writer sleeps without a frame: its heartbeat and its checks of the
/// lease and the state. An implementation detail, not a bound of the view.
const WAKE_INTERVAL: Duration = Duration::from_millis(250);
/// The ended views a connection is still told, the newest kept.
const ENDED_KEPT_PER_CONNECTION: usize = 8;
/// Where the frames of this slice come from: the work's (and every other reader's) own.
const SOURCE: LiveViewSource = LiveViewSource::Work;

/// The hub's memory (a field of the host): the table of views and the writer threads.
#[derive(Default)]
pub(super) struct LiveViews {
    table: Mutex<ViewTable>,
    /// The writer threads not joined yet.
    threads: Mutex<Vec<JoinHandle<()>>>,
}

/// The views, open and ended.
#[derive(Default)]
struct ViewTable {
    /// The last view id handed out; ids start at 1 and never repeat within a start.
    last_id: u64,
    open: BTreeMap<u64, Arc<View>>,
    /// Ended views, told to `LiveViewStatus` until their connection closes.
    ended: BTreeMap<u64, Arc<View>>,
    /// Set by the shutdown: no view opens any more.
    stopping: bool,
}

impl ViewTable {
    /// The daemon's line `code` of the views open now: how many (`count`) and the bytes their
    /// surfaces map (`mapped_bytes`), numbers alone.
    fn memory_line(&self, code: LiveViewCode) -> Outcome {
        let views = u64::try_from(self.open.len()).unwrap_or(u64::MAX);
        let bytes = self
            .open
            .values()
            .map(|view| view.mapped_bytes)
            .fold(0, u64::saturating_add);
        Outcome::new(code).count(views).mapped_bytes(bytes)
    }
}

/// What a view's state says, besides its counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    FollowingWork,
    Paused(LiveViewPause),
    Ended(LiveViewEnd),
}

/// The status a view's surface shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ShownStatus {
    phase: Phase,
    fps_cap: u32,
    fps_cap_reason: LiveViewFpsCapReason,
    level: PerformanceControlLevel,
}

/// The largest picture a surface's slots hold.
#[derive(Debug, Clone, Copy)]
enum SurfaceBound {
    Extent { width: u32, height: u32 },
    LongestEdge(u32),
}

/// Why a surface or its writer could not be made: the step that failed, the native detail, and
/// the system's error code when a call refused.
struct SurfaceRefusal {
    step: LiveViewSurfaceStep,
    detail: String,
    os_error: Option<u32>,
}

/// Why a frame was not written.
enum WriteRefusal {
    /// It needs more than a slot holds (`geometry_outgrew`).
    Outgrew,
    /// Anything else (`internal_failure`).
    Failed,
}

/// One frame resampled for a view: RGBA8, top row first.
struct ScaledFrame {
    session_alias: String,
    captured_at_unix_ms: u64,
    written_at_unix_ms: u64,
    device: CaptureExtent,
    image: CaptureExtent,
    /// Device pixels per picture pixel: numerator and denominator.
    scale: (u32, u32),
    geometry: Option<TappedGeometry>,
    pixels: Vec<u8>,
}

/// One view.
struct View {
    id: u64,
    connection_id: ConnectionId,
    /// The application `OpenLiveView` named, and its id.
    instance_alias: String,
    instance_id: InstanceId,
    /// The tap points of the device's applications, which the mailbox is subscribed to.
    taps: Vec<Arc<FrameTapPoint>>,
    mailbox: Arc<FrameMailbox>,
    request: LiveViewRequest,
    settings: LiveViewConfig,
    mapped_bytes: u64,
    state: Mutex<ViewState>,
}

/// A view's own state.
struct ViewState {
    /// `None` once the view ended (the surface was ended and given up).
    surface: Option<surface::ViewSurface>,
    shown: ShownStatus,
    expires_at_unix_ms: u64,
    /// When, on the Runtime's monotonic clock, the cap lets the next frame in.
    next_frame_at_monotonic_ms: u64,
    delivered: u64,
    dropped: u64,
    last_frame_unix_ms: Option<u64>,
}

/// What a view's state follows, read from the host before the view's lock is taken.
struct Conditions {
    /// Why the view's own source gives nothing beyond the device's being idle: fenced, lent or no
    /// frames at the level.
    pause: Option<LiveViewPause>,
    level: PerformanceControlLevel,
    level_cap: u32,
    /// A lease holds the device.
    working: bool,
    /// The application the view named is no longer registered.
    removed: bool,
}

fn denied(error: RuntimeHostError) -> RequestFailure {
    RequestFailure::request(error, RuntimeReceiptState::Denied, None)
}

/// A failure of the host's own reads under a view's request: the request alone fails, and the
/// Runtime and every other view go on.
fn failed(error: RuntimeHostError) -> RequestFailure {
    RequestFailure::request(error, RuntimeReceiptState::Failed, None)
}

fn refusal(code: LiveViewCode, operation: ContractLocation) -> RuntimeHostError {
    RuntimeHostError::request(code, operation, RuntimeErrorCode::InvalidRequest)
}

/// `live_view_unknown` at `operation`.
fn unknown(operation: ContractLocation) -> RequestFailure {
    denied(refusal(LiveViewCode::Unknown, operation))
}

/// `runtime_stopping`: the shutdown began, and no view opens.
fn stopping() -> RequestFailure {
    denied(RuntimeHostError::request(
        HostCode::RuntimeStopping,
        ContractLocation::LiveViewOpen,
        RuntimeErrorCode::RuntimeUnavailable,
    ))
}

/// `live_view_surface_failed` with the step that failed (`live_view_surface_step`, the rulings
/// on S2, item 10), and the system's error code when a call refused.
fn surface_failed(refused: SurfaceRefusal) -> RequestFailure {
    let SurfaceRefusal {
        step,
        detail,
        os_error,
    } = refused;
    denied(
        RuntimeHostError::request(
            LiveViewCode::SurfaceFailed,
            ContractLocation::LiveViewOpen,
            RuntimeErrorCode::RuntimeUnavailable,
        )
        .with_native_detail(detail)
        .with_outcome_values(|outcome| {
            let outcome = outcome.live_view_surface_step(step);
            match os_error {
                Some(os_error) => outcome.os_error(os_error),
                None => outcome,
            }
        }),
    )
}

/// The cap a view is held to and why: the request's rate, or the level's when that is lower.
fn cap_of(request: &LiveViewRequest, level_cap: u32) -> (u32, LiveViewFpsCapReason) {
    if level_cap < request.max_fps {
        (level_cap, LiveViewFpsCapReason::PerformanceLevel)
    } else {
        (request.max_fps, LiveViewFpsCapReason::Requested)
    }
}

/// The status `conditions` give a view of `request`.
fn shown_of(conditions: &Conditions, request: &LiveViewRequest) -> ShownStatus {
    let phase = match conditions.pause {
        Some(pause) => Phase::Paused(pause),
        None if conditions.working => Phase::FollowingWork,
        None => Phase::Paused(LiveViewPause::BackendNotStreaming),
    };
    let (fps_cap, fps_cap_reason) = cap_of(request, conditions.level_cap);
    ShownStatus {
        phase,
        fps_cap,
        fps_cap_reason,
        level: conditions.level,
    }
}

/// The milliseconds between two frames at `fps_cap` frames a second, rounded up so the cap holds.
fn frame_interval_ms(fps_cap: u32) -> u64 {
    1_000_u64.div_ceil(u64::from(fps_cap.max(1)))
}

/// The answer's word for the backend that gave a frame; `None` for a simulation's fixture, which
/// no answer names.
const fn runtime_backend(backend: CaptureBackendName) -> Option<RuntimeCaptureBackend> {
    Some(match backend {
        CaptureBackendName::FixtureSimulation => return None,
        CaptureBackendName::AdbScreencap => RuntimeCaptureBackend::AdbScreencap,
        CaptureBackendName::AdbScreencapEncode => RuntimeCaptureBackend::AdbScreencapEncode,
        CaptureBackendName::AdbScreencapRawGzip => RuntimeCaptureBackend::AdbScreencapRawGzip,
        CaptureBackendName::DroidcastRaw => RuntimeCaptureBackend::DroidcastRaw,
        CaptureBackendName::NemuIpc => RuntimeCaptureBackend::NemuIpc,
        CaptureBackendName::Scrcpy => RuntimeCaptureBackend::Scrcpy,
        CaptureBackendName::AcibScreenCapture => RuntimeCaptureBackend::AcibScreenCapture,
        CaptureBackendName::Acipb => RuntimeCaptureBackend::Acipb,
    })
}

/// The backend an open of a capture named `word` selects: a backend's own word, or a
/// configuration's choice as the device crate's open resolves it (`adb` selects `adb_screencap`).
/// An automatic choice selects none before it runs.
fn backend_named(word: &str) -> Option<RuntimeCaptureBackend> {
    if let Ok(backend) = serde_json::from_value(serde_json::Value::String(word.to_owned())) {
        return Some(backend);
    }
    match CaptureBackendChoice::parse(word).ok()? {
        CaptureBackendChoice::Adb => Some(RuntimeCaptureBackend::AdbScreencap),
        CaptureBackendChoice::DroidcastRaw => Some(RuntimeCaptureBackend::DroidcastRaw),
        CaptureBackendChoice::NemuIpc => Some(RuntimeCaptureBackend::NemuIpc),
        CaptureBackendChoice::Scrcpy => Some(RuntimeCaptureBackend::Scrcpy),
        CaptureBackendChoice::Acipb => Some(RuntimeCaptureBackend::Acipb),
        CaptureBackendChoice::Auto | CaptureBackendChoice::AutoFastest => None,
    }
}

/// The capture backend a view of an application names (the rulings on S2, item 4): the one its
/// session uses, read off the latest frame the session took (`latest`), the very backend a run's
/// record names for its frames; before the session's first frame, the one its session's open
/// selects: its capability table's frame row (an iOS handset's `acib_screen_capture` included),
/// else its configuration's choice. `None` when it gives a view no frame it can name: a
/// simulation's fixture, a frame row this build does not implement, or no backend named.
fn view_capture_backend(
    latest: Option<LatestFrame>,
    resolved: &crate::ResolvedExecutionInstance,
) -> Option<RuntimeCaptureBackend> {
    if let Some(latest) = latest {
        return runtime_backend(latest.backend);
    }
    if let Some(capabilities) = resolved.capabilities() {
        // The row as the registry selected it: its availability is not verified before an open
        // (`unverified`), and only an implementation this build lacks gives no frame.
        let row = capabilities.evidence(EmulatorCapability::CaptureFrame);
        if row.implementation() != Some(EmulatorCapabilityImplementation::Supported) {
            return None;
        }
        return backend_named(row.evidence_ref());
    }
    backend_named(&resolved.configuration()?.capture_backend)
}

/// The latest frame any of `taps` noted since the Runtime started.
fn device_latest(taps: &[Arc<FrameTapPoint>]) -> Option<LatestFrame> {
    taps.iter()
        .filter_map(|tap| tap.latest())
        .max_by_key(|latest| latest.number)
}

/// The bytes a spare frame of a view of `taps` holds: the largest latest frame among them, so a
/// frame of any of the device's applications fits; `None` before any took a frame.
fn spare_bytes(taps: &[Arc<FrameTapPoint>]) -> Option<usize> {
    taps.iter()
        .filter_map(|tap| tap.latest())
        .filter_map(|latest| latest.spare_bytes())
        .max()
}

fn greatest_common_divisor(mut first: u32, mut second: u32) -> u32 {
    while second != 0 {
        (first, second) = (second, first % second);
    }
    first.max(1)
}

/// The picture of a `width` × `height` frame whose longest edge may be at most `max_edge`, never
/// scaled up: its width, its height and the scale (device pixels per picture pixel).
fn fitted(width: u32, height: u32, max_edge: u32) -> (u32, u32, (u32, u32)) {
    let longest = width.max(height);
    if longest <= max_edge {
        return (width, height, (1, 1));
    }
    let side = |length: u32| {
        let scaled =
            (u64::from(length) * u64::from(max_edge) + u64::from(longest) / 2) / u64::from(longest);
        u32::try_from(scaled).unwrap_or(max_edge).max(1)
    };
    let divisor = greatest_common_divisor(longest, max_edge);
    (
        side(width),
        side(height),
        (longest / divisor, max_edge / divisor),
    )
}

/// `frame`'s pixels resampled to `width` × `height` RGBA8 (nearest neighbour); `None` when its
/// pixels do not fit its size and format, or the memory is not given.
fn resampled(frame: &TappedFrame, width: u32, height: u32) -> Option<Vec<u8>> {
    let channels: usize = match frame.pixel_format {
        PixelFormat::Rgb8 => 3,
        PixelFormat::Rgba8 => 4,
    };
    let (source_width, source_height) = (frame.width as usize, frame.height as usize);
    let expected = source_width
        .checked_mul(source_height)?
        .checked_mul(channels)?;
    if frame.pixels.len() != expected || source_width == 0 || source_height == 0 {
        return None;
    }
    let (width, height) = (width as usize, height as usize);
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(width.checked_mul(height)?.checked_mul(4)?)
        .ok()?;
    let columns = (0..width)
        .map(|column| column * source_width / width)
        .collect::<Vec<_>>();
    for row in 0..height {
        let source_row = (row * source_height / height) * source_width;
        for column in &columns {
            let at = (source_row + column) * channels;
            let pixel = frame.pixels.get(at..at + channels)?;
            pixels.extend_from_slice(pixel.get(..3)?);
            pixels.push(pixel.get(3).copied().unwrap_or(u8::MAX));
        }
    }
    Some(pixels)
}

/// `frame` resampled for a view of `edge`, written at `written_at_unix_ms`; `None` when it cannot
/// be (the view ends `internal_failure`).
fn scaled(frame: &TappedFrame, edge: LiveViewEdge, written_at_unix_ms: u64) -> Option<ScaledFrame> {
    let device = CaptureExtent::new(frame.width, frame.height)?;
    let (width, height, scale) = match edge {
        LiveViewEdge::Scaled { max_edge } => fitted(frame.width, frame.height, max_edge),
        LiveViewEdge::Original {} => (frame.width, frame.height, (1, 1)),
    };
    let image = CaptureExtent::new(width, height)?;
    Some(ScaledFrame {
        session_alias: frame.session_alias.to_string(),
        captured_at_unix_ms: frame
            .captured_at
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| u64::try_from(since.as_millis()).ok())
            .unwrap_or(0),
        written_at_unix_ms,
        device,
        image,
        scale,
        geometry: frame.geometry,
        pixels: resampled(frame, width, height)?,
    })
}

impl LiveViews {
    fn table(&self) -> MutexGuard<'_, ViewTable> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `handle`, and joins the threads that ended already.
    fn keep_thread(&self, handle: JoinHandle<()>) {
        let mut threads = self.threads.lock().unwrap_or_else(PoisonError::into_inner);
        let (ended, running): (Vec<_>, Vec<_>) = std::mem::take(&mut *threads)
            .into_iter()
            .partition(JoinHandle::is_finished);
        *threads = running;
        threads.push(handle);
        drop(threads);
        for handle in ended {
            let _ = handle.join();
        }
    }
}

impl View {
    fn state(&self) -> MutexGuard<'_, ViewState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The view's entry of `LiveViewStatus` from `state`, at `now_unix_ms`.
    fn entry(&self, state: &ViewState, now_unix_ms: u64) -> LiveViewStatusEntry {
        let (view_state, pause, end) = match state.shown.phase {
            Phase::FollowingWork => (LiveViewState::FollowingWork, None, None),
            Phase::Paused(pause) => (LiveViewState::Paused, Some(pause), None),
            Phase::Ended(end) => (LiveViewState::Ended, None, Some(end)),
        };
        LiveViewStatusEntry {
            view_id: self.id,
            instance_alias: self.instance_alias.clone(),
            state: view_state,
            pause,
            end,
            until_unix_ms: None,
            fps_cap: state.shown.fps_cap,
            fps_cap_reason: state.shown.fps_cap_reason,
            frames_delivered: state.delivered,
            frames_dropped: state.dropped,
            last_frame_age_ms: state
                .last_frame_unix_ms
                .map(|at| now_unix_ms.saturating_sub(at)),
        }
    }
}

/// The writer thread of `view`: it serves the view (`HostShared::pump_live_view`) at each frame,
/// at each frame that found no spare, and at least every [`WAKE_INTERVAL`], until the view ends or
/// the host is gone. A panic of a pump ends the view `internal_failure` and nothing else.
fn serve_view(host: &Weak<HostShared>, view: &Arc<View>) {
    loop {
        let Some(shared) = host.upgrade() else {
            return;
        };
        let served = catch_unwind(AssertUnwindSafe(|| shared.pump_live_view(view)));
        let wait = match served {
            Ok(Some(wait)) => wait,
            Ok(None) => return,
            Err(_) => {
                let at = shared.clock.sample().map_or(0, |now| now.unix_ms);
                shared.end_live_view(view, LiveViewEnd::InternalFailure, at, true);
                return;
            }
        };
        drop(shared);
        view.mailbox.wait(wait);
    }
}

impl HostShared {
    /// `OpenLiveView` (`contracts/live-view.md`): a view of the device of `instance_alias`, owned
    /// by `connection_id`. See the module's description.
    pub(super) fn open_live_view(
        &self,
        connection_id: ConnectionId,
        instance_alias: &str,
        request: &LiveViewRequest,
    ) -> Result<OperationSuccess, RequestFailure> {
        let operation = ContractLocation::LiveViewOpen;
        if self.live_views.table().stopping {
            return Err(stopping());
        }
        let registered = self.resolve_instance(instance_alias)?;
        let resolved = self.resolve_registered_backend(&registered)?;
        let kernel = self.execution().map_err(failed)?;
        let named_latest = kernel.frame_tap(instance_alias).latest();
        let capture_backend = view_capture_backend(named_latest, &resolved).ok_or_else(|| {
            denied(
                refusal(LiveViewCode::Unsupported, operation)
                    .with_outcome_values(|outcome| outcome.alias(instance_alias)),
            )
        })?;
        let settings = self.live_view_settings().map_err(failed)?;
        let instance_id = registered.instance_id();
        let taps = self
            .device_aliases(instance_id)
            .map_err(failed)?
            .iter()
            .map(|alias| kernel.frame_tap(alias))
            .collect::<Vec<_>>();
        let bound = match request.edge {
            LiveViewEdge::Scaled { max_edge } => SurfaceBound::LongestEdge(max_edge),
            LiveViewEdge::Original {} => {
                let latest = device_latest(&taps).ok_or_else(|| {
                    denied(
                        refusal(LiveViewCode::FrameSizeUnknown, operation)
                            .with_outcome_values(|outcome| outcome.alias(instance_alias)),
                    )
                })?;
                let (width, height) = (latest.width, latest.height);
                if width.max(height) > settings.original_max_edge {
                    return Err(denied(
                        refusal(LiveViewCode::FrameTooLarge, operation).with_outcome_values(
                            |outcome| {
                                outcome
                                    .alias(instance_alias)
                                    .frame_width(width)
                                    .frame_height(height)
                                    .limit_count(settings.original_max_edge)
                            },
                        ),
                    ));
                }
                SurfaceBound::Extent { width, height }
            }
        };
        let host = self.own_handle.get().cloned().ok_or_else(|| {
            surface_failed(SurfaceRefusal {
                step: LiveViewSurfaceStep::WriterThread,
                detail: "the host's own handle is not set; no writer can serve the view".to_owned(),
                os_error: None,
            })
        })?;
        let conditions = self
            .live_view_conditions(instance_id, instance_alias, &settings)
            .map_err(failed)?;
        let shown = shown_of(&conditions, request);
        let now = self.clock.sample().map_err(failed)?;
        // The spares the first copies go into, made here, never on a session's worker; when the
        // device took no frame yet, its first frame finds none and the writer makes them.
        let mailbox = Arc::new(FrameMailbox::new());
        if let Some(bytes) = spare_bytes(&taps) {
            // One the memory is not given for now is made by the writer, or the view ends.
            let _ = mailbox.keep_ready(bytes);
        }

        let mut table = self.live_views.table();
        if table.stopping {
            return Err(stopping());
        }
        if table.open.len() >= settings.max_streams as usize {
            return Err(denied(
                refusal(LiveViewCode::StreamsExhausted, operation)
                    .with_outcome_values(|outcome| outcome.limit_count(settings.max_streams)),
            ));
        }
        let view_id = table.last_id.saturating_add(1);
        let surface = surface::ViewSurface::create(view_id, bound, shown, now.unix_ms)
            .map_err(surface_failed)?;
        let answered = LiveViewSurface {
            name: surface.name(),
            bytes: surface.total_bytes(),
            slots: LIVE_VIEW_SLOTS,
            slot_bytes: surface.slot_bytes(),
            header_bytes: surface::HEADER_BYTES,
            layout: LIVE_VIEW_LAYOUT.to_owned(),
        };
        let expires_at_unix_ms = now.unix_ms.saturating_add(request.ttl_ms);
        let view = Arc::new(View {
            id: view_id,
            connection_id,
            instance_alias: instance_alias.to_owned(),
            instance_id,
            taps,
            mailbox,
            request: *request,
            settings,
            mapped_bytes: answered.bytes,
            state: Mutex::new(ViewState {
                surface: Some(surface),
                shown,
                expires_at_unix_ms,
                next_frame_at_monotonic_ms: now.monotonic_ms,
                delivered: 0,
                dropped: 0,
                last_frame_unix_ms: None,
            }),
        });
        for tap in &view.taps {
            tap.subscribe(&view.mailbox);
        }
        if shown.fps_cap > 0 {
            view.mailbox.open_gate();
        }
        let served = Arc::clone(&view);
        let spawned = thread::Builder::new()
            .name(format!("actingd-live-view-{view_id}"))
            .spawn(move || serve_view(&host, &served));
        let handle = match spawned {
            Ok(handle) => handle,
            Err(error) => {
                // Never in the table: nothing to move; the surface ends as a failed writer's.
                for tap in &view.taps {
                    tap.unsubscribe(&view.mailbox);
                }
                view.mailbox.close();
                if let Some(surface) = view.state().surface.take() {
                    surface.end(LiveViewEnd::InternalFailure, now.unix_ms);
                }
                return Err(surface_failed(SurfaceRefusal {
                    step: LiveViewSurfaceStep::WriterThread,
                    detail: format!("the view's writer thread did not start: {error}"),
                    os_error: error
                        .raw_os_error()
                        .and_then(|code| u32::try_from(code).ok()),
                }));
            }
        };
        table.last_id = view_id;
        table.open.insert(view_id, view);
        let line = table.memory_line(LiveViewCode::SurfaceMapped);
        drop(table);
        self.live_views.keep_thread(handle);
        self.fatal.report_live_view_memory(&line);
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::LiveViewOpened {
                opened: Box::new(LiveViewOpened {
                    view_id,
                    surface: answered,
                    source: SOURCE,
                    capture_backend,
                    fps_cap: shown.fps_cap,
                    fps_cap_reason: shown.fps_cap_reason,
                    expires_at_unix_ms,
                }),
            },
            failure_outcome: None,
        })
    }

    /// `RenewLiveView`: the view's lease runs its length again from now. A view not open for
    /// `connection_id` (never, another connection's, or ended, its lease lapsing at this very read
    /// included) is `live_view_unknown`.
    pub(super) fn renew_live_view(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
    ) -> Result<OperationSuccess, RequestFailure> {
        let operation = ContractLocation::LiveViewRenew;
        let view = self
            .open_live_view_of(connection_id, view_id)
            .ok_or_else(|| unknown(operation))?;
        self.pump_live_view(&view);
        let now = self.clock.sample().map_err(failed)?;
        let expires_at_unix_ms = {
            let mut state = view.state();
            if matches!(state.shown.phase, Phase::Ended(_)) {
                return Err(unknown(operation));
            }
            state.expires_at_unix_ms = now.unix_ms.saturating_add(view.request.ttl_ms);
            state.expires_at_unix_ms
        };
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::LiveViewRenewed {
                renewed: LiveViewRenewed {
                    view_id,
                    expires_at_unix_ms,
                },
            },
            failure_outcome: None,
        })
    }

    /// `CloseLiveView`: the view's frame waiting in its mailbox is written, then the view ends
    /// `closed`; the answer carries its counts, which its surface's header holds too. A view not
    /// open for `connection_id` is `live_view_unknown`.
    pub(super) fn close_live_view(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
    ) -> Result<OperationSuccess, RequestFailure> {
        let operation = ContractLocation::LiveViewClose;
        let view = self
            .open_live_view_of(connection_id, view_id)
            .ok_or_else(|| unknown(operation))?;
        self.pump_live_view(&view);
        let now = self.clock.sample().map_err(failed)?;
        let (frames_delivered, frames_dropped) = self
            .end_live_view(&view, LiveViewEnd::Closed, now.unix_ms, true)
            .ok_or_else(|| unknown(operation))?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::LiveViewClosed {
                closed: LiveViewClosed {
                    view_id,
                    frames_delivered,
                    frames_dropped,
                },
            },
            failure_outcome: None,
        })
    }

    /// `LiveViewStatus`: the view `view_id` (any connection's), or every view `connection_id`
    /// opened, each open one served first so its answer is of now. An id the hub does not know
    /// is `live_view_unknown`.
    pub(super) fn live_view_status(
        &self,
        connection_id: ConnectionId,
        view_id: Option<u64>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let operation = ContractLocation::LiveViewStatus;
        let (open, ended) = {
            let table = self.live_views.table();
            match view_id {
                Some(id) => {
                    let open = table.open.get(&id).cloned().into_iter().collect::<Vec<_>>();
                    let ended = table
                        .ended
                        .get(&id)
                        .cloned()
                        .into_iter()
                        .collect::<Vec<_>>();
                    if open.is_empty() && ended.is_empty() {
                        return Err(unknown(operation));
                    }
                    (open, ended)
                }
                None => (
                    table
                        .open
                        .values()
                        .filter(|view| view.connection_id == connection_id)
                        .cloned()
                        .collect::<Vec<_>>(),
                    table
                        .ended
                        .values()
                        .filter(|view| view.connection_id == connection_id)
                        .cloned()
                        .collect::<Vec<_>>(),
                ),
            }
        };
        for view in &open {
            self.pump_live_view(view);
        }
        let now = self.clock.sample().map_err(failed)?;
        let mut views = open
            .iter()
            .chain(&ended)
            .map(|view| view.entry(&view.state(), now.unix_ms))
            .collect::<Vec<_>>();
        views.sort_by_key(|entry| entry.view_id);
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::LiveViewStatusRead {
                status: LiveViewStatusRead { views },
            },
            failure_outcome: None,
        })
    }

    /// The connection `connection_id` closed: each view it opened ends `connection_closed`, and
    /// no ended view of it is told any more. Infallible: a view's failure ends the view alone.
    pub(super) fn end_live_views_of_connection(&self, connection_id: ConnectionId) {
        let views = {
            let mut table = self.live_views.table();
            table
                .ended
                .retain(|_, view| view.connection_id != connection_id);
            table
                .open
                .values()
                .filter(|view| view.connection_id == connection_id)
                .cloned()
                .collect::<Vec<_>>()
        };
        if views.is_empty() {
            return;
        }
        let at = self.clock.sample().map_or(0, |now| now.unix_ms);
        for view in views {
            self.end_live_view(&view, LiveViewEnd::ConnectionClosed, at, false);
        }
    }

    /// The shutdown: no view opens any more, every open view ends `runtime_stopping`, and the
    /// writer threads are joined.
    pub(super) fn stop_live_views(&self) {
        let views = {
            let mut table = self.live_views.table();
            table.stopping = true;
            table.open.values().cloned().collect::<Vec<_>>()
        };
        let at = self.clock.sample().map_or(0, |now| now.unix_ms);
        for view in views {
            self.end_live_view(&view, LiveViewEnd::RuntimeStopping, at, false);
        }
        let threads = std::mem::take(
            &mut *self
                .live_views
                .threads
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for handle in threads {
            let _ = handle.join();
        }
    }

    /// The view `view_id` while it is open and `connection_id` opened it (the rulings on S2, item
    /// 8: only the connection that opened a view renews or closes it).
    fn open_live_view_of(&self, connection_id: ConnectionId, view_id: u64) -> Option<Arc<View>> {
        self.live_views
            .table()
            .open
            .get(&view_id)
            .filter(|view| view.connection_id == connection_id)
            .cloned()
    }

    /// The aliases of the applications of `instance_id`'s device, itself included.
    fn device_aliases(&self, instance_id: InstanceId) -> RuntimeHostResult<Vec<String>> {
        let members = self.device_members(instance_id);
        let registry = lock(&self.registered_instances, ContractLocation::LiveViewStatus)?;
        Ok(members
            .iter()
            .filter_map(|member| registry.get(member))
            .map(|registered| registered.instance_alias.clone())
            .collect())
    }

    /// What a view of the application `instance_alias` (`instance_id`) follows now, each read
    /// under its own lock alone: whether the application is still registered, a fence, a lend
    /// and the highest performance level among the device's applications, and whether a lease
    /// holds the device.
    fn live_view_conditions(
        &self,
        instance_id: InstanceId,
        instance_alias: &str,
        settings: &LiveViewConfig,
    ) -> RuntimeHostResult<Conditions> {
        let operation = ContractLocation::LiveViewStatus;
        let removed = !lock(&self.registered_instances, operation)?
            .values()
            .any(|registered| registered.instance_alias == instance_alias);
        let mut fenced = false;
        let mut lent = false;
        let mut level = PerformanceControlLevel::Normal;
        for member in self.device_members(instance_id) {
            fenced |= self.resource_fenced(member)?;
            lent |= self.instance_lent(member)?;
        }
        for alias in self.device_aliases(instance_id)? {
            level = level.max(self.performance_control_directive(&alias)?.level);
        }
        let working = lock(&self.scheduler, operation)?
            .active_lease(instance_id)
            .is_some();
        let level_cap = settings.level_cap(level);
        let pause = if fenced {
            Some(LiveViewPause::InstanceFenced)
        } else if lent {
            Some(LiveViewPause::DeviceLent)
        } else if level_cap == 0 {
            Some(LiveViewPause::HostBusy)
        } else {
            None
        };
        Ok(Conditions {
            pause,
            level,
            level_cap,
            working,
            removed,
        })
    }

    /// Serves `view` now: its lease, its state, the frame and the frames left out in its mailbox,
    /// its heartbeat, its spares and its gate. Returns how long its writer may sleep before the
    /// next serve, or `None` once the view has ended (by this serve or before).
    fn pump_live_view(&self, view: &View) -> Option<Duration> {
        if matches!(view.state().shown.phase, Phase::Ended(_)) {
            return None;
        }
        let now = match self.clock.sample() {
            Ok(now) => now,
            Err(_) => {
                self.end_live_view(view, LiveViewEnd::InternalFailure, 0, true);
                return None;
            }
        };
        let conditions =
            match self.live_view_conditions(view.instance_id, &view.instance_alias, &view.settings)
            {
                Ok(conditions) => conditions,
                Err(_) => {
                    self.end_live_view(view, LiveViewEnd::InternalFailure, now.unix_ms, true);
                    return None;
                }
            };
        if conditions.removed {
            self.end_live_view(view, LiveViewEnd::InstanceRemoved, now.unix_ms, true);
            return None;
        }
        match self.serve_live_view(view, &conditions, now) {
            Ok(wait) => wait,
            Err(end) => {
                self.end_live_view(view, end, now.unix_ms, true);
                None
            }
        }
    }

    /// [`Self::pump_live_view`] under the view's lock: `Err` with the end the view meets.
    fn serve_live_view(
        &self,
        view: &View,
        conditions: &Conditions,
        now: RuntimeClockSample,
    ) -> Result<Option<Duration>, LiveViewEnd> {
        let mut state = view.state();
        if matches!(state.shown.phase, Phase::Ended(_)) {
            return Ok(None);
        }
        if now.unix_ms >= state.expires_at_unix_ms {
            return Err(LiveViewEnd::Expired);
        }
        let taken = view.mailbox.take();
        if taken.failed {
            return Err(LiveViewEnd::InternalFailure);
        }
        let shown = shown_of(conditions, &view.request);
        let state = &mut *state;
        let surface = state.surface.as_mut().ok_or(LiveViewEnd::InternalFailure)?;
        if shown != state.shown {
            surface
                .set_status(shown)
                .map_err(|_| LiveViewEnd::InternalFailure)?;
            state.shown = shown;
        }
        let mut left_out = taken.left_out;
        if let Some(frame) = taken.frame {
            // A pause stops the view's own source alone: a frame another reader took is shown
            // within the cap, and only a cap of 0 (`host_busy`) leaves it out.
            if shown.fps_cap == 0 {
                left_out = left_out.saturating_add(1);
            } else {
                let picture = scaled(&frame, view.request.edge, now.unix_ms)
                    .ok_or(LiveViewEnd::InternalFailure)?;
                surface.write(&picture).map_err(|refused| match refused {
                    WriteRefusal::Outgrew => LiveViewEnd::GeometryOutgrew,
                    WriteRefusal::Failed => LiveViewEnd::InternalFailure,
                })?;
                state.delivered = state.delivered.saturating_add(1);
                state.last_frame_unix_ms = Some(now.unix_ms);
                state.next_frame_at_monotonic_ms = now
                    .monotonic_ms
                    .saturating_add(frame_interval_ms(shown.fps_cap));
            }
            TappedFrame::give_back(frame);
        }
        if left_out > 0 {
            surface.add_dropped(left_out);
            state.dropped = state.dropped.saturating_add(left_out);
        }
        surface.heartbeat(now.unix_ms);
        // The spares the next copies go into, made here: never on a session's worker.
        if let Some(bytes) = spare_bytes(&view.taps)
            && !view.mailbox.keep_ready(bytes)
        {
            return Err(LiveViewEnd::InternalFailure);
        }
        if shown.fps_cap == 0 {
            view.mailbox.shut_gate();
            return Ok(Some(WAKE_INTERVAL));
        }
        let due_in_ms = state
            .next_frame_at_monotonic_ms
            .saturating_sub(now.monotonic_ms);
        if due_in_ms == 0 {
            view.mailbox.open_gate();
            Ok(Some(WAKE_INTERVAL))
        } else {
            view.mailbox.shut_gate();
            Ok(Some(WAKE_INTERVAL.min(Duration::from_millis(due_in_ms))))
        }
    }

    /// Ends `view` with `end`: it is unsubscribed from every tap, its mailbox closed (a frame
    /// still in it counted left out, its spares freed), its surface ended with the last heartbeat
    /// `heartbeat_unix_ms`, and it leaves the open views (kept among the ended ones when
    /// `keep_ended`), which the daemon's log says. Returns its final counts, `None` when it had
    /// ended already.
    fn end_live_view(
        &self,
        view: &View,
        end: LiveViewEnd,
        heartbeat_unix_ms: u64,
        keep_ended: bool,
    ) -> Option<(u64, u64)> {
        let surface = {
            let mut state = view.state();
            if matches!(state.shown.phase, Phase::Ended(_)) {
                return None;
            }
            state.shown.phase = Phase::Ended(end);
            state.surface.take()
        };
        for tap in &view.taps {
            tap.unsubscribe(&view.mailbox);
        }
        let rest = view.mailbox.close();
        let left_out = rest
            .left_out
            .saturating_add(u64::from(rest.frame.is_some()));
        let counts = {
            let mut state = view.state();
            state.dropped = state.dropped.saturating_add(left_out);
            (state.delivered, state.dropped)
        };
        if let Some(mut surface) = surface {
            if left_out > 0 {
                surface.add_dropped(left_out);
            }
            surface.end(end, heartbeat_unix_ms);
        }
        let mut table = self.live_views.table();
        let removed = table.open.remove(&view.id);
        let line = removed
            .is_some()
            .then(|| table.memory_line(LiveViewCode::SurfaceReleased));
        if let Some(ended) = removed
            && keep_ended
        {
            let connection_id = ended.connection_id;
            table.ended.insert(view.id, ended);
            let kept = table
                .ended
                .values()
                .filter(|kept| kept.connection_id == connection_id)
                .map(|kept| kept.id)
                .collect::<Vec<_>>();
            let surplus = kept.len().saturating_sub(ENDED_KEPT_PER_CONNECTION);
            for id in kept.into_iter().take(surplus) {
                table.ended.remove(&id);
            }
        }
        drop(table);
        if let Some(line) = line {
            self.fatal.report_live_view_memory(&line);
        }
        Some(counts)
    }
}

/// The surface of a view, through `actingcommand-live-view-surface` (Windows only).
#[cfg(windows)]
mod surface {
    use super::{
        LiveViewSurfaceStep, Phase, ScaledFrame, ShownStatus, SurfaceBound, SurfaceRefusal,
        WriteRefusal,
    };
    use actingcommand_contract::{LiveViewEnd, LiveViewFpsCapReason, LiveViewPause};
    use actingcommand_execution_kernel::TappedGeometry;
    use actingcommand_live_view_surface::{
        EndWord, FpsCapReason, FrameGeometry, FrameMeta, FrameSource, ImageBound, ImageScale,
        PauseWord, SurfaceError, SurfaceSize, SurfaceSpec, SurfaceWriter, SystemCall, ViewState,
        ViewStatus, WriteError,
    };

    /// The header's size, every surface's.
    pub(super) const HEADER_BYTES: u64 =
        actingcommand_live_view_surface::layout::HEADER_BYTES as u64;

    /// A view's surface: the writer of its section.
    pub(super) struct ViewSurface {
        writer: SurfaceWriter,
    }

    /// The step of a system call of the surface crate, word for word.
    const fn call_step(call: SystemCall) -> LiveViewSurfaceStep {
        match call {
            SystemCall::OpenProcessToken => LiveViewSurfaceStep::OpenProcessToken,
            SystemCall::GetTokenInformation => LiveViewSurfaceStep::GetTokenInformation,
            SystemCall::InitializeAcl => LiveViewSurfaceStep::InitializeAcl,
            SystemCall::AddAccessAllowedAceEx => LiveViewSurfaceStep::AddAccessAllowedAceEx,
            SystemCall::InitializeSecurityDescriptor => {
                LiveViewSurfaceStep::InitializeSecurityDescriptor
            }
            SystemCall::SetSecurityDescriptorDacl => LiveViewSurfaceStep::SetSecurityDescriptorDacl,
            SystemCall::SetSecurityDescriptorControl => {
                LiveViewSurfaceStep::SetSecurityDescriptorControl
            }
            SystemCall::CreateFileMapping => LiveViewSurfaceStep::CreateFileMapping,
            SystemCall::OpenFileMapping => LiveViewSurfaceStep::OpenFileMapping,
            SystemCall::MapViewOfFile => LiveViewSurfaceStep::MapViewOfFile,
            SystemCall::VirtualQuery => LiveViewSurfaceStep::VirtualQuery,
        }
    }

    fn refusal(error: SurfaceError) -> SurfaceRefusal {
        let (step, os_error) = match error {
            SurfaceError::System { call, os_error } => (call_step(call), Some(os_error)),
            SurfaceError::Size(_) => (LiveViewSurfaceStep::Size, None),
            SurfaceError::RandomSource(_)
            | SurfaceError::NameTaken
            | SurfaceError::NotSurfaceName => (LiveViewSurfaceStep::Name, None),
            SurfaceError::InitialStatusEnded => (LiveViewSurfaceStep::InitialStatus, None),
            SurfaceError::NotLiveView(_) => (LiveViewSurfaceStep::Layout, None),
        };
        SurfaceRefusal {
            step,
            detail: format!("{error:?}"),
            os_error,
        }
    }

    const fn pause_word(pause: LiveViewPause) -> PauseWord {
        match pause {
            LiveViewPause::HostBusy => PauseWord::HostBusy,
            LiveViewPause::InstanceFenced => PauseWord::InstanceFenced,
            LiveViewPause::DeviceLent => PauseWord::DeviceLent,
            LiveViewPause::SessionClosed => PauseWord::SessionClosed,
            LiveViewPause::BackendNotStreaming => PauseWord::BackendNotStreaming,
            LiveViewPause::CaptureFailed => PauseWord::CaptureFailed,
        }
    }

    const fn end_word(end: LiveViewEnd) -> EndWord {
        match end {
            LiveViewEnd::Closed => EndWord::Closed,
            LiveViewEnd::Expired => EndWord::Expired,
            LiveViewEnd::ConnectionClosed => EndWord::ConnectionClosed,
            LiveViewEnd::InstanceRemoved => EndWord::InstanceRemoved,
            LiveViewEnd::RuntimeStopping => EndWord::RuntimeStopping,
            LiveViewEnd::StreamFailed => EndWord::StreamFailed,
            LiveViewEnd::GeometryOutgrew => EndWord::GeometryOutgrew,
            LiveViewEnd::InternalFailure => EndWord::InternalFailure,
        }
    }

    const fn reason_word(reason: LiveViewFpsCapReason) -> FpsCapReason {
        match reason {
            LiveViewFpsCapReason::Requested => FpsCapReason::Requested,
            LiveViewFpsCapReason::Backend => FpsCapReason::Backend,
            LiveViewFpsCapReason::PerformanceLevel => FpsCapReason::PerformanceLevel,
            LiveViewFpsCapReason::WorkCadence => FpsCapReason::WorkCadence,
        }
    }

    fn status(shown: ShownStatus) -> ViewStatus {
        ViewStatus {
            state: match shown.phase {
                Phase::FollowingWork => ViewState::FollowingWork {
                    until_unix_ms: None,
                },
                Phase::Paused(pause) => ViewState::Paused {
                    pause: pause_word(pause),
                    until_unix_ms: None,
                },
                Phase::Ended(end) => ViewState::Ended { end: end_word(end) },
            },
            fps_cap: shown.fps_cap,
            fps_cap_reason: reason_word(shown.fps_cap_reason),
            level: shown.level,
        }
    }

    const fn geometry(placed: TappedGeometry) -> FrameGeometry {
        FrameGeometry {
            logical_display: placed.logical_display,
            rotation: placed.rotation,
            transform: placed.transform,
            safe_insets: placed.safe_insets,
        }
    }

    impl ViewSurface {
        /// Makes the surface of view `view_id` for pictures within `bound`, showing `shown`.
        pub(super) fn create(
            view_id: u64,
            bound: SurfaceBound,
            shown: ShownStatus,
            heartbeat_unix_ms: u64,
        ) -> Result<Self, SurfaceRefusal> {
            let image = match bound {
                SurfaceBound::Extent { width, height } => ImageBound::Extent { width, height },
                SurfaceBound::LongestEdge(edge) => ImageBound::LongestEdge(edge),
            };
            // The view's own bounds (the contract's edge, the configured original edge) are its
            // limit; the arithmetic checks every overflow.
            let size = SurfaceSize::for_image(image, u64::MAX)
                .map_err(|error| refusal(SurfaceError::Size(error)))?;
            let writer = SurfaceWriter::create(SurfaceSpec {
                view_id,
                size,
                status: status(shown),
                heartbeat_unix_ms,
            })
            .map_err(refusal)?;
            Ok(Self { writer })
        }

        pub(super) fn name(&self) -> String {
            self.writer.name().as_str().to_owned()
        }

        pub(super) fn total_bytes(&self) -> u64 {
            self.writer.size().total_bytes()
        }

        pub(super) fn slot_bytes(&self) -> u64 {
            self.writer.size().slot_bytes()
        }

        /// Shows `shown`, which is never an end (`Self::end` writes that).
        pub(super) fn set_status(&mut self, shown: ShownStatus) -> Result<(), WriteRefusal> {
            self.writer
                .set_status(status(shown))
                .map_err(|_| WriteRefusal::Failed)
        }

        pub(super) fn heartbeat(&mut self, now_unix_ms: u64) {
            self.writer.heartbeat(now_unix_ms);
        }

        pub(super) fn add_dropped(&mut self, frames: u64) {
            self.writer.add_dropped(frames);
        }

        /// Writes `frame` into the next slot.
        pub(super) fn write(&mut self, frame: &ScaledFrame) -> Result<(), WriteRefusal> {
            let (num, den) = frame.scale;
            let meta = FrameMeta {
                source: FrameSource::Work,
                source_seq: None,
                captured_at_unix_ms: frame.captured_at_unix_ms,
                written_at_unix_ms: frame.written_at_unix_ms,
                device: frame.device,
                image: frame.image,
                scale: ImageScale { num, den },
                geometry: frame.geometry.map(geometry),
                session_alias: Some(frame.session_alias.clone()),
            };
            self.writer
                .write_frame(&meta, &frame.pixels)
                .map(|_| ())
                .map_err(|error| match error {
                    WriteError::OverCapacity { .. } => WriteRefusal::Outgrew,
                    _ => WriteRefusal::Failed,
                })
        }

        /// Ends the view with `end` and gives the surface up.
        pub(super) fn end(self, end: LiveViewEnd, heartbeat_unix_ms: u64) {
            self.writer.end(end_word(end), heartbeat_unix_ms);
        }
    }
}

/// The surface of a view on a platform without one: none can be made.
#[cfg(not(windows))]
mod surface {
    use super::{
        LiveViewSurfaceStep, ScaledFrame, ShownStatus, SurfaceBound, SurfaceRefusal, WriteRefusal,
    };
    use actingcommand_contract::LiveViewEnd;

    pub(super) const HEADER_BYTES: u64 = 4_096;

    /// No surface exists here.
    pub(super) enum ViewSurface {}

    impl ViewSurface {
        pub(super) fn create(
            _view_id: u64,
            _bound: SurfaceBound,
            _shown: ShownStatus,
            _heartbeat_unix_ms: u64,
        ) -> Result<Self, SurfaceRefusal> {
            Err(SurfaceRefusal {
                step: LiveViewSurfaceStep::Platform,
                detail: "the live view's surface exists on Windows only".to_owned(),
                os_error: None,
            })
        }

        pub(super) fn name(&self) -> String {
            match *self {}
        }

        pub(super) fn total_bytes(&self) -> u64 {
            match *self {}
        }

        pub(super) fn slot_bytes(&self) -> u64 {
            match *self {}
        }

        pub(super) fn set_status(&mut self, _shown: ShownStatus) -> Result<(), WriteRefusal> {
            match *self {}
        }

        pub(super) fn heartbeat(&mut self, _now_unix_ms: u64) {
            match *self {}
        }

        pub(super) fn add_dropped(&mut self, _frames: u64) {
            match *self {}
        }

        pub(super) fn write(&mut self, _frame: &ScaledFrame) -> Result<(), WriteRefusal> {
            match *self {}
        }

        pub(super) fn end(self, _end: LiveViewEnd, _heartbeat_unix_ms: u64) {
            match self {}
        }
    }
}
