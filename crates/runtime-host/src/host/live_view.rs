// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slices S2 and S3 (since 0.12.182; `runtime-client` 34, `actingd-config`
//! 61; the owner's direction that the console shows a device's screen live, in memory only; the
//! coordinator's rulings of 12-20, of 12-20 on S2 and of 12-20 on S3; `contracts/live-view.md`):
//! the hub. It serves the four requests of a view, keeps the table of views in memory and gives
//! each view one writer thread, which writes the device's pictures into the view's shared memory
//! surface (`actingcommand-live-view-surface`): the frames the device's sessions take, or the
//! pictures of the device's stream, a session's or (slice S6, since 0.12.185, `actingd-config` 63)
//! the one the Runtime manages for the views alone (`display_stream.rs`).
//!
//! - **One view, one device** (the rulings of 12-20, item 8). `OpenLiveView` names any application
//!   of the device; the view reads the frame tap point of every application of the device
//!   (`ExecutionKernel::frame_tap`), the named one's first, so a frame any of their sessions takes,
//!   or the stream any of them handed, reaches the view, and its slot names that application.
//! - **Device windows** (`window_for`) pin the named instance's binding and follow only video.
//!   Other sources are the device's current members, including those added after the open.
//!   They use the same stream handles as previews, but never subscribe to a tap's frames,
//!   including while the managed stream opens or retries. They answer `stream` and `scrcpy`
//!   from the start and wait `paused` `backend_not_streaming` when no other pause applies.
//!   Losing the binding ends the window as `instance_removed`. An iPhone's window
//!   (`runtime-client` 54, `ios_window.rs`) has no video: it answers `work` and
//!   `acib_screen_capture`, asks for no stream and waits so until it is controlled.
//! - **A held window** shows only the frames its holder explicitly refreshes. Waiting for the
//!   device does not change the video. A grant withdraws this window's demand alone and switches
//!   it to `following_work`. The stream writer checks the switch under the same lock that publishes
//!   a picture. An end revokes the holder under that lock; the control path releases the lease.
//! - **The frames a press goes by** (since 0.12.206, `live_press.rs`): a device window remembers the
//!   frame it wrote last, in memory and sharing the stream's own picture, and, while a control acts on
//!   its video, those before it. Handing back leaves the last one and every end of the window none.
//! - **No frame is recorded, and none kept but for that.** A frame goes from the tap's mailbox, or a
//!   picture from the stream, resampled to RGBA8, into the surface: no file, frame store, artifact,
//!   record or log. The table lives in memory and ends with the Runtime. Since S5 (0.12.194) a view
//!   leaves two records, its open and its end, which `live_view_record.rs` hands to the ledger
//!   without waiting for it; no renewal, no status and no frame leaves one. The daemon's log has
//!   one line at each open and end of a view
//!   (`live_view_surface_mapped`, `live_view_surface_released`): how many views are open and the
//!   bytes their surfaces map, numbers alone (the rulings on S2, item 3).
//! - **The stream** (S3). A tap point holds the live stream its application's session handed
//!   (`FrameTapPoint::stream`); the hub reads it there and never a session. While one of the
//!   device's points holds a stream that has not ended, the view follows it: its mailbox leaves
//!   every tap point of the device (the rulings on S3, item 4), so no session copies a frame for
//!   it, and its writer waits on the stream for a picture newer than the one it wrote, at most
//!   [`WAKE_INTERVAL`] at a time, and writes the newest within the cap: resampled straight from the
//!   stream's picture into RGBA8 by the hub's own rule (item 9), in one buffer the view keeps. A
//!   picture the stream numbered past the one written last, the cap's or the writer's, is counted
//!   in `frames_dropped` (item 8). Once no point holds a live stream (withdrawn by its worker's
//!   end, or ended), a preview's mailbox rejoins the tap points and it goes on with the frames
//!   sessions take: it never ends for that (item 4), and a stream handed later is followed again.
//! - **The managed stream** (S6; the coordinator's rulings of 12-20 on S6). When no session of the
//!   device hands a stream, a view whose configuration names an application of the device
//!   (`live_view.display_stream.instances`) follows the stream the Runtime keeps for that device's
//!   views alone, the same way; its slots name no session. A session's stream always comes first.
//!   The hub says which views want it; `display_stream.rs` opens it, closes it and holds its next
//!   try back after a failure, never on a request's thread, a view's writer or under a lock.
//! - **The spares** (the rulings on S2, item 1). A session's worker copies a frame only into a
//!   spare frame its view's mailbox holds; the open and then the writer make them, sized by the
//!   largest latest frame of the device's applications (`FrameMailbox::keep_ready`), and a frame
//!   the writer has written goes back to them (`TappedFrame::give_back`). While none of them took a
//!   frame yet the size is not known, and one spare for any frame of up to
//!   `live_view.original_max_edge` pixels a side is kept instead (`FrameMailbox::keep_first_ready`,
//!   since 0.12.190), so the device's first frame is shown. A view that follows a stream makes
//!   none; one that goes back to the tap makes them before it joins the tap points.
//! - **The state** (`contracts/live-view.md`, "The words of a view"), read at each wake of the
//!   writer and at each request. While the device's stream lives: `live`, but `paused`
//!   `host_busy` while the frames a second the device's performance level allows
//!   (`live_view.fps_by_level`) are 0, when the stream is not read (the rulings on S3, item 3).
//!   Without a stream: `paused` `instance_fenced` while an application of the device is fenced,
//!   `device_lent` while one is lent, `host_busy` at a level of 0 frames; `capture_failed`, with
//!   the time of the next try, once the managed stream the view could have failed (the rulings on
//!   S6, item 5); otherwise `following_work` while a lease holds the device (since 0.12.198 with the
//!   host deadline of the run that executes under it, when one does), else `paused`
//!   `session_closed` when the named application's latest frame (before its first, the backend its
//!   open answered) is scrcpy's, whose session has a stream while it is open (the rulings on S3,
//!   item 5), and `backend_not_streaming` for any other. A pause means the view's own source gives
//!   nothing; a frame another reader takes meanwhile (an observation, a monitor probe) is still
//!   shown, within the cap (the rulings on S2, item 6), so only `host_busy`'s cap of 0 shows none.
//! - **The cap.** The view takes one frame or picture once a second divided by the cap has passed
//!   since the one it wrote: a mailbox through its gate, which the writer opens again then; a
//!   stream by reading it only then. The cap is the request's `max_fps`, or the level's when that
//!   is lower (`performance_level`).
//! - **The answer's source, sizes and backend.** `source` is `stream` when the device has a live
//!   stream as the view opens, a session's or the managed one, else `work` (the rulings on S3,
//!   item 6). An original view is sized by the largest of the stream's current video size, when
//!   there is a stream (item 7), the display it shows and the latest frame any session of the
//!   device took since the Runtime started, which every session notes with or without a view (the
//!   rulings on S2, item 5; `original_size`).
//!   `capture_backend` is the backend the named application's session uses, read off its latest
//!   frame as a run's record names it, or, before its first, the one its session's open selects
//!   (item 4).
//! - **The lease.** A view ends `expired` once the Runtime clock passes its lease unrenewed (a press
//!   on its video makes the lease last for itself, [`HostShared::keep_control_window`]),
//!   `connection_closed` when the connection that opened it closes (`cleanup_connection`),
//!   `closed` by `CloseLiveView`, `instance_removed` once the application it named is removed,
//!   `geometry_outgrew` when a frame or a picture needs more than a slot holds, `runtime_stopping`
//!   at the shutdown and `internal_failure` when its mailbox, its spares, its buffer, its writer or
//!   its thread failed. A window whose emulator cannot be verified ends `stream_failed`; a
//!   stream that merely ends is no end of the view (the rulings on S3, item 4). Only the
//!   connection that opened a view renews or closes it; another
//!   one's request finds it unknown (the rulings on S2, item 8). An ended view is told to
//!   `LiveViewStatus` until the connection that opened it closes.
//!
//! A view's failure ends that view alone: the frames, answers and records of the work, every
//! other view and the Runtime go on.
//!
//! **Locks** (the rulings on S2, item 10). Every lock of the host a view reads (the registry, the
//! instance table, fences, lends, the performance directives, the scheduler, the runs in flight) and
//! each tap point's stream are taken alone, each released before the next and before any lock below;
//! so are the locks of the managed streams (`display_stream.rs`), never under a view's. The table
//! lock is not a leaf: an open holds it while it subscribes the view's mailbox to the device's tap
//! points (each point's list of mailboxes, a leaf), when the view's writer does not start, while it
//! ends the view (the view's state lock, then the mailbox's own locks), and while it hands the
//! view's open to the ledger's capture queue (S5; the queue's lock, a leaf no commit is waited for
//! under), so that no end of the view is recorded before it. A view's follow
//! lock (the stream it follows, its buffer) is taken by a serve that reads the stream, with no
//! other lock held, and under it the view's state lock, the stream's own and, before a window
//! publishes, the tap's stream lock alone to confirm the handover. A grant takes the follow
//! lock alone to forget the old stream. An end and a serve of the tap only try it, so a close never
//! waits for its writer, and the writer holds no lock while it waits on the stream. A view's state
//! lock is taken with no table lock held, and under it only the tap points' lists of mailboxes (to
//! subscribe or unsubscribe the view), the mailbox's own locks (its slot and its spares, leaves) and
//! the one of the frames a press goes by (a leaf too, read under the follow lock as well). An end
//! takes the view's state lock and releases it, then the tap points' lists and the mailbox's locks,
//! then the state lock again, then the table lock. The writer threads' list is taken alone. No path
//! takes the table lock under any of these, so no two of them wait on each other.

use super::display_stream::{DisplayRead, DisplayStreams, ViewDisplay};
use super::live_control::{Control, control_refusal};
use super::live_press::{PressFrames, PressSettings};
use super::live_view_record::ViewRecord;
use super::*;
use crate::codes::{HostCode, LiveViewCode, LiveViewSurfaceStep};
use crate::time::RuntimeClockSample;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::{
    CaptureBackendName, CaptureExtent, EmulatorCapability, EmulatorCapabilityImplementation,
    LIVE_VIEW_LAYOUT, LIVE_VIEW_SLOTS, LiveViewClosed, LiveViewEdge, LiveViewEnd,
    LiveViewFpsCapReason, LiveViewOpened, LiveViewPause, LiveViewRenewed, LiveViewRequest,
    LiveViewSource, LiveViewState, LiveViewStatusEntry, LiveViewStatusRead, LiveViewSurface,
    MAX_LIVE_VIEW_TTL_MS, PerformanceControlLevel, RuntimeCaptureBackend,
};
use actingcommand_device::{
    CaptureBackendChoice, LiveStream, LiveStreamGeometry, LiveStreamWait, PixelFormat,
};
use actingcommand_execution_kernel::{
    CaptureLinks, FrameMailbox, FrameTapPoint, LatestFrame, TappedFrame, TappedGeometry,
};
use actingcommand_runtime_config::{LiveViewConfig, LiveViewControlSettings};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The longest a view's writer sleeps or waits on a stream without serving the view: its
/// heartbeat and its checks of the lease and the state. An implementation detail, not a bound of
/// the view.
const WAKE_INTERVAL: Duration = Duration::from_millis(250);
/// The ended views a connection is still told, the newest kept.
const ENDED_KEPT_PER_CONNECTION: usize = 8;

/// The hub's memory (a field of the host): the table of views, the writer threads and the
/// streams managed for the views.
#[derive(Default)]
pub(super) struct LiveViews {
    table: Mutex<ViewTable>,
    /// The writer threads not joined yet.
    threads: Mutex<Vec<JoinHandle<()>>>,
    /// The streams the Runtime opens for the views alone (S6).
    pub(super) streams: DisplayStreams,
    /// S5, tests: the ends of views are not recorded, as of a Runtime that died before them.
    #[cfg(test)]
    ends_lost: AtomicBool,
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
    Live,
    /// Work holds the device, until this Unix time at the latest: the host deadline of the run that
    /// holds it (since 0.12.198); `None` for work that has none.
    FollowingWork(Option<u64>),
    Paused(LiveViewPause),
    /// `paused` `capture_failed` until this Unix time: the managed stream failed and is tried
    /// again then (S6).
    Retrying(u64),
    Ended(LiveViewEnd),
}

/// What a view with neither a stream nor work shows: the pause its application's backend gives,
/// and before it the managed stream's next try after a failure.
#[derive(Debug, Clone, Copy)]
struct Idle {
    pause: LiveViewPause,
    next_try_unix_ms: Option<u64>,
}

/// The stream a view follows: a session's, with the tap point it was handed to, or the one managed
/// for the views, which is no session's.
struct Followed {
    stream: LiveStream,
    session: Option<Arc<FrameTapPoint>>,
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

/// One picture for a view's surface, RGBA8 top row first, with what places it.
struct Picture<'a> {
    /// `work` for a frame a session took, `stream` for a picture of the device's stream.
    source: LiveViewSource,
    /// The stream's own number of a stream's picture.
    source_seq: Option<u64>,
    /// The application whose session took the frame or handed the stream; none for a picture of
    /// the managed stream.
    session_alias: Option<&'a str>,
    /// What the ledger names a session's frame by, the run that took it included (since 0.12.198);
    /// neither for a picture of a stream, which no record names.
    links: CaptureLinks,
    captured_at_unix_ms: u64,
    written_at_unix_ms: u64,
    device: CaptureExtent,
    image: CaptureExtent,
    /// Device pixels per picture pixel: numerator and denominator.
    scale: (u32, u32),
    geometry: Option<TappedGeometry>,
    pixels: &'a [u8],
}

/// One view.
struct View {
    id: u64,
    connection_id: ConnectionId,
    /// The application `OpenLiveView` named, and its id.
    instance_alias: String,
    instance_id: InstanceId,
    /// What its open's record and its end's share (S5).
    record: ViewRecord,
    /// The tap points of the device's applications, the named application's first.
    taps: Vec<Arc<FrameTapPoint>>,
    mailbox: Arc<FrameMailbox>,
    request: LiveViewRequest,
    settings: LiveViewConfig,
    /// The binding pin survives a control grant. Video evidence does not.
    display: Option<Arc<ViewDisplay>>,
    mapped_bytes: u64,
    /// The backend the open answered (`capture_backend`).
    capture_backend: RuntimeCaptureBackend,
    state: Mutex<ViewState>,
    /// What a serve that reads the device's stream keeps; see the module's locks.
    follow: Mutex<Follow>,
    /// What a press on a device window's video goes by; empty in any other view. Written and emptied
    /// under the state lock alone, so nothing enters it once the window ended.
    press: Arc<PressFrames>,
}

/// A view's own state.
struct ViewState {
    /// `None` once the view ended (the surface was ended and given up).
    surface: Option<surface::ViewSurface>,
    /// A waiting controller still sees video. Once held, only an explicit refresh can publish.
    control: Option<WindowControl>,
    /// The current viewing phase, absent while held. Each serve keeps the phase it began in.
    watching: Option<Arc<ViewDisplay>>,
    shown: ShownStatus,
    expires_at_unix_ms: u64,
    /// When, on the Runtime's monotonic clock, the cap lets the next frame in.
    next_frame_at_monotonic_ms: u64,
    delivered: u64,
    dropped: u64,
    last_frame_unix_ms: Option<u64>,
    /// The heartbeat the surface shows: the latest time any serve read, so it never goes back when
    /// the writer and a request serve the view at once.
    heartbeat_unix_ms: u64,
    /// Whether the mailbox is subscribed to the device's tap points: while the device has no live
    /// stream (the rulings on S3, item 4).
    subscribed: bool,
}

struct WindowControl {
    owner: Arc<Control>,
    held: bool,
}

impl ViewState {
    fn open_at(&self, now_unix_ms: u64) -> bool {
        self.surface.is_some() && now_unix_ms < self.expires_at_unix_ms
    }

    fn held(&self) -> bool {
        self.control.as_ref().is_some_and(|control| control.held)
    }

    fn controlled_by(&self, id: RequestId) -> bool {
        self.control
            .as_ref()
            .is_some_and(|control| control.owner.id() == id && !control.owner.revoked())
    }

    /// The heartbeat of a serve at `now_unix_ms`, never earlier than one written before.
    fn beat(&mut self, now_unix_ms: u64) {
        self.heartbeat_unix_ms = self.heartbeat_unix_ms.max(now_unix_ms);
        if let Some(surface) = self.surface.as_mut() {
            surface.heartbeat(self.heartbeat_unix_ms);
        }
    }
}

/// What a view's serves of the device's stream keep between them.
#[derive(Default)]
struct Follow {
    /// The stream followed.
    stream: Option<LiveStream>,
    /// The sequence of its picture written last; `None` before the first.
    last_sequence: Option<u64>,
    /// The RGBA8 pixels of the picture being written: one buffer, made anew only when a picture
    /// needs more (the rulings on S3, item 9).
    pixels: Vec<u8>,
}

/// What a view's writer waits for before it serves the view again.
enum Wake {
    /// Its mailbox: a frame, a failure, a frame that found no spare or the end; at most this long.
    Mailbox(Duration),
    /// A picture of `stream` newer than `after_sequence`, at most `wait`.
    Stream {
        stream: LiveStream,
        after_sequence: u64,
        wait: Duration,
    },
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
    /// The host deadline, on the Runtime's monotonic clock, of the run that executes under that
    /// lease; `None` when none does.
    work_deadline_monotonic_ms: Option<u64>,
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

fn invalid_control() -> RequestFailure {
    control_refusal(LiveViewCode::ControlInvalid)
}

fn invalid_control_frame() -> RequestFailure {
    control_refusal(LiveViewCode::ControlFrameStale)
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

/// The status `conditions` give a view of `request`: while the device streams (`streaming`),
/// `live`, or `paused` `host_busy` at a cap of 0 (the rulings on S3, item 3); without a stream,
/// the pause they name, `capture_failed` while the managed stream waits for its next try (the
/// rulings on S6, item 5), `following_work` while a lease holds the device, with the run's host
/// deadline as the clocks stand at `now`, else the idle pause (the rulings on S3, item 5).
fn shown_of(
    conditions: &Conditions,
    request: &LiveViewRequest,
    streaming: bool,
    idle: Idle,
    now: RuntimeClockSample,
) -> ShownStatus {
    let phase = if streaming {
        if conditions.level_cap == 0 {
            Phase::Paused(LiveViewPause::HostBusy)
        } else {
            Phase::Live
        }
    } else {
        match (conditions.pause, idle.next_try_unix_ms) {
            (Some(pause), _) => Phase::Paused(pause),
            (None, Some(next_try_unix_ms)) => Phase::Retrying(next_try_unix_ms),
            (None, None) if request.window_for.is_some() => {
                Phase::Paused(LiveViewPause::BackendNotStreaming)
            }
            (None, None) if conditions.working => Phase::FollowingWork(
                conditions
                    .work_deadline_monotonic_ms
                    .map(|deadline| unix_ms_at(deadline, now)),
            ),
            (None, None) => Phase::Paused(idle.pause),
        }
    };
    let (fps_cap, fps_cap_reason) = cap_of(request, conditions.level_cap);
    ShownStatus {
        phase,
        fps_cap,
        fps_cap_reason,
        level: conditions.level,
    }
}

/// The instant `monotonic_ms` of the Runtime's monotonic clock, past or to come, in Unix
/// milliseconds as the two clocks stand at `now`.
pub(super) const fn unix_ms_at(monotonic_ms: u64, now: RuntimeClockSample) -> u64 {
    if monotonic_ms >= now.monotonic_ms {
        now.unix_ms.saturating_add(monotonic_ms - now.monotonic_ms)
    } else {
        now.unix_ms.saturating_sub(now.monotonic_ms - monotonic_ms)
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

/// The pause of a view whose device has no stream and no work (the rulings on S3, item 5):
/// `session_closed` when the named application's latest frame (`latest`; before its first, the
/// backend its open answered, `answered`) is scrcpy's, whose session has a stream while it is open;
/// `backend_not_streaming` for any other backend.
fn idle_pause(latest: Option<LatestFrame>, answered: RuntimeCaptureBackend) -> LiveViewPause {
    let backend = latest.map_or(Some(answered), |latest| runtime_backend(latest.backend));
    if matches!(backend, Some(RuntimeCaptureBackend::Scrcpy)) {
        LiveViewPause::SessionClosed
    } else {
        LiveViewPause::BackendNotStreaming
    }
}

/// The live stream a session of the device keeps (S3): the first one handed to a tap point of the
/// device that has not ended, the named application's first, with that point.
fn session_stream(taps: &[Arc<FrameTapPoint>]) -> Option<Followed> {
    taps.iter().find_map(|tap| {
        let stream = tap.stream()?;
        stream.video_size().is_ok().then(|| Followed {
            stream,
            session: Some(Arc::clone(tap)),
        })
    })
}

/// The latest frame any of `taps` noted since the Runtime started.
fn device_latest(taps: &[Arc<FrameTapPoint>]) -> Option<LatestFrame> {
    taps.iter()
        .filter_map(|tap| tap.latest())
        .max_by_key(|latest| latest.number)
}

/// The picture an original view's slots are made for: the largest of the stream's video (the
/// rulings on S3, item 7), the display its newest picture shows and the latest frame a session of
/// the device took (the rulings on S2, item 5); `None` with none of them. A stream crops a display
/// whose sides are no multiples of its alignment, and a session's frame does not: a view that goes
/// back from the stream to the tap never outgrows its slots for that (the coordinator's rulings of
/// 12-25 on the S6 review, S5).
fn original_size(stream: Option<&LiveStream>, latest: Option<LatestFrame>) -> Option<(u32, u32)> {
    let sides = |extent: CaptureExtent| (extent.width(), extent.height());
    let video = stream.and_then(|stream| stream.video_size().ok().flatten());
    let shown = stream.and_then(|stream| match stream.wait_newer(0, Duration::ZERO) {
        LiveStreamWait::Picture(picture) => {
            picture.geometry().map(|geometry| geometry.logical_display)
        }
        LiveStreamWait::Unchanged | LiveStreamWait::Ended => None,
    });
    [
        video.map(sides),
        shown.map(sides),
        latest.map(|latest| (latest.width, latest.height)),
    ]
    .into_iter()
    .flatten()
    .max_by_key(|(width, height)| u64::from(*width) * u64::from(*height))
}

/// The bytes a spare frame of a view of `taps` holds: the largest latest frame among them, so a
/// frame of any of the device's applications fits; `None` before any took a frame.
fn spare_bytes(taps: &[Arc<FrameTapPoint>]) -> Option<usize> {
    taps.iter()
        .filter_map(|tap| tap.latest())
        .filter_map(|latest| latest.spare_bytes())
        .max()
}

/// Makes the spares the next copies for a view of `taps` go into, in its `mailbox`: of the size its
/// device's frames have (`spare_bytes`), or, before any of its applications took a frame, one for
/// any frame of up to `settings.original_max_edge` a side. The work of a view's open and its
/// writer, never of a session's worker; `false` when the memory is not given or the mailbox failed.
fn ready_spares(
    mailbox: &Arc<FrameMailbox>,
    taps: &[Arc<FrameTapPoint>],
    settings: &LiveViewConfig,
) -> bool {
    match spare_bytes(taps) {
        Some(bytes) => mailbox.keep_ready(bytes),
        None => mailbox.keep_first_ready(settings.original_max_edge),
    }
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

/// The picture of a `width` × `height` frame in a view of `edge`: its width, its height and the
/// scale.
fn picture_size(width: u32, height: u32, edge: LiveViewEdge) -> (u32, u32, (u32, u32)) {
    match edge {
        LiveViewEdge::Scaled { max_edge } => fitted(width, height, max_edge),
        LiveViewEdge::Original {} => (width, height, (1, 1)),
    }
}

/// A tap or a committed control frame, already in display order, resampled to RGBA8 by
/// nearest neighbour. `None` when the pixels do not fit or the memory is not given.
fn resampled(
    source: &[u8],
    format: PixelFormat,
    source_size: (u32, u32),
    image_size: (u32, u32),
) -> Option<Vec<u8>> {
    let channels: usize = match format {
        PixelFormat::Rgb8 => 3,
        PixelFormat::Rgba8 => 4,
    };
    let (source_width, source_height) = (source_size.0 as usize, source_size.1 as usize);
    let expected = source_width
        .checked_mul(source_height)?
        .checked_mul(channels)?;
    if source.len() != expected || source_width == 0 || source_height == 0 {
        return None;
    }
    let (width, height) = (image_size.0 as usize, image_size.1 as usize);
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
            let pixel = source.get(at..at + channels)?;
            pixels.extend_from_slice(pixel.get(..3)?);
            pixels.push(pixel.get(3).copied().unwrap_or(u8::MAX));
        }
    }
    Some(pixels)
}

/// Makes `pixels` hold a `width` × `height` RGBA8 picture's bytes, its memory reused: it is made
/// anew only when a picture needs more than it holds. `false` when the size overflows or the memory
/// is not given.
fn rgba_buffer(pixels: &mut Vec<u8>, width: u32, height: u32) -> bool {
    let Some(bytes) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return false;
    };
    if pixels.len() != bytes {
        pixels.clear();
        if pixels.try_reserve_exact(bytes).is_err() {
            return false;
        }
        pixels.resize(bytes, 0);
    }
    true
}

/// `at` in Unix milliseconds; 0 before the epoch.
fn unix_ms_of(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| u64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

/// The placing parts of a stream picture's geometry, as a slot carries them: only what the backend
/// knows without asking the device (the rulings on S3, item 10), no rotation and no insets.
const fn placed_by_stream(geometry: LiveStreamGeometry) -> TappedGeometry {
    TappedGeometry {
        logical_display: geometry.logical_display,
        rotation: None,
        transform: Some(geometry.transform),
        safe_insets: None,
    }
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

    /// S5, tests: whether the ends of views are left unrecorded.
    #[cfg(test)]
    pub(super) fn ends_lost(&self) -> bool {
        self.ends_lost.load(Ordering::Acquire)
    }
}

impl View {
    fn state(&self) -> MutexGuard<'_, ViewState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn follow(&self) -> MutexGuard<'_, Follow> {
        self.follow.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The pause of the view when its device has no stream and no work (`idle_pause`).
    fn idle_pause(&self) -> LiveViewPause {
        idle_pause(
            self.taps.first().and_then(|tap| tap.latest()),
            self.capture_backend,
        )
    }

    /// Subscribes the mailbox to the device's tap points when `subscribe`, else takes it off them
    /// (the rulings on S3, item 4), under the view's state lock (`state`), which keeps the mark.
    fn set_subscribed(&self, state: &mut ViewState, subscribe: bool) {
        if state.subscribed == subscribe {
            return;
        }
        for tap in &self.taps {
            if subscribe {
                tap.subscribe(&self.mailbox);
            } else {
                tap.unsubscribe(&self.mailbox);
            }
        }
        state.subscribed = subscribe;
    }

    /// The view's entry of `LiveViewStatus` from `state`, at `now_unix_ms`.
    fn entry(&self, state: &ViewState, now_unix_ms: u64) -> LiveViewStatusEntry {
        let (view_state, pause, end) = match state.shown.phase {
            Phase::Live => (LiveViewState::Live, None, None),
            Phase::FollowingWork(_) => (LiveViewState::FollowingWork, None, None),
            Phase::Paused(pause) => (LiveViewState::Paused, Some(pause), None),
            Phase::Retrying(_) => (
                LiveViewState::Paused,
                Some(LiveViewPause::CaptureFailed),
                None,
            ),
            Phase::Ended(end) => (LiveViewState::Ended, None, Some(end)),
        };
        let until_unix_ms = match state.shown.phase {
            Phase::Retrying(next_try_unix_ms) => Some(next_try_unix_ms),
            Phase::FollowingWork(deadline_unix_ms) => deadline_unix_ms,
            Phase::Live | Phase::Paused(_) | Phase::Ended(_) => None,
        };
        LiveViewStatusEntry {
            view_id: self.id,
            instance_alias: self.instance_alias.clone(),
            state: view_state,
            pause,
            end,
            until_unix_ms,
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

/// The writer thread of `view`: it serves the view (`HostShared::pump_live_view`) and waits as the
/// serve says, on the mailbox or on the device's stream, at most [`WAKE_INTERVAL`], until the view
/// ends or the host is gone. A panic of a serve ends the view `internal_failure` and nothing else.
fn serve_view(host: &Weak<HostShared>, view: &Arc<View>) {
    loop {
        let Some(shared) = host.upgrade() else {
            return;
        };
        let served = catch_unwind(AssertUnwindSafe(|| shared.pump_live_view(view, true)));
        let wake = match served {
            Ok(Some(wake)) => wake,
            Ok(None) => return,
            Err(_) => {
                let at = shared.clock.sample().map_or(0, |now| now.unix_ms);
                shared.end_live_view(view, LiveViewEnd::InternalFailure, at, true);
                return;
            }
        };
        drop(shared);
        match wake {
            Wake::Mailbox(wait) => view.mailbox.wait(wait),
            // The picture is read again by the next serve, which writes it within the cap.
            Wake::Stream {
                stream,
                after_sequence,
                wait,
            } => {
                let _ = stream.wait_newer(after_sequence, wait);
            }
        }
    }
}

impl HostShared {
    /// `OpenLiveView` (`contracts/live-view.md`): a view of the device of `instance_alias`, owned
    /// by `connection_id`, whose request is `validated`. See the module's description.
    pub(super) fn open_live_view(
        &self,
        connection_id: ConnectionId,
        validated: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        request: &LiveViewRequest,
    ) -> Result<OperationSuccess, RequestFailure> {
        let operation = ContractLocation::LiveViewOpen;
        if self.live_views.table().stopping {
            return Err(stopping());
        }
        let registered = self.resolve_instance(instance_alias)?;
        let instance_id = registered.instance_id();
        if request
            .window_for
            .is_some_and(|expected| expected != instance_id)
        {
            return Err(denied(RuntimeHostError::request(
                RuntimeErrorCode::InstanceUnknown,
                HostLocation::ResolveRuntimeInstance,
                RuntimeErrorCode::InstanceUnknown,
            )));
        }
        let window = request.window_for.is_some();
        let kernel = self.execution().map_err(failed)?;
        let named_tap = kernel.frame_tap(instance_alias);
        let named_latest = named_tap.latest();
        let unsupported = || {
            denied(
                refusal(LiveViewCode::Unsupported, operation)
                    .with_outcome_values(|outcome| outcome.alias(instance_alias)),
            )
        };
        let settings = self.live_view_settings().map_err(failed)?;
        let mut phone_unchecked = false;
        let (capture_backend, display) = if window {
            let display = self
                .window_display(&registered, &settings.display_stream, request.ios_window)
                .map_err(failed)?
                .ok_or_else(unsupported)?;
            if display.has_no_video() {
                phone_unchecked = !self.admit_ios_window(validated, &registered)?;
                (RuntimeCaptureBackend::AcibScreenCapture, Some(display))
            } else {
                (RuntimeCaptureBackend::Scrcpy, Some(display))
            }
        } else {
            let resolved = self.resolve_registered_backend(&registered)?;
            let backend = view_capture_backend(named_latest, &resolved).ok_or_else(unsupported)?;
            let display = self
                .view_display(instance_id, &settings.display_stream)
                .map_err(failed)?;
            (backend, display)
        };
        let no_video = display.as_ref().is_some_and(ViewDisplay::has_no_video);
        let mut taps = vec![named_tap];
        taps.extend(
            self.device_aliases(instance_id)
                .map_err(failed)?
                .iter()
                .filter(|alias| alias.as_str() != instance_alias)
                .map(|alias| kernel.frame_tap(alias)),
        );
        let conditions = self
            .live_view_conditions(instance_id, instance_alias, &settings)
            .map_err(failed)?;
        let now = self.clock.sample().map_err(failed)?;
        // The rulings on S3, item 6: `stream` when the device has a live stream now, a session's or
        // (S6) the managed one; and its video size as it is now, for an original view (item 7).
        let managed = display
            .as_ref()
            .map(|display| self.peek_display(display, conditions.pause.is_none(), now))
            .unwrap_or_default();
        let streamed = session_stream(&taps)
            .map(|followed| followed.stream)
            .or(managed.stream);
        let streaming =
            streamed.is_some() && !display.as_ref().is_some_and(ViewDisplay::checks_video);
        let bound = match request.edge {
            LiveViewEdge::Scaled { max_edge } => SurfaceBound::LongestEdge(max_edge),
            LiveViewEdge::Original {} => {
                let (width, height) = original_size(streamed.as_ref(), device_latest(&taps))
                    .ok_or_else(|| {
                        denied(
                            refusal(LiveViewCode::FrameSizeUnknown, operation)
                                .with_outcome_values(|outcome| outcome.alias(instance_alias)),
                        )
                    })?;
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
        let shown = shown_of(
            &conditions,
            request,
            streaming,
            Idle {
                pause: idle_pause(named_latest, capture_backend),
                next_try_unix_ms: managed.next_try_unix_ms,
            },
            now,
        );
        // The spares the first copies go into, made here, never on a session's worker, the device's
        // very first frame's too. A view that follows the device's stream takes no frame of the tap
        // and makes none.
        let mailbox = Arc::new(FrameMailbox::new());
        let subscribe = !window && !streaming;
        if subscribe {
            // One the memory is not given for now is made by the writer, or the view ends.
            let _ = ready_spares(&mailbox, &taps, &settings);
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
        let display = display.map(Arc::new);
        let press = Arc::new(PressFrames::new(PressSettings::of(&settings.control)));
        let view = Arc::new(View {
            id: view_id,
            connection_id,
            instance_alias: instance_alias.to_owned(),
            instance_id,
            record: self.live_view_record(validated, instance_id),
            taps,
            mailbox,
            request: *request,
            settings,
            display: display.clone(),
            mapped_bytes: answered.bytes,
            capture_backend,
            state: Mutex::new(ViewState {
                surface: Some(surface),
                control: None,
                watching: display,
                shown,
                expires_at_unix_ms,
                next_frame_at_monotonic_ms: now.monotonic_ms,
                delivered: 0,
                dropped: 0,
                last_frame_unix_ms: None,
                heartbeat_unix_ms: now.unix_ms,
                subscribed: subscribe,
            }),
            follow: Mutex::new(Follow::default()),
            press,
        });
        if subscribe {
            for tap in &view.taps {
                tap.subscribe(&view.mailbox);
            }
        }
        if !window && shown.fps_cap > 0 {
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
        // S5: recorded under the table's lock, which every end takes before it is recorded, so the
        // open is always the first of the view's two records.
        self.record_live_view_opened(&view.record, view_id);
        table.open.insert(view_id, Arc::clone(&view));
        let line = table.memory_line(LiveViewCode::SurfaceMapped);
        drop(table);
        self.live_views.keep_thread(handle);
        self.fatal.report_live_view_memory(&line);
        // Count this view before answering, even if its writer has not run yet. Closing another
        // window straight after this answer must not take down their shared stream. The keeper
        // still performs the open, and the writer and request use the same idempotent demand.
        if view.display.is_some() && conditions.level_cap > 0 {
            match self.live_view_session(&view, view.display.as_deref()) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    self.managed_stream(
                        &view,
                        view.display.as_deref(),
                        &conditions,
                        false,
                        true,
                        now,
                    );
                }
                Err(end) => {
                    self.end_live_view(&view, end, now.unix_ms, true);
                }
            }
        }
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::LiveViewOpened {
                opened: Box::new(LiveViewOpened {
                    view_id,
                    surface: answered,
                    source: if (window && !no_video) || streaming {
                        LiveViewSource::Stream
                    } else {
                        LiveViewSource::Work
                    },
                    capture_backend,
                    fps_cap: shown.fps_cap,
                    fps_cap_reason: shown.fps_cap_reason,
                    expires_at_unix_ms,
                    phone_unchecked,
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
        self.pump_live_view(&view, true);
        let now = self.clock.sample().map_err(failed)?;
        let expires_at_unix_ms = {
            let mut state = view.state();
            if matches!(state.shown.phase, Phase::Ended(_)) {
                return Err(unknown(operation));
            }
            if state.control.is_some() && !state.open_at(now.unix_ms) {
                drop(state);
                self.end_live_view(&view, LiveViewEnd::Expired, now.unix_ms, true);
                return Err(unknown(operation));
            }
            state.expires_at_unix_ms = now.unix_ms.saturating_add(view.request.ttl_ms);
            if let Some(control) = &state.control {
                control.owner.set_view_expiry(state.expires_at_unix_ms);
            }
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
    /// `closed`; the answer carries its counts, which its surface's header holds too. A close never
    /// reads the device's stream, so it never waits for the view's writer. A view not open for
    /// `connection_id` is `live_view_unknown`.
    pub(super) fn close_live_view(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
    ) -> Result<OperationSuccess, RequestFailure> {
        let operation = ContractLocation::LiveViewClose;
        let view = self
            .open_live_view_of(connection_id, view_id)
            .ok_or_else(|| unknown(operation))?;
        // A close may need host reads before the final counts. Disallow writes first.
        if let Some(control) = &view.state().control {
            control.owner.revoke();
        }
        self.pump_live_view(&view, false);
        let now = self.clock.sample().map_err(|error| {
            // Returning the claim detaches it. Even if this final read fails, the window must
            // already be ended so that detaching cannot restart its video.
            if view.request.window_for.is_some() {
                self.end_live_view(&view, LiveViewEnd::InternalFailure, 0, true);
            }
            failed(error)
        })?;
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
            self.pump_live_view(view, true);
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
    /// writer threads are joined (a writer waiting on a stream wakes within [`WAKE_INTERVAL`]). The
    /// managed streams (S6) begin to close on their keepers' threads; the shutdown joins those at
    /// its end (`HostShared::finish_display_stop`).
    pub(super) fn stop_live_views(&self) {
        self.begin_display_stop();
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

    /// The owning connection's dedicated window, on the same device as at its open. This is
    /// deliberately not a serve: no request for control can start a stream or renew the window.
    fn control_view(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
    ) -> Result<Arc<View>, RequestFailure> {
        if self.live_views.table().stopping {
            return Err(invalid_control());
        }
        let view = self
            .open_live_view_of(connection_id, view_id)
            .filter(|view| view.request.window_for == Some(view.instance_id))
            .ok_or_else(invalid_control)?;
        let display = view.display.as_ref().ok_or_else(invalid_control)?;
        if !self.window_current(display, None).map_err(failed)? {
            return Err(invalid_control());
        }
        Ok(view)
    }

    /// Verify the window separately from the scheduler's grant: neither confers the other.
    /// A valid window at a level that permits no frame is unavailable (`None`), distinct
    /// from a window the caller does not own or whose binding has gone.
    pub(super) fn control_window(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
        alias: &str,
    ) -> Result<Option<(InstanceId, u64)>, RequestFailure> {
        let view = self.control_view(connection_id, view_id)?;
        let level = self.live_view_level(view.instance_id).map_err(failed)?;
        let now = self.clock.sample().map_err(failed)?;
        let state = view.state();
        if view.instance_alias != alias || !state.open_at(now.unix_ms) {
            return Err(invalid_control());
        }
        if view.settings.level_cap(level) == 0 {
            return Ok(None);
        }
        Ok(Some((view.instance_id, state.expires_at_unix_ms)))
    }

    /// `live_view.control.*` as the window read it when it opened, which every takeover of it keeps.
    pub(super) fn window_control_settings(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
    ) -> Result<LiveViewControlSettings, RequestFailure> {
        self.open_live_view_of(connection_id, view_id)
            .map(|view| view.settings.control)
            .ok_or_else(invalid_control)
    }

    /// Attach the revocation handle before queuing. While waiting, the video runs as usual.
    pub(super) fn attach_control(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
        control: Arc<Control>,
    ) -> Result<(), RequestFailure> {
        let view = self.control_view(connection_id, view_id)?;
        let display = view.display.as_ref().ok_or_else(invalid_control)?;
        let now = self.clock.sample().map_err(failed)?;
        if control.connection_id() != connection_id
            || control.view_id() != view_id
            || control.instance_id() != view.instance_id
            || view.instance_alias != control.alias()
            || !display.watch_control(&control)
        {
            return Err(invalid_control());
        }
        let mut state = view.state();
        if !state.open_at(now.unix_ms) || state.control.is_some() || control.revoked() {
            control.revoke();
            return Err(invalid_control());
        }
        control.set_view_expiry(state.expires_at_unix_ms);
        state.control = Some(WindowControl {
            owner: control,
            held: false,
        });
        Ok(())
    }

    /// A grant replaces video in this window alone. The state lock serializes the switch with
    /// the last possible stream write; the follow buffer is released without holding that lock.
    pub(super) fn hold_control_window(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
        control_id: RequestId,
    ) -> Result<(), RequestFailure> {
        let view = self.control_view(connection_id, view_id)?;
        let now = self.clock.sample().map_err(failed)?;
        let watching = {
            let mut state = view.state();
            if !state.open_at(now.unix_ms) || !state.controlled_by(control_id) {
                return Err(invalid_control());
            }
            if state.held() {
                return Ok(());
            }
            let shown = ShownStatus {
                phase: Phase::FollowingWork(None),
                ..state.shown
            };
            let surface = state.surface.as_mut().ok_or_else(invalid_control)?;
            if let Err(error) = surface.set_status(shown) {
                drop(state);
                return Err(self.control_surface_failure(&view, error, now.unix_ms));
            }
            state.control.as_mut().ok_or_else(invalid_control)?.held = true;
            state.shown = shown;
            state.beat(now.unix_ms);
            if let Some(display) = &state.watching {
                display.retire_video();
            }
            // The surface shows the controller's own frames from now on.
            view.press.clear();
            state.watching.take()
        };
        if let Some(display) = watching {
            display.forget_video();
            self.leave_display(view.id, &display, now.monotonic_ms);
        }
        *view.follow() = Follow::default();
        Ok(())
    }

    /// Whether the window `view_id`, which `control_id` controls, shows live video now.
    pub(super) fn control_window_live(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
        control_id: RequestId,
    ) -> Result<bool, RequestFailure> {
        let view = self.control_view(connection_id, view_id)?;
        let state = view.state();
        if !state.controlled_by(control_id) {
            return Err(invalid_control());
        }
        Ok(state.shown.phase == Phase::Live)
    }

    /// In the place of [`Self::hold_control_window`] for a control that acts on the window's video:
    /// it checks the same, that the window's lease runs and the control is this one, and switches
    /// nothing. The window is not held, so it goes on as one that is only watched, and handing back
    /// restores nothing. From here on it keeps its frames for a press, the one it shows now first,
    /// and the memory of them is the answer. Said again, it only checks. It does not ask whether the
    /// control has the device: call it once it does.
    pub(super) fn watch_control_window(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
        control_id: RequestId,
    ) -> Result<Arc<PressFrames>, RequestFailure> {
        let view = self.control_view(connection_id, view_id)?;
        let now = self.clock.sample().map_err(failed)?;
        // Under the lock an end and a hand-back empty the memory under: neither can come between
        // the check and the keeping.
        let state = view.state();
        if !state.open_at(now.unix_ms) || !state.controlled_by(control_id) || state.held() {
            return Err(invalid_control());
        }
        view.press.keep();
        Ok(Arc::clone(&view.press))
    }

    /// A press of `control` keeps its window for `lasting` from now at least, since nothing on its
    /// connection can renew the window before the press is answered: never for less than it had, and
    /// never past a view's longest lease from now. Nothing is recorded, as of a renewal.
    pub(super) fn keep_control_window(
        &self,
        control: &Control,
        lasting: Duration,
    ) -> Result<(), RequestFailure> {
        let view = self.control_view(control.connection_id(), control.view_id())?;
        let now = self.clock.sample().map_err(failed)?;
        let lasting_ms = u64::try_from(lasting.as_millis())
            .unwrap_or(u64::MAX)
            .min(MAX_LIVE_VIEW_TTL_MS);
        let until = now.unix_ms.saturating_add(lasting_ms);
        let mut state = view.state();
        if !state.open_at(now.unix_ms) || !state.controlled_by(control.id()) {
            return Err(invalid_control());
        }
        if until > state.expires_at_unix_ms {
            state.expires_at_unix_ms = until;
            control.set_view_expiry(until);
        }
        Ok(())
    }

    /// The next serve resumes video. A late cleanup of a previous holder cannot disturb a new one.
    pub(super) fn detach_control(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
        control_id: RequestId,
    ) {
        let Some(view) = self.open_live_view_of(connection_id, view_id) else {
            return;
        };
        let mut state = view.state();
        if let Some(control) = state
            .control
            .take_if(|control| control.owner.id() == control_id)
        {
            control.owner.revoke();
            view.press.hand_back();
            if control.held && state.surface.is_some() {
                state.watching = view
                    .display
                    .as_ref()
                    .map(|display| Arc::new(display.resumed()));
                state.next_frame_at_monotonic_ms = 0;
            }
        }
    }

    /// Publish a committed frame from the controller's own session, never a stream picture or
    /// a mailbox copy. Resample outside the lock; check the grant and binding again afterwards.
    pub(super) fn publish_live_control(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
        control_id: RequestId,
        alias: &str,
        frame_id: FrameId,
        frame: &Frame,
    ) -> Result<(u64, u64, u32, u32), RequestFailure> {
        let view = self.control_view(connection_id, view_id)?;
        let now = self.clock.sample().map_err(failed)?;
        {
            let state = view.state();
            if view.instance_alias != alias
                || !state.open_at(now.unix_ms)
                || !state.held()
                || !state.controlled_by(control_id)
            {
                return Err(invalid_control());
            }
        }
        let device =
            CaptureExtent::new(frame.width, frame.height).ok_or_else(invalid_control_frame)?;
        let geometry = TappedGeometry::of(&frame.geometry)
            .filter(|geometry| geometry.transform.is_some() && geometry.logical_display == device)
            .ok_or_else(invalid_control_frame)?;
        frame
            .validate_layout()
            .map_err(|_| invalid_control_frame())?;
        let (width, height, scale) = picture_size(frame.width, frame.height, view.request.edge);
        let image = CaptureExtent::new(width, height).ok_or_else(invalid_control_frame)?;
        let pixels = resampled(
            &frame.pixels,
            frame.pixel_format,
            (frame.width, frame.height),
            (width, height),
        )
        .ok_or_else(|| self.control_surface_failure(&view, WriteRefusal::Failed, now.unix_ms))?;
        self.control_window(connection_id, view_id, alias)?
            .ok_or_else(|| control_refusal(LiveViewCode::ControlUnavailable))?;
        let now = self.clock.sample().map_err(failed)?;
        let picture = Picture {
            source: LiveViewSource::Work,
            source_seq: None,
            session_alias: Some(alias),
            links: CaptureLinks::from(Some(frame_id)),
            captured_at_unix_ms: unix_ms_of(frame.captured_at),
            written_at_unix_ms: now.unix_ms,
            device,
            image,
            scale,
            geometry: Some(geometry),
            pixels: &pixels,
        };
        let mut state = view.state();
        if !state.open_at(now.unix_ms) || !state.held() || !state.controlled_by(control_id) {
            return Err(invalid_control());
        }
        let surface = state.surface.as_mut().ok_or_else(invalid_control)?;
        let (frame_seq, geometry_seq) = match surface.write(&picture) {
            Ok(sequences) => sequences,
            Err(error) => {
                drop(state);
                return Err(self.control_surface_failure(&view, error, now.unix_ms));
            }
        };
        state.delivered = state.delivered.saturating_add(1);
        state.last_frame_unix_ms = Some(now.unix_ms);
        state.beat(now.unix_ms);
        Ok((frame_seq, geometry_seq, width, height))
    }

    fn control_surface_failure(&self, view: &View, error: WriteRefusal, at: u64) -> RequestFailure {
        let end = match error {
            WriteRefusal::Outgrew => LiveViewEnd::GeometryOutgrew,
            WriteRefusal::Failed => LiveViewEnd::InternalFailure,
        };
        self.end_live_view(view, end, at, true);
        failed(RuntimeHostError::request(
            LiveViewCode::ControlUnavailable,
            ContractLocation::LiveViewControl,
            RuntimeErrorCode::RuntimeUnavailable,
        ))
    }

    /// The aliases of the applications of `instance_id`'s device, itself included.
    pub(super) fn device_aliases(&self, instance_id: InstanceId) -> RuntimeHostResult<Vec<String>> {
        let members = self.device_members(instance_id);
        let registry = lock(&self.registered_instances, ContractLocation::LiveViewStatus)?;
        Ok(members
            .iter()
            .filter_map(|member| registry.get(member))
            .map(|registered| registered.instance_alias.clone())
            .collect())
    }

    /// The same device-wide limit for video and a controller, without taking the scheduler lock.
    fn live_view_level(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<PerformanceControlLevel> {
        let mut level = PerformanceControlLevel::Normal;
        for alias in self.device_aliases(instance_id)? {
            level = level.max(self.performance_control_directive(&alias)?.level);
        }
        Ok(level)
    }

    /// What a view of the application `instance_alias` (`instance_id`) follows now, each read
    /// under its own lock alone: whether the application is still registered, a fence, a lend
    /// and the highest performance level among the device's applications, whether a lease holds the
    /// device, and the host deadline of the run that executes under that lease.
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
        for member in self.device_members(instance_id) {
            fenced |= self.resource_fenced(member)?;
            lent |= self.instance_lent(member)?;
        }
        let level = self.live_view_level(instance_id)?;
        let lease_id = lock(&self.scheduler, operation)?
            .active_lease(instance_id)
            .map(|lease| lease.token().lease_id());
        let work_deadline_monotonic_ms = match lease_id {
            Some(lease_id) => self.run_deadline_of_lease(lease_id)?,
            None => None,
        };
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
            working: lease_id.is_some(),
            work_deadline_monotonic_ms,
            removed,
        })
    }

    /// A preview has fixed mailbox subscriptions. A window has none: prefer its own tap, then
    /// look at the current members, including applications that joined after the open. Check
    /// the actual membership again after taking a handle. A departing source loses only its
    /// place as a source; losing the window's own registration ends the window.
    fn live_view_session(
        &self,
        view: &View,
        display: Option<&ViewDisplay>,
    ) -> Result<Option<Followed>, LiveViewEnd> {
        if view.request.window_for.is_none() {
            return Ok(session_stream(&view.taps));
        }
        let display = display.ok_or(LiveViewEnd::InternalFailure)?;
        if display.video_refused() {
            return Err(LiveViewEnd::StreamFailed);
        }
        let named = view.taps.first().ok_or(LiveViewEnd::InternalFailure)?;
        let own = session_stream(std::slice::from_ref(named));
        if own.is_none() && self.in_group_of_several(view.instance_id) {
            let kernel = self.execution().map_err(|_| LiveViewEnd::InternalFailure)?;
            let others = self
                .others_on_device(view.instance_id)
                .map_err(|_| LiveViewEnd::InternalFailure)?;
            for (id, alias) in others {
                let tap = kernel.frame_tap(&alias);
                if let Some(followed) = session_stream(std::slice::from_ref(&tap))
                    && self
                        .window_current(display, Some((id, &alias)))
                        .map_err(|_| LiveViewEnd::InternalFailure)?
                {
                    return Ok(Some(followed));
                }
            }
        }
        if !self
            .window_current(display, None)
            .map_err(|_| LiveViewEnd::InternalFailure)?
        {
            return Err(LiveViewEnd::InstanceRemoved);
        }
        Ok(own)
    }

    /// Serves `view` now: its lease, its state, whether it follows the device's stream or the
    /// tap, the frame or the picture due, its counts, its heartbeat, its spares and its gate.
    /// `reads_stream`: whether this serve may read the device's stream (the writer and a request
    /// that reads the view; never a close). Returns what the view's writer waits for before the
    /// next serve, or `None` once the view has ended (by this serve or before).
    fn pump_live_view(&self, view: &View, reads_stream: bool) -> Option<Wake> {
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
        // Do not start a window's first open or a retry on a serve that expires it.
        if view.request.window_for.is_some() && now.unix_ms >= view.state().expires_at_unix_ms {
            self.end_live_view(view, LiveViewEnd::Expired, now.unix_ms, true);
            return None;
        }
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
        let (held, watching) = {
            let state = view.state();
            if matches!(state.shown.phase, Phase::Ended(_)) {
                return None;
            }
            (state.held(), state.watching.clone())
        };
        if held {
            // While held only validate the pin. Neither a newly joined member's stream nor
            // the managed stream may replace the controller's published frame.
            let end = match view
                .display
                .as_ref()
                .map(|display| self.window_current(display, None))
            {
                Some(Ok(true)) => None,
                Some(Ok(false)) => Some(LiveViewEnd::InstanceRemoved),
                Some(Err(_)) | None => Some(LiveViewEnd::InternalFailure),
            };
            if let Some(end) = end {
                self.end_live_view(view, end, now.unix_ms, true);
                return None;
            }
            let mut state = view.state();
            if state.held() {
                state.beat(now.unix_ms);
                return Some(Wake::Mailbox(WAKE_INTERVAL));
            }
            // Released while checking the binding. Start afresh with the current session.
            return Some(Wake::Mailbox(Duration::ZERO));
        }
        let display = watching.as_deref();
        let session = match self.live_view_session(view, display) {
            Ok(session) => session,
            Err(end) => {
                return self.end_video_phase(view, display, end, now.unix_ms);
            }
        };
        let managed = self.managed_stream(
            view,
            display,
            &conditions,
            session.is_some(),
            reads_stream,
            now,
        );
        let idle = Idle {
            pause: view.idle_pause(),
            next_try_unix_ms: managed.next_try_unix_ms,
        };
        let followed = session.or_else(|| {
            managed.stream.map(|stream| Followed {
                stream,
                session: None,
            })
        });
        let followed = match (followed, display) {
            (Some(source), Some(display)) if reads_stream && conditions.level_cap > 0 => {
                match self.window_video_ready(display, &source.stream) {
                    Ok(true) => Some(source),
                    Ok(false) => None,
                    Err(end) => {
                        return self.end_video_phase(view, Some(display), end, now.unix_ms);
                    }
                }
            }
            (source, _) => source,
        };
        if display.is_some_and(ViewDisplay::video_retired) {
            return Some(Wake::Mailbox(Duration::ZERO));
        }
        let served = match followed {
            // At a cap of 0 the stream is not read (the rulings on S3, item 3).
            Some(followed) if reads_stream && conditions.level_cap > 0 => {
                self.follow_live_stream(view, display, &conditions, idle, &followed, now)
            }
            followed => {
                self.serve_live_view(view, display, &conditions, idle, followed.is_some(), now)
            }
        };
        match served {
            Ok(wake) => wake,
            Err(end) => self.end_video_phase(view, display, end, now.unix_ms),
        }
    }

    /// What the stream managed for the views (S6) gives `view` now, with no lock of the view held.
    /// A view that reads streams (`reads_stream`) says here that it wants it, or, while a session
    /// of the device streams (`session`) or the level allows no frame, that it does not; one that
    /// closes only looks. Nothing for a view whose settings name no application of the device, and
    /// for an iPhone's window, which has no video.
    fn managed_stream(
        &self,
        view: &View,
        display: Option<&ViewDisplay>,
        conditions: &Conditions,
        session: bool,
        reads_stream: bool,
        now: RuntimeClockSample,
    ) -> DisplayRead {
        let Some(display) = display.filter(|display| !display.has_no_video()) else {
            return DisplayRead::default();
        };
        let free = conditions.pause.is_none();
        if !reads_stream {
            return self.peek_display(display, free, now);
        }
        if session || conditions.level_cap == 0 {
            self.leave_display(view.id, display, now.monotonic_ms);
            return DisplayRead::default();
        }
        self.use_display(view.id, display, free, now, &|| {
            let state = view.state();
            state.held() || matches!(state.shown.phase, Phase::Ended(_))
        })
    }

    /// [`Self::pump_live_view`] of the frame tap, under the view's lock: `Err` with the end the
    /// view meets. `streaming`: the device has a live stream, which this serve does not read; the
    /// view stays off the tap points then.
    fn serve_live_view(
        &self,
        view: &View,
        display: Option<&ViewDisplay>,
        conditions: &Conditions,
        idle: Idle,
        streaming: bool,
        now: RuntimeClockSample,
    ) -> Result<Option<Wake>, LiveViewEnd> {
        // With no stream, the stream followed last (and the last picture it holds) and the buffer
        // are let go, unless a serve that reads a stream holds them now; never waited for.
        if !streaming
            && let Ok(mut follow) = view.follow.try_lock()
            && !display.is_some_and(ViewDisplay::video_retired)
        {
            *follow = Follow::default();
        }
        let mut state = view.state();
        if matches!(state.shown.phase, Phase::Ended(_)) {
            return Ok(None);
        }
        if now.unix_ms >= state.expires_at_unix_ms {
            return Err(LiveViewEnd::Expired);
        }
        if state.held() || display.is_some_and(ViewDisplay::video_retired) {
            state.beat(now.unix_ms);
            return Ok(Some(Wake::Mailbox(WAKE_INTERVAL)));
        }
        // A view that joins the tap points has its spares before the first frame can reach it.
        let subscribe = view.request.window_for.is_none() && !streaming;
        if subscribe
            && !state.subscribed
            && !ready_spares(&view.mailbox, &view.taps, &view.settings)
        {
            return Err(LiveViewEnd::InternalFailure);
        }
        view.set_subscribed(&mut state, subscribe);
        let taken = view.mailbox.take();
        if taken.failed {
            return Err(LiveViewEnd::InternalFailure);
        }
        let shown = shown_of(conditions, &view.request, streaming, idle, now);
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
                let (width, height, scale) =
                    picture_size(frame.width, frame.height, view.request.edge);
                let pixels = resampled(
                    &frame.pixels,
                    frame.pixel_format,
                    (frame.width, frame.height),
                    (width, height),
                )
                .ok_or(LiveViewEnd::InternalFailure)?;
                let picture = Picture {
                    source: LiveViewSource::Work,
                    source_seq: None,
                    session_alias: Some(&frame.session_alias),
                    links: frame.links,
                    captured_at_unix_ms: unix_ms_of(frame.captured_at),
                    written_at_unix_ms: now.unix_ms,
                    device: CaptureExtent::new(frame.width, frame.height)
                        .ok_or(LiveViewEnd::InternalFailure)?,
                    image: CaptureExtent::new(width, height).ok_or(LiveViewEnd::InternalFailure)?,
                    scale,
                    geometry: frame.geometry,
                    pixels: &pixels,
                };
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
        state.beat(now.unix_ms);
        // The spares the next copies go into, made here: never on a session's worker.
        if state.subscribed && !ready_spares(&view.mailbox, &view.taps, &view.settings) {
            return Err(LiveViewEnd::InternalFailure);
        }
        if shown.fps_cap == 0 || !state.subscribed {
            view.mailbox.shut_gate();
            return Ok(Some(Wake::Mailbox(WAKE_INTERVAL)));
        }
        let due_in_ms = state
            .next_frame_at_monotonic_ms
            .saturating_sub(now.monotonic_ms);
        if due_in_ms == 0 {
            view.mailbox.open_gate();
            Ok(Some(Wake::Mailbox(WAKE_INTERVAL)))
        } else {
            view.mailbox.shut_gate();
            Ok(Some(Wake::Mailbox(
                WAKE_INTERVAL.min(Duration::from_millis(due_in_ms)),
            )))
        }
    }

    /// [`Self::pump_live_view`] of a view whose device has a live stream this serve reads
    /// (`followed`, a session's or the managed one; the rulings on S3, items 3, 4, 8, 9 and 11):
    /// `Err` with the end the view meets. Under the view's follow lock the view stays
    /// off the tap points, shows `live`, and once the cap lets the next picture in, takes the
    /// stream's newest picture newer than the one it wrote, if any, resamples it into its own
    /// buffer outside the view's state lock and writes it, counting the pictures the stream
    /// numbered in between as dropped. A stream that ended meanwhile hands the serve to the tap.
    fn follow_live_stream(
        &self,
        view: &View,
        display: Option<&ViewDisplay>,
        conditions: &Conditions,
        idle: Idle,
        followed: &Followed,
        now: RuntimeClockSample,
    ) -> Result<Option<Wake>, LiveViewEnd> {
        let stream = &followed.stream;
        let mut follow = view.follow();
        if display.is_some_and(ViewDisplay::video_retired) {
            return Ok(Some(Wake::Mailbox(Duration::ZERO)));
        }
        if !follow
            .stream
            .as_ref()
            .is_some_and(|followed| followed.same_stream(stream))
        {
            follow.stream = Some(stream.clone());
            follow.last_sequence = None;
        }
        let shown = shown_of(conditions, &view.request, true, idle, now);
        let due_in_ms = {
            let mut state = view.state();
            if matches!(state.shown.phase, Phase::Ended(_)) {
                *follow = Follow::default();
                return Ok(None);
            }
            if now.unix_ms >= state.expires_at_unix_ms {
                return Err(LiveViewEnd::Expired);
            }
            if state.held() || display.is_some_and(ViewDisplay::video_retired) {
                *follow = Follow::default();
                state.beat(now.unix_ms);
                return Ok(Some(Wake::Mailbox(WAKE_INTERVAL)));
            }
            view.set_subscribed(&mut state, false);
            // A frame the tap gave before the view left it is not written.
            let taken = view.mailbox.take();
            if taken.failed {
                return Err(LiveViewEnd::InternalFailure);
            }
            let mut left_out = taken.left_out;
            if let Some(frame) = taken.frame {
                left_out = left_out.saturating_add(1);
                TappedFrame::give_back(frame);
            }
            let state = &mut *state;
            let surface = state.surface.as_mut().ok_or(LiveViewEnd::InternalFailure)?;
            if shown != state.shown {
                surface
                    .set_status(shown)
                    .map_err(|_| LiveViewEnd::InternalFailure)?;
                state.shown = shown;
            }
            if left_out > 0 {
                surface.add_dropped(left_out);
                state.dropped = state.dropped.saturating_add(left_out);
            }
            state.beat(now.unix_ms);
            state
                .next_frame_at_monotonic_ms
                .saturating_sub(now.monotonic_ms)
        };
        if due_in_ms > 0 {
            return Ok(Some(Wake::Mailbox(
                WAKE_INTERVAL.min(Duration::from_millis(due_in_ms)),
            )));
        }
        let after_sequence = follow.last_sequence.unwrap_or(0);
        let picture = match stream.wait_newer(after_sequence, Duration::ZERO) {
            LiveStreamWait::Picture(picture) => picture,
            LiveStreamWait::Unchanged => {
                return Ok(Some(Wake::Stream {
                    stream: stream.clone(),
                    after_sequence,
                    wait: WAKE_INTERVAL,
                }));
            }
            LiveStreamWait::Ended => {
                drop(follow);
                if view.request.window_for.is_some() {
                    // Another member may already be streaming. Select again before starting
                    // a managed stream for this window.
                    return Ok(Some(Wake::Mailbox(Duration::ZERO)));
                }
                // The managed stream as it is now: it may be the one that ended.
                let managed = self.managed_stream(view, display, conditions, false, true, now);
                let idle = Idle {
                    next_try_unix_ms: managed.next_try_unix_ms,
                    ..idle
                };
                return self.serve_live_view(view, display, conditions, idle, false, now);
            }
        };
        let follow = &mut *follow;
        let sequence = picture.sequence();
        let came = view
            .request
            .window_for
            .is_some()
            .then(|| view.press.came(stream, sequence, now.monotonic_ms));
        let (source_width, source_height) = picture.size();
        let device =
            CaptureExtent::new(source_width, source_height).ok_or(LiveViewEnd::InternalFailure)?;
        let (width, height, scale) = picture_size(source_width, source_height, view.request.edge);
        let image = CaptureExtent::new(width, height).ok_or(LiveViewEnd::InternalFailure)?;
        if !rgba_buffer(&mut follow.pixels, width, height)
            || !picture.write_rgba8(width, height, &mut follow.pixels)
        {
            return Err(LiveViewEnd::InternalFailure);
        }
        let written = Picture {
            source: LiveViewSource::Stream,
            source_seq: Some(sequence),
            session_alias: followed.session.as_ref().map(|tap| tap.alias()),
            links: CaptureLinks::default(),
            captured_at_unix_ms: unix_ms_of(picture.captured_at()),
            written_at_unix_ms: now.unix_ms,
            device,
            image,
            scale,
            geometry: picture.geometry().map(placed_by_stream),
            pixels: &follow.pixels,
        };
        // The worker may have withdrawn the handle while we were sampling. Tap points are
        // keyed by alias and outlive removal, so check this exact stream, not just its alias.
        if view.request.window_for.is_some()
            && followed.session.as_ref().is_some_and(|tap| {
                tap.stream()
                    .is_none_or(|current| !current.same_stream(stream))
            })
        {
            *follow = Follow::default();
            return Ok(Some(Wake::Mailbox(Duration::ZERO)));
        }
        let mut state = view.state();
        if matches!(state.shown.phase, Phase::Ended(_)) {
            drop(state);
            *follow = Follow::default();
            return Ok(None);
        }
        if display.is_some_and(ViewDisplay::window_revoked) {
            return Err(LiveViewEnd::InstanceRemoved);
        }
        // The grant may have arrived while the video was being sampled outside this lock.
        if state.held() || display.is_some_and(ViewDisplay::video_retired) {
            *follow = Follow::default();
            state.beat(now.unix_ms);
            return Ok(Some(Wake::Mailbox(WAKE_INTERVAL)));
        }
        let state = &mut *state;
        let surface = state.surface.as_mut().ok_or(LiveViewEnd::InternalFailure)?;
        let numbers = surface.write(&written).map_err(|refused| match refused {
            WriteRefusal::Outgrew => LiveViewEnd::GeometryOutgrew,
            WriteRefusal::Failed => LiveViewEnd::InternalFailure,
        })?;
        if let Some(came) = came {
            let image = (width, height);
            view.press.wrote(stream, picture, numbers, image, came);
        }
        // The pictures the stream numbered past the one written last: the cap's and the
        // writer's, dropped (the rulings on S3, item 8).
        let skipped = follow
            .last_sequence
            .map_or(0, |last| sequence.saturating_sub(last).saturating_sub(1));
        if skipped > 0 {
            surface.add_dropped(skipped);
            state.dropped = state.dropped.saturating_add(skipped);
        }
        state.delivered = state.delivered.saturating_add(1);
        state.last_frame_unix_ms = Some(now.unix_ms);
        let interval_ms = frame_interval_ms(shown.fps_cap);
        state.next_frame_at_monotonic_ms = now.monotonic_ms.saturating_add(interval_ms);
        follow.last_sequence = Some(sequence);
        Ok(Some(Wake::Mailbox(
            WAKE_INTERVAL.min(Duration::from_millis(interval_ms)),
        )))
    }

    /// A delayed failure belongs to the phase that encountered it. On a handover leave the
    /// writer running to serve the current phase instead.
    fn end_video_phase(
        &self,
        view: &View,
        display: Option<&ViewDisplay>,
        end: LiveViewEnd,
        at: u64,
    ) -> Option<Wake> {
        self.end_live_view_if_current(view, end, at, true, display)
            .is_none()
            .then_some(Wake::Mailbox(Duration::ZERO))
    }

    /// Ends `view` with `end`: the managed stream let go, it is unsubscribed from every tap, its
    /// mailbox closed (a frame still in it counted left out, its spares freed), its buffer of
    /// stream pixels freed unless a serve holds it (that serve frees it), its surface ended with
    /// the last heartbeat `heartbeat_unix_ms`, and it leaves the open views (kept among the ended
    /// ones when `keep_ended`), which its record (S5) and the daemon's log say. The one way a view
    /// ends. Never waits for the view's writer or the ledger. Returns its final counts, `None` when
    /// it had ended already.
    fn end_live_view(
        &self,
        view: &View,
        end: LiveViewEnd,
        heartbeat_unix_ms: u64,
        keep_ended: bool,
    ) -> Option<(u64, u64)> {
        self.end_live_view_if_current(view, end, heartbeat_unix_ms, keep_ended, None)
    }

    fn end_live_view_if_current(
        &self,
        view: &View,
        end: LiveViewEnd,
        heartbeat_unix_ms: u64,
        keep_ended: bool,
        display: Option<&ViewDisplay>,
    ) -> Option<(u64, u64)> {
        let (surface, watching) = {
            let mut state = view.state();
            if matches!(state.shown.phase, Phase::Ended(_))
                || display.is_some_and(ViewDisplay::video_retired)
            {
                return None;
            }
            if let Some(control) = state.control.take() {
                control.owner.revoke();
            }
            state.shown.phase = Phase::Ended(end);
            view.press.clear();
            if let Some(display) = &state.watching {
                display.retire_video();
            }
            (state.surface.take(), state.watching.take())
        };
        // Said after the end is marked, so that no serve under way takes the stream again.
        if let Some(display) = watching {
            display.forget_video();
            let now_ms = self.clock.sample().map_or(0, |now| now.monotonic_ms);
            self.leave_display(view.id, &display, now_ms);
        }
        for tap in &view.taps {
            tap.unsubscribe(&view.mailbox);
        }
        let rest = view.mailbox.close();
        if let Ok(mut follow) = view.follow.try_lock() {
            *follow = Follow::default();
        }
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
        // Taken off the table by this end alone, so recorded once (S5) and said once.
        if let Some(line) = line {
            self.record_live_view_ended(&view.record, view.id, end, counts);
            self.fatal.report_live_view_memory(&line);
        }
        Some(counts)
    }
}

/// The console's live view, S3, test builds: the frame tap and the session of an application, as
/// the hub's gate needs them.
#[cfg(test)]
impl RuntimeHost {
    /// Whether any view's mailbox is subscribed to the frame tap point of `instance_alias` now.
    pub(crate) fn frame_tap_subscribed_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(ContractLocation::LiveViewStatus)?;
        Ok(shared
            .execution()?
            .frame_tap(instance_alias)
            .is_subscribed())
    }

    /// Closes the execution kernel's session of `instance_alias`, so its worker ends and withdraws
    /// the stream it handed.
    pub(crate) fn close_session_for_test(&self, instance_alias: &str) -> RuntimeHostResult<()> {
        let operation = ContractLocation::LiveViewStatus;
        let shared = self.shared_ref(operation)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared
            .execution()?
            .close_instance(
                instance_id,
                actingcommand_device::DeviceCloseAuthority::LocalOnly,
            )
            .map(|_| ())
            .map_err(|error| RuntimeHostError::execution(operation, &error))
    }

    /// S5: ends the open view `view_id` with `end` as the hub ends any view, for the ends a test
    /// cannot bring about from outside.
    pub(crate) fn end_live_view_for_test(
        &self,
        view_id: u64,
        end: LiveViewEnd,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(ContractLocation::LiveViewStatus)?;
        let view = shared.live_views.table().open.get(&view_id).cloned();
        if let Some(view) = view {
            let at = shared.clock.sample()?.unix_ms;
            shared.end_live_view(&view, end, at, true);
        }
        Ok(())
    }

    /// What a press on the open view `view_id` goes by.
    pub(crate) fn press_frames_for_test(
        &self,
        view_id: u64,
    ) -> RuntimeHostResult<Option<Arc<PressFrames>>> {
        let shared = self.shared_ref(ContractLocation::LiveViewStatus)?;
        let view = shared.live_views.table().open.get(&view_id).cloned();
        Ok(view.map(|view| Arc::clone(&view.press)))
    }

    /// The control `control_id` of the window `view_id` is checked as one that acts on its video is
    /// once it has the device, whatever it has.
    pub(crate) fn watch_control_window_for_test(
        &self,
        connection_id: ConnectionId,
        view_id: u64,
        control_id: RequestId,
    ) -> RuntimeHostResult<Arc<PressFrames>> {
        self.shared_ref(ContractLocation::LiveViewControl)?
            .watch_control_window(connection_id, view_id, control_id)
            .map_err(|failure| *failure.error)
    }

    /// S5: from now on no end of a view is recorded, as if this Runtime had died before it.
    pub(crate) fn lose_live_view_ends_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(ContractLocation::LiveViewStatus)?
            .live_views
            .ends_lost
            .store(true, Ordering::Release);
        Ok(())
    }
}

/// The surface of a view, through `actingcommand-live-view-surface` (Windows only).
#[cfg(windows)]
mod surface {
    use super::{
        LiveViewSurfaceStep, Phase, Picture, ShownStatus, SurfaceBound, SurfaceRefusal,
        WriteRefusal,
    };
    use actingcommand_contract::{
        LiveViewEnd, LiveViewFpsCapReason, LiveViewPause, LiveViewSource,
    };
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

    const fn source_word(source: LiveViewSource) -> FrameSource {
        match source {
            LiveViewSource::Work => FrameSource::Work,
            LiveViewSource::Stream => FrameSource::Stream,
            LiveViewSource::Idle => FrameSource::Idle,
        }
    }

    fn status(shown: ShownStatus) -> ViewStatus {
        ViewStatus {
            state: match shown.phase {
                Phase::Live => ViewState::Live,
                Phase::FollowingWork(until_unix_ms) => ViewState::FollowingWork { until_unix_ms },
                Phase::Paused(pause) => ViewState::Paused {
                    pause: pause_word(pause),
                    until_unix_ms: None,
                },
                Phase::Retrying(next_try_unix_ms) => ViewState::Paused {
                    pause: PauseWord::CaptureFailed,
                    until_unix_ms: Some(next_try_unix_ms),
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

        /// Writes `picture` into the next slot.
        pub(super) fn write(&mut self, picture: &Picture<'_>) -> Result<(u64, u64), WriteRefusal> {
            let (num, den) = picture.scale;
            let meta = FrameMeta {
                source: source_word(picture.source),
                source_seq: picture.source_seq,
                captured_at_unix_ms: picture.captured_at_unix_ms,
                written_at_unix_ms: picture.written_at_unix_ms,
                device: picture.device,
                image: picture.image,
                scale: ImageScale { num, den },
                geometry: picture.geometry.map(geometry),
                session_alias: picture.session_alias.map(str::to_owned),
                run_id: picture.links.run_id,
                frame_id: picture.links.frame_id,
            };
            self.writer
                .write_frame_with_sequences(&meta, picture.pixels)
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
        LiveViewSurfaceStep, Picture, ShownStatus, SurfaceBound, SurfaceRefusal, WriteRefusal,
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

        pub(super) fn write(&mut self, _picture: &Picture<'_>) -> Result<(u64, u64), WriteRefusal> {
            match *self {}
        }

        pub(super) fn end(self, _end: LiveViewEnd, _heartbeat_unix_ms: u64) {
            match self {}
        }
    }
}
