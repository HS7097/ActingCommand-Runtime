// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 S2c (since 0.12.193; the coordinator's rulings of 12-20 on the kept session, 4 to
//! 6 and 11, and of 12-26 on the stream of frames): an Android handset's frames as one stream
//! instead of one command each ([`AcipbFrameStream`]). Workflow #515 S2d (since 0.12.195): it is the
//! capture `acipb` ([`super::acipb::acipb_capture_backend`]), and there is no other way to a frame.
//!
//! - **One adb child** runs the module's stream ([`InputBridgeCommand::Stream`]) from the first
//!   capture on. Three threads serve it, each ending with it: one reads its output and keeps the
//!   newest frame alone, not decoded ([`InputBridgeStreamReader`]); one reads adb's own errors and
//!   drops them ([`InputBridgeStreamErrors`]); one holds the child and ends it
//!   ([`InputBridgeStreamWatch`]). They and the captures meet in one slot
//!   ([`InputBridgeStreamSlot`]).
//! - **What a capture gets.** Only a frame taken after its floor, never one that merely arrived
//!   after it: the module takes some frames a second and each is a third of a second to two seconds
//!   on its way, so a frame of before an input arrives after it. The frame's capture time is told on
//!   the host's clock by [`super::clock`], never late as long as the module stamps a frame's header
//!   when it takes the picture and not once it encoded it, which was measured (there); it must lie
//!   the margin or more after the floor's `after`. The frame's number must be above
//!   `after_sequence`; and whatever the floor, it was taken no more than [`STREAM_FRAME_MAX_AGE`]
//!   before the capture was asked. A frame that is none of that is waited out; when none comes the
//!   capture fails `capture_frame_stale`. The Runtime numbers the frames itself, over every stream of
//!   the process, so a number a caller holds stays a number below the ones to come. How many frames
//!   a second the phone gives is nowhere counted on: a phone that encodes fewer than were asked for
//!   is waited for longer, which is no failure. A stream slow to start tells its frames' times as
//!   much earlier, so on it a capture is given that much longer for one new enough (S2d).
//! - **How long a capture takes** (S2d; the coordinator's ruling of 12-27): at most
//!   [`INPUTBRIDGE_STREAM_CAPTURE_WAIT_MS`], whatever its streams met. Each wait below has a time of
//!   its own, and one after the other they would add up to half a minute, in which nothing else is
//!   done on the instance. At that limit the capture fails `capture_frame_stale` too, at a step of
//!   its own, with the report of the stream it started again. The ending of a stream it had to end
//!   is not cut short by it (3 s at most), as an end not waited for could not be confirmed. The
//!   command that opens the backend takes two captures, the open's and its own, each with this limit.
//! - **How a stream ends** ([`InputBridgeStreamEnd`]). Nobody asked for a frame for ten seconds; it
//!   gave all its frames; or it broke: its output ended before that, a header is none (the place
//!   in the stream is lost), three pictures in a row cannot be used, or no whole frame came in
//!   time. The next capture starts another. A stream that broke is started again silently once in
//!   a capture; broken twice in one capture, or the third time in a minute, it is the capture's
//!   failure. The other ends count for nothing. No single-frame command stands in for a stream.
//! - **Each start again** is reported on the capture that made it, in the shape of a capture's
//!   open, one closed word saying why.
//! - **Its end is confirmed**: the child's by the watch, its two readers' by the capture or the close
//!   that takes the stream's end in, which waits for them then (S2d): on a busy machine a reader can
//!   come to its end long after the child did, and an idle stream's has until somebody asks again.
//!   What could not be confirmed is the capture's failure (`not_ended`) and the close's, for the
//!   Runtime's fence, and no other stream is started after it. A stream dropped without its close is
//!   ended too.

use super::acipb::{acipb_error, acipb_frame_error, acipb_frame_geometry};
use super::clock::InputBridgePhoneClock;
use super::command::{INPUTBRIDGE_STREAM_FRAMES, InputBridgeCommand};
use super::frame::{
    InputBridgeFrameFormat, InputBridgeFrameHeader, InputBridgeFrameProblem,
    InputBridgeFrameReader, InputBridgeWholeFrame,
};
use super::run::unconfirmed_readers;
use super::{
    INPUTBRIDGE_BACKEND, INPUTBRIDGE_CLOSE_WAIT_MS, InputBridgeProcess, InputBridgeSource,
};
use crate::codes::DeviceStage;
use crate::{
    AcipbFailure, AcipbFrameSizes, AcipbProblem, BackendOpenObservation, CaptureBackend,
    CaptureBackendName, CaptureExtent, CaptureFloor, CaptureGeometry, CaptureGeometryObservation,
    CaptureGeometryUnknownReason, DeviceCloseAuthority, DeviceError, DeviceErrorCategory,
    DeviceErrorSensitivity, DeviceResourceCloseOutcome, DeviceResourceClosePhase,
    DeviceResourceKind, DeviceResourceQuiescence, DeviceResult, Frame, FrameStreamStamp,
    STREAM_FRAME_MAX_AGE, StreamCaptureCode,
};
use actingcommand_contract::{
    ACIPB_BACKEND, BackendObservationStatus, BackendOpenEntry, BackendOpenReport,
    BackendOpenSource, CaptureTiming, LifecycleNativeDetail,
};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// How often the watch looks at its stream.
pub const INPUTBRIDGE_STREAM_LOOK_MS: u64 = 100;
/// How long a stream's first whole frame may take, from the start of its adb.
pub const INPUTBRIDGE_STREAM_FIRST_FRAME_MS: u64 = 10_000;
/// How long a stream that gives frames may go without a whole one before it counts as stuck.
pub const INPUTBRIDGE_STREAM_STUCK_MS: u64 = 3_000;
/// How long a stream nobody asks a frame of goes on: starting another costs what a frame by its
/// own command did.
pub const INPUTBRIDGE_STREAM_IDLE_MS: u64 = 10_000;
/// How many pictures in a row may be none before the stream counts as broken.
pub const INPUTBRIDGE_STREAM_BAD_PICTURES: u32 = 3;
/// How far after the floor's input a frame's told capture time must lie. Taking the picture itself
/// takes some 20 to 30 ms, and whether the header's time is from the beginning or the end of that is
/// not known (that it is not from after the encoding is: [`super::clock`]).
pub const INPUTBRIDGE_STREAM_MARGIN_MS: u64 = 50;
/// How long a capture waits, on a stream that gives frames, for one new enough, beside the time that
/// stream took to its first whole frame (S2d: a stream slow to start tells its frames' times early).
pub const INPUTBRIDGE_STREAM_FRESH_WAIT_MS: u64 = 5_000;
/// Workflow #515 S2d: how long one capture may take, whatever its streams met: long enough for a
/// stream that got stuck ([`INPUTBRIDGE_STREAM_STUCK_MS`]), its ending (about 1 s) and the first
/// frame of the one started after it ([`INPUTBRIDGE_STREAM_FIRST_FRAME_MS`]).
pub const INPUTBRIDGE_STREAM_CAPTURE_WAIT_MS: u64 = 14_000;
/// The break within [`INPUTBRIDGE_STREAM_BREAKS_WITHIN_MS`] that is a capture's failure, whatever
/// starting again would give.
pub const INPUTBRIDGE_STREAM_BREAKS: usize = 3;
/// How long a break counts.
pub const INPUTBRIDGE_STREAM_BREAKS_WITHIN_MS: u64 = 60_000;
/// How much of the output is read at once.
const READ_BYTES: usize = 64 * 1024;

/// The number of the next frame, over every stream of the process.
static NEXT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// The bounds of a stream: constants of this build, not configuration (the coordinator's rulings
/// of 12-20, 5, and of 12-26, 5 and 6); a test gives small ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeStreamBounds {
    /// Between two looks of the watch.
    pub look: Duration,
    /// For the first whole frame, from the start of its adb.
    pub first_frame: Duration,
    /// For each whole frame after it.
    pub next_frame: Duration,
    /// Without a capture.
    pub idle: Duration,
    /// How many frames its command asks for.
    pub frames: u64,
    pub bad_pictures: u32,
    pub margin: Duration,
    /// How long before the capture was asked a frame may have been taken.
    pub max_age: Duration,
    /// For a frame new enough, on a stream that gives frames, beside its first frame's time.
    pub fresh_wait: Duration,
    /// For one capture, over every stream it waits on.
    pub capture_wait: Duration,
    pub breaks: usize,
    pub breaks_within: Duration,
    /// How long a capture or a close waits for a stream that ended to be over: its child and its
    /// two readers.
    pub over_wait: Duration,
}

impl InputBridgeStreamBounds {
    /// The Runtime's bounds.
    pub const fn runtime() -> Self {
        Self {
            look: Duration::from_millis(INPUTBRIDGE_STREAM_LOOK_MS),
            first_frame: Duration::from_millis(INPUTBRIDGE_STREAM_FIRST_FRAME_MS),
            next_frame: Duration::from_millis(INPUTBRIDGE_STREAM_STUCK_MS),
            idle: Duration::from_millis(INPUTBRIDGE_STREAM_IDLE_MS),
            frames: INPUTBRIDGE_STREAM_FRAMES,
            bad_pictures: INPUTBRIDGE_STREAM_BAD_PICTURES,
            margin: Duration::from_millis(INPUTBRIDGE_STREAM_MARGIN_MS),
            max_age: STREAM_FRAME_MAX_AGE,
            fresh_wait: Duration::from_millis(INPUTBRIDGE_STREAM_FRESH_WAIT_MS),
            capture_wait: Duration::from_millis(INPUTBRIDGE_STREAM_CAPTURE_WAIT_MS),
            breaks: INPUTBRIDGE_STREAM_BREAKS,
            breaks_within: Duration::from_millis(INPUTBRIDGE_STREAM_BREAKS_WITHIN_MS),
            over_wait: Duration::from_millis(INPUTBRIDGE_CLOSE_WAIT_MS),
        }
    }
}

/// Why a stream ended: the first reason met.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeStreamEnd {
    /// Its backend ended it.
    Stopped,
    /// No capture asked for a frame for the idle time.
    Idle,
    /// It gave every frame its command asks for and ended between two frames.
    Expired,
    /// Its output ended before that, or could not be read.
    OutputEnded,
    /// The bytes where a header belongs are none.
    HeaderInvalid,
    /// The pictures in a row that cannot be used are at their count, with both sizes when the last
    /// is of another size than its header names.
    PicturesInvalid { sizes: Option<AcipbFrameSizes> },
    /// Its first whole frame did not come in time.
    NoFirstFrame,
    /// It gave frames, and the next whole one did not come in time.
    Stuck,
}

impl InputBridgeStreamEnd {
    /// Whether the stream broke, which is counted; every other end is as planned.
    pub const fn broke(self) -> bool {
        !matches!(self, Self::Stopped | Self::Idle | Self::Expired)
    }

    /// What the report of the stream started after it says of it.
    const fn reopened_words(self) -> &'static str {
        match self {
            Self::Idle => "stream_reopened idle",
            Self::Expired => "stream_reopened expired",
            Self::NoFirstFrame | Self::Stuck => "stream_reopened stuck",
            Self::Stopped
            | Self::OutputEnded
            | Self::HeaderInvalid
            | Self::PicturesInvalid { .. } => "stream_reopened broken",
        }
    }
}

/// The newest frame of a stream, as it came.
struct HeldFrame {
    sequence: u64,
    header: InputBridgeFrameHeader,
    payload: Vec<u8>,
    arrived_at: Instant,
}

/// How a stream's child is over: what of it could not be confirmed ended. Its readers say for
/// themselves when they are ([`SlotState::readers_over`]).
#[derive(Clone)]
struct StreamOver {
    unconfirmed: Option<Box<DeviceError>>,
}

/// What the threads of a stream and its captures share.
struct SlotState {
    /// Counts every change, so that who waits for one misses none.
    changes: u64,
    latest: Option<Arc<HeldFrame>>,
    first_frame_at: Option<Instant>,
    last_frame_at: Option<Instant>,
    /// Whole frames in a row whose picture is none of their header's.
    bad_pictures: u32,
    /// Frames in a row a capture could not decode.
    undecoded: u32,
    /// Whether a capture waits for a frame now.
    asking: bool,
    /// When the last capture ended; the stream's start before the first.
    asked_at: Instant,
    end: Option<InputBridgeStreamEnd>,
    output_closed: bool,
    errors_closed: bool,
    /// Once the watch ended the child.
    over: Option<StreamOver>,
}

/// Where a stream's threads and its captures meet: its newest frame, how it ended, and whether it
/// is over.
pub struct InputBridgeStreamSlot {
    /// Read before the stream's adb was started.
    launched_at: Instant,
    state: Mutex<SlotState>,
    changed: Condvar,
}

/// What a waiting capture sees of the slot at once.
struct SlotView {
    changes: u64,
    latest: Option<Arc<HeldFrame>>,
    first_frame_at: Option<Instant>,
    end: Option<InputBridgeStreamEnd>,
}

impl InputBridgeStreamSlot {
    fn new(launched_at: Instant) -> Self {
        Self {
            launched_at,
            state: Mutex::new(SlotState {
                changes: 0,
                latest: None,
                first_frame_at: None,
                last_frame_at: None,
                bad_pictures: 0,
                undecoded: 0,
                asking: false,
                asked_at: launched_at,
                end: None,
                output_closed: false,
                errors_closed: false,
                over: None,
            }),
            changed: Condvar::new(),
        }
    }

    /// Nothing under the lock can panic, so a poisoned one still holds a whole state.
    fn lock(&self) -> MutexGuard<'_, SlotState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the state and wakes who waits.
    fn update(&self, change: impl FnOnce(&mut SlotState)) {
        {
            let mut state = self.lock();
            state.changes = state.changes.wrapping_add(1);
            change(&mut state);
        }
        self.changed.notify_all();
    }

    /// The number of the last change.
    fn changes(&self) -> u64 {
        self.lock().changes
    }

    /// Waits until the slot changed since the change `seen`, at most until `until`.
    fn wait_changed(&self, seen: u64, until: Instant) {
        let mut state = self.lock();
        while state.changes == seen {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            (state, _) = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn view(&self) -> SlotView {
        let state = self.lock();
        SlotView {
            changes: state.changes,
            latest: state.latest.clone(),
            first_frame_at: state.first_frame_at,
            end: state.end,
        }
    }

    /// The stream ends for `end`, unless it already ended for another reason.
    fn end(&self, end: InputBridgeStreamEnd) {
        self.update(|state| {
            state.end.get_or_insert(end);
        });
    }

    /// A whole frame came. One whose picture can be used is the newest; the `most`-th in a row
    /// whose picture cannot ends the stream.
    fn arrived(&self, frame: InputBridgeWholeFrame, arrived_at: Instant, most: u32) {
        let InputBridgeWholeFrame {
            header,
            payload,
            picture,
        } = frame;
        self.update(|state| {
            state.first_frame_at.get_or_insert(arrived_at);
            state.last_frame_at = Some(arrived_at);
            let Err(problem) = picture else {
                state.bad_pictures = 0;
                state.latest = Some(Arc::new(HeldFrame {
                    sequence: NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed),
                    header,
                    payload,
                    arrived_at,
                }));
                return;
            };
            state.bad_pictures += 1;
            if state.bad_pictures >= most {
                state
                    .end
                    .get_or_insert(InputBridgeStreamEnd::PicturesInvalid {
                        sizes: sizes_of(problem),
                    });
            }
        });
    }

    /// A capture could not decode the frame numbered `sequence`: it is not given again, and the
    /// `most`-th in a row ends the stream.
    fn undecodable(&self, sequence: u64, most: u32) {
        self.update(|state| {
            state.latest = state
                .latest
                .take()
                .filter(|latest| latest.sequence != sequence);
            state.undecoded += 1;
            if state.undecoded >= most {
                state
                    .end
                    .get_or_insert(InputBridgeStreamEnd::PicturesInvalid { sizes: None });
            }
        });
    }
}

impl SlotState {
    /// Whether both readers came to their end.
    const fn readers_over(&self) -> bool {
        self.output_closed && self.errors_closed
    }

    /// Why the stream is to end at `now`, when its time says so.
    fn due(
        &self,
        launched_at: Instant,
        now: Instant,
        bounds: &InputBridgeStreamBounds,
    ) -> Option<InputBridgeStreamEnd> {
        let passed = |since: Instant, span: Duration| now.saturating_duration_since(since) >= span;
        match self.last_frame_at {
            None if passed(launched_at, bounds.first_frame) => {
                Some(InputBridgeStreamEnd::NoFirstFrame)
            }
            Some(last) if passed(last, bounds.next_frame) => Some(InputBridgeStreamEnd::Stuck),
            _ if !self.asking && passed(self.asked_at, bounds.idle) => {
                Some(InputBridgeStreamEnd::Idle)
            }
            _ => None,
        }
    }
}

/// Both sizes, when `problem` is a picture of another size than its header names.
fn sizes_of(problem: InputBridgeFrameProblem) -> Option<AcipbFrameSizes> {
    match problem {
        InputBridgeFrameProblem::PictureSizeMismatch { header, picture } => Some(AcipbFrameSizes {
            header_width: header.0,
            header_height: header.1,
            picture_width: picture.0,
            picture_height: picture.1,
        }),
        _ => None,
    }
}

/// The reader of a stream's output: every frame it makes whole goes to the clock and the slot.
/// Dropped, whether it read to the end or never ran, it says the output is closed.
pub struct InputBridgeStreamReader {
    slot: Arc<InputBridgeStreamSlot>,
    clock: Arc<InputBridgePhoneClock>,
    bounds: InputBridgeStreamBounds,
    output: Box<dyn Read + Send>,
    frames: InputBridgeFrameReader,
    /// The whole frames read.
    whole: u64,
    buffer: Vec<u8>,
}

impl InputBridgeStreamReader {
    /// Reads the output to its end.
    pub fn run(mut self) {
        while self.read_on() {}
    }

    /// One read of the output, waiting for it; whether there is more to read.
    pub fn read_on(&mut self) -> bool {
        let count = match self.output.read(&mut self.buffer) {
            Ok(0) => {
                let expired = self.frames.between_frames() && self.whole >= self.bounds.frames;
                self.slot.end(if expired {
                    InputBridgeStreamEnd::Expired
                } else {
                    InputBridgeStreamEnd::OutputEnded
                });
                return false;
            }
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return true,
            Err(_) => {
                self.slot.end(InputBridgeStreamEnd::OutputEnded);
                return false;
            }
        };
        let arrived_at = self.clock.now();
        let mut rest = &self.buffer[..count];
        loop {
            match self.frames.take(&mut rest) {
                Ok(Some(frame)) => {
                    self.whole += 1;
                    // The clock first: a capture that sees the frame can tell its time.
                    self.clock
                        .frame_arrived(frame.header.capture_monotonic_ns, arrived_at);
                    self.slot
                        .arrived(frame, arrived_at, self.bounds.bad_pictures);
                }
                Ok(None) => return true,
                Err(_) => {
                    self.slot.end(InputBridgeStreamEnd::HeaderInvalid);
                    return false;
                }
            }
        }
    }
}

impl Drop for InputBridgeStreamReader {
    fn drop(&mut self) {
        self.slot.update(|state| {
            state.output_closed = true;
            state.end.get_or_insert(InputBridgeStreamEnd::OutputEnded);
        });
    }
}

/// The reader of adb's own errors, so that their pipe never fills: nothing of them is kept, and how
/// their reading ends changes nothing. Dropped, it says they are closed.
pub struct InputBridgeStreamErrors {
    slot: Arc<InputBridgeStreamSlot>,
    errors: Box<dyn Read + Send>,
}

impl InputBridgeStreamErrors {
    /// Reads the errors to their end.
    pub fn run(mut self) {
        io::copy(&mut self.errors, &mut io::sink()).ok();
    }
}

impl Drop for InputBridgeStreamErrors {
    fn drop(&mut self) {
        self.slot.update(|state| state.errors_closed = true);
    }
}

/// The watch of a stream: it holds the adb child, finds that the stream is stuck or idle, and once
/// the stream ended, for whatever reason, ends the child and says how it is over. It does not wait
/// for the two readers: the capture or the close that takes the stream's end in does.
pub struct InputBridgeStreamWatch {
    slot: Arc<InputBridgeStreamSlot>,
    clock: Arc<InputBridgePhoneClock>,
    bounds: InputBridgeStreamBounds,
    process: Box<dyn InputBridgeProcess>,
    over: bool,
}

impl InputBridgeStreamWatch {
    /// Looks at the stream until its child is over, at each change of it and at least every `look`.
    pub fn run(mut self) {
        loop {
            let seen = self.slot.changes();
            if !self.look() {
                return;
            }
            self.slot
                .wait_changed(seen, self.clock.now() + self.bounds.look);
        }
    }

    /// One look; whether there is more to look at. The child is ended in the look that finds the
    /// stream ended, the last one.
    pub fn look(&mut self) -> bool {
        if !self.ended() {
            return true;
        }
        let unconfirmed = self.end_child();
        self.finish(unconfirmed);
        false
    }

    /// Whether the stream ended, or is to end now by its time.
    fn ended(&self) -> bool {
        let due = {
            let state = self.slot.lock();
            if state.end.is_some() {
                return true;
            }
            state.due(self.slot.launched_at, self.clock.now(), &self.bounds)
        };
        if let Some(end) = due {
            self.slot.end(end);
        }
        due.is_some()
    }

    /// Ends the child: what of it could not be confirmed ended.
    fn end_child(&mut self) -> Option<Box<DeviceError>> {
        match self.process.end() {
            Err(cleanup)
                if cleanup.resource_quiescence() != Some(DeviceResourceQuiescence::Confirmed) =>
            {
                Some(Box::new(cleanup))
            }
            _ => None,
        }
    }

    /// Says that the child is over, with what of it could not be confirmed ended.
    fn finish(&mut self, unconfirmed: Option<Box<DeviceError>>) {
        self.over = true;
        self.slot
            .update(|state| state.over = Some(StreamOver { unconfirmed }));
    }
}

impl Drop for InputBridgeStreamWatch {
    /// A watch that never ended its child (its thread did not start, or panicked) ends the
    /// child here, so that no adb is left behind it.
    fn drop(&mut self) {
        if !self.over {
            self.slot.end(InputBridgeStreamEnd::OutputEnded);
            let unconfirmed = self.end_child();
            self.finish(unconfirmed);
        }
    }
}

/// What a stream's three threads run.
pub struct InputBridgeStreamParts {
    pub watch: InputBridgeStreamWatch,
    pub frames: InputBridgeStreamReader,
    pub errors: InputBridgeStreamErrors,
}

/// What a stream runs on: the system's threads ([`SystemInputBridgeStreamHost`]), or a test's
/// scripted ones on its own time.
pub trait InputBridgeStreamHost: Send + Sync {
    /// Runs each of `parts` on a thread of its own. A part that cannot be run is dropped, which
    /// ends the stream.
    fn run(&self, parts: InputBridgeStreamParts) -> io::Result<()>;
    /// Waits until `slot` changed since the change `seen`, at most until `until`.
    fn wait(&self, slot: &InputBridgeStreamSlot, seen: u64, until: Instant);
}

/// The system's threads.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemInputBridgeStreamHost;

impl InputBridgeStreamHost for SystemInputBridgeStreamHost {
    fn run(&self, parts: InputBridgeStreamParts) -> io::Result<()> {
        let InputBridgeStreamParts {
            watch,
            frames,
            errors,
        } = parts;
        spawn("actingcommand-inputbridge-watch", move || watch.run())?;
        spawn("actingcommand-inputbridge-frames", move || frames.run())?;
        spawn("actingcommand-inputbridge-errors", move || errors.run())
    }

    fn wait(&self, slot: &InputBridgeStreamSlot, seen: u64, until: Instant) {
        slot.wait_changed(seen, until);
    }
}

/// Starts `work` on a thread named `name`. It is not joined: its end is what it leaves in the
/// slot.
fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .map(drop)
}

/// What a capture asks of a frame.
struct Wanted {
    /// When it was asked.
    called: Instant,
    /// Until when it waits, whatever its streams meet.
    until: Instant,
    /// The floor's: when the last input completed, and the number of the frame given last.
    after: Option<Instant>,
    after_sequence: Option<u64>,
}

/// The frame a wait gave, and what its timing is told from (since 0.12.205).
struct Given {
    frame: Frame,
    /// The earliest it can have been taken at.
    taken: Instant,
    decode: Duration,
    /// How long its stream took to its first whole frame.
    first_frame: Option<Duration>,
}

/// `span` as the records keep one.
fn micros(span: Duration) -> Option<u64> {
    u64::try_from(span.as_micros()).ok()
}

/// Why a wait gave no frame.
enum Missed {
    /// The stream ended.
    Ended(InputBridgeStreamEnd),
    /// It gives frames, and none new enough came within this time.
    Stale(Duration),
    /// The capture's own time passed, on this stream or on this one and the one before it.
    OutOfTime,
}

/// Workflow #515 S2c: an Android handset's frames through one stream of its InputBridge module, a
/// stream backend ([`CaptureBackend::capture_fresh`]). Nothing is started before the first capture.
pub struct AcipbFrameStream {
    source: InputBridgeSource,
    format: InputBridgeFrameFormat,
    bounds: InputBridgeStreamBounds,
    host: Arc<dyn InputBridgeStreamHost>,
    label: String,
    /// The stream started last, until its end was taken in.
    running: Option<Arc<InputBridgeStreamSlot>>,
    /// Since 0.12.205: whether the stream started last has given no frame yet, so that the first one
    /// it gives says how long it took to start.
    start_untold: bool,
    /// When a stream broke, each for as long as it counts.
    breaks: VecDeque<Instant>,
    /// What of a stream could not be confirmed ended; no other is started after it.
    unconfirmed: Option<Box<DeviceError>>,
    /// The geometry of the frame given last, its header's.
    last: Option<CaptureGeometry>,
    close_result: Option<DeviceResult<DeviceResourceCloseOutcome>>,
}

impl AcipbFrameStream {
    /// The frames of `source`'s phone, asked in `format`, within the Runtime's bounds and on the
    /// system's threads. Their time is told by the source's clock.
    pub fn new(source: InputBridgeSource, format: InputBridgeFrameFormat) -> Self {
        let label = source.serial.label().to_owned();
        Self {
            source,
            format,
            bounds: InputBridgeStreamBounds::runtime(),
            host: Arc::new(SystemInputBridgeStreamHost),
            label,
            running: None,
            start_untold: false,
            breaks: VecDeque::new(),
            unconfirmed: None,
            last: None,
            close_result: None,
        }
    }

    /// The same on `host` (a test's scripted threads).
    pub fn on(mut self, host: Arc<dyn InputBridgeStreamHost>) -> Self {
        self.host = host;
        self
    }

    /// The same within `bounds`.
    pub fn within(mut self, bounds: InputBridgeStreamBounds) -> Self {
        self.bounds = bounds;
        self
    }

    /// A failure of the stream for `problem`, at `stage`, with what could not be confirmed ended.
    fn failed(
        &self,
        problem: AcipbProblem,
        category: DeviceErrorCategory,
        stage: DeviceStage,
        unconfirmed: Option<Box<DeviceError>>,
    ) -> DeviceError {
        let failure = AcipbFailure::of(problem, self.label.as_str());
        acipb_error("stream", failure, unconfirmed).with_diagnostic(category, stage.location())
    }

    /// The failure of a stream that broke with `end` and is not started again.
    fn broken(&self, end: InputBridgeStreamEnd) -> DeviceError {
        let no_answer = |stage| {
            self.failed(
                AcipbProblem::NoAnswer,
                DeviceErrorCategory::Response,
                stage,
                None,
            )
        };
        let no_frame = |sizes: Option<AcipbFrameSizes>| {
            let problem = if sizes.is_some() {
                AcipbProblem::PictureSizeMismatch
            } else {
                AcipbProblem::FrameUnreadable
            };
            let mut failure = AcipbFailure::of(problem, self.label.as_str());
            failure.sizes = sizes;
            acipb_frame_error(failure)
        };
        match end {
            InputBridgeStreamEnd::NoFirstFrame => {
                no_answer(DeviceStage::CaptureAcipbStreamFirstFrame)
            }
            InputBridgeStreamEnd::Stuck => no_answer(DeviceStage::CaptureAcipbStreamRead),
            InputBridgeStreamEnd::HeaderInvalid => no_frame(None),
            InputBridgeStreamEnd::PicturesInvalid { sizes } => no_frame(sizes),
            InputBridgeStreamEnd::OutputEnded
            | InputBridgeStreamEnd::Stopped
            | InputBridgeStreamEnd::Idle
            | InputBridgeStreamEnd::Expired => self.failed(
                AcipbProblem::SessionEnded,
                DeviceErrorCategory::ChildExit,
                DeviceStage::CaptureAcipbStreamRead,
                None,
            ),
        }
    }

    /// The failure of a capture that got no frame new enough within `waited`, its wait at `stage`.
    /// No [`AcipbProblem`] says that, so what the failure's record keeps of it is where it arose,
    /// for which the record needs the backend and the operation too, and this text (S2d).
    fn no_fresh_frame(waited: Duration, stage: DeviceStage) -> DeviceError {
        let code = StreamCaptureCode::CaptureFrameStale;
        DeviceError::transient(format!(
            "{}: the stream gave no frame taken late enough within {} ms",
            code.as_str(),
            waited.as_millis()
        ))
        .with_stream_capture_code(code)
        .with_diagnostic(DeviceErrorCategory::Response, stage.location())
        .with_diagnostic_context(
            ACIPB_BACKEND,
            DeviceStage::CaptureAcipbStreamRead.location(),
            DeviceErrorSensitivity::Internal,
        )
    }

    /// The failure of a capture whose stream gives frames, none of them new enough within `waited`.
    fn stale(waited: Duration) -> DeviceError {
        Self::no_fresh_frame(waited, DeviceStage::CaptureAcipbStreamFreshWait)
    }

    /// Workflow #515 S2d: the failure of a capture whose own time passed, over every stream it
    /// waited on, before one of them gave a frame new enough.
    fn out_of_time(&self) -> DeviceError {
        Self::no_fresh_frame(
            self.bounds.capture_wait,
            DeviceStage::CaptureAcipbStreamCaptureWait,
        )
    }

    /// The report of a stream started again after the last one's `end`, in the shape of a
    /// capture's open: passed with the size of the frame the capture got of it, else failed, its
    /// connection failed too when it gave no whole frame. Its warnings say why it was started, and
    /// that the touch's times were dropped as another clock's when they were since the last report.
    fn reopened(
        &self,
        end: InputBridgeStreamEnd,
        slot: Option<&InputBridgeStreamSlot>,
        frame: Option<&Frame>,
    ) -> BackendOpenObservation {
        let status = |passed: bool| {
            if passed {
                BackendObservationStatus::Passed
            } else {
                BackendObservationStatus::Failed
            }
        };
        let mut report = BackendOpenReport::unobserved(BackendOpenEntry::Capture);
        report.source = BackendOpenSource::Native;
        report.requested = ACIPB_BACKEND.into();
        report.selected = frame.map(|_| ACIPB_BACKEND.into());
        report.serial_configured = Some(true);
        report.status = status(frame.is_some());
        report.capture_check = report.status;
        report.connection = status(slot.is_some_and(|slot| slot.view().first_frame_at.is_some()));
        report.frame_width = frame.map(|frame| frame.width);
        report.frame_height = frame.map(|frame| frame.height);
        report
            .warnings
            .push(LifecycleNativeDetail::new(end.reopened_words(), false));
        if self.source.clock.take_disagreed() {
            report.warnings.push(LifecycleNativeDetail::new(
                "phone_clock touch_dropped",
                false,
            ));
        }
        BackendOpenObservation::new(report)
    }

    /// Starts a stream: its adb child and its three threads.
    fn start(&mut self) -> DeviceResult<Arc<InputBridgeStreamSlot>> {
        let clock = Arc::clone(&self.source.clock);
        let bounds = self.bounds;
        // Before the child: its first frame was taken no earlier.
        let launched_at = clock.now();
        let command = InputBridgeCommand::Stream {
            format: self.format,
        };
        let launched = self
            .source
            .launcher
            .launch(&self.source.invocation(command));
        let not_started = |stream: &Self| {
            stream.failed(
                AcipbProblem::AdbNotStarted,
                DeviceErrorCategory::BackendLaunch,
                DeviceStage::CaptureAcipbStreamStart,
                stream.unconfirmed.clone(),
            )
        };
        let Ok(mut process) = launched else {
            return Err(not_started(self));
        };
        drop(process.input());
        // A child that gave no pipe has nothing to read: its stream ends at once.
        let output = process.output().unwrap_or_else(|| Box::new(io::empty()));
        let errors = process.errors().unwrap_or_else(|| Box::new(io::empty()));
        clock.stream_started(launched_at);
        let slot = Arc::new(InputBridgeStreamSlot::new(launched_at));
        self.running = Some(Arc::clone(&slot));
        self.start_untold = true;
        let started = self.host.run(InputBridgeStreamParts {
            watch: InputBridgeStreamWatch {
                slot: Arc::clone(&slot),
                clock: Arc::clone(&clock),
                bounds,
                process,
                over: false,
            },
            frames: InputBridgeStreamReader {
                slot: Arc::clone(&slot),
                clock,
                bounds,
                output,
                frames: InputBridgeFrameReader::new(self.format, self.source.bounds.picture_limit),
                whole: 0,
                buffer: vec![0; READ_BYTES],
            },
            errors: InputBridgeStreamErrors {
                slot: Arc::clone(&slot),
                errors,
            },
        });
        if started.is_err() {
            self.stop();
            return Err(not_started(self));
        }
        Ok(slot)
    }

    /// Ends the stream started last, unless it already ended, and waits until it is over: its child
    /// ended by the watch, and both its readers at their end. They are looked at here and not where
    /// the child was ended, so that one that came to its end late, on a busy machine and with nobody
    /// asking, is no failure (S2d). What of it could not be confirmed ended is kept.
    fn stop(&mut self) {
        let Some(slot) = self.running.take() else {
            return;
        };
        slot.end(InputBridgeStreamEnd::Stopped);
        let until = self.source.clock.now() + self.bounds.over_wait;
        let unconfirmed = loop {
            let (over, readers_over, seen) = {
                let state = slot.lock();
                (state.over.clone(), state.readers_over(), state.changes)
            };
            let late: fn() -> DeviceError = match over {
                Some(StreamOver {
                    unconfirmed: Some(child),
                }) => break Some(child),
                Some(_) if readers_over => break None,
                Some(_) => unconfirmed_readers,
                None => unconfirmed_watch,
            };
            if self.source.clock.now() >= until {
                break Some(Box::new(late()));
            }
            self.host.wait(&slot, seen, until);
        };
        if unconfirmed.is_some() {
            self.unconfirmed = unconfirmed;
        }
    }

    /// The time told of the frame `held` when it is one `wanted` takes: numbered above the frame
    /// given last, taken no longer before the capture was asked than the bounds say, and the
    /// margin or more after the last input. A time told later than the frame arrived tells
    /// nothing.
    fn meets(&self, held: &HeldFrame, wanted: &Wanted) -> Option<Instant> {
        if wanted
            .after_sequence
            .is_some_and(|sequence| held.sequence <= sequence)
        {
            return None;
        }
        let taken = self
            .source
            .clock
            .captured_no_earlier_than(held.header.capture_monotonic_ns)
            .filter(|taken| *taken <= held.arrived_at)?;
        let young = taken + self.bounds.max_age >= wanted.called;
        let after_input = wanted
            .after
            .is_none_or(|after| taken >= after + self.bounds.margin);
        (young && after_input).then_some(taken)
    }

    /// The frame `held` decoded, taken at `taken` or a little later, and how long its decoding took;
    /// `None` when it cannot be.
    fn decoded(&self, held: &HeldFrame, taken: Instant) -> Option<(Frame, Duration)> {
        let extent = CaptureExtent::new(held.header.width, held.header.height)?;
        let picture = held.payload.clone();
        let decoding = self.source.clock.now();
        let mut frame = match self.format {
            InputBridgeFrameFormat::Png => {
                Frame::from_png(picture, CaptureBackendName::Acipb).ok()?
            }
        };
        let decoded = self.source.clock.now();
        let age = decoded.saturating_duration_since(taken);
        if let Some(captured_at) = frame.captured_at.checked_sub(age) {
            frame.captured_at = captured_at;
        }
        frame.geometry = CaptureGeometryObservation::Observed(acipb_frame_geometry(
            extent,
            held.header.rotation,
            frame.captured_at,
        ));
        frame.stream = Some(FrameStreamStamp {
            sequence: held.sequence,
            device_pts_us: held.header.capture_monotonic_ns / 1_000,
            received_at: held.arrived_at,
        });
        Some((frame, decoded.saturating_duration_since(decoding)))
    }

    /// Waits on the stream of `slot` for a frame `wanted` takes. A frame it holds is taken whether
    /// or not the stream has ended since. While it gave no frame yet, how long to wait is the
    /// watch's to say; past that time and the watch's own it is taken for one that gives none. The
    /// capture's own time ends every wait.
    ///
    /// S2d: told by the stream's own start, a frame's time is early by the time the stream took to
    /// take its first picture, so after an input the frames of that long are passed over though they
    /// are of after it. A stream that gives frames therefore has, beside `fresh_wait`, the time it
    /// took to its first whole frame; else one slow to start would fail every capture after an
    /// input.
    fn wait_for(&self, slot: &InputBridgeStreamSlot, wanted: &Wanted) -> Result<Given, Missed> {
        loop {
            let now = self.source.clock.now();
            let view = slot.view();
            if let Some(held) = &view.latest
                && let Some(taken) = self.meets(held, wanted)
            {
                let Some((frame, decode)) = self.decoded(held, taken) else {
                    slot.undecodable(held.sequence, self.bounds.bad_pictures);
                    continue;
                };
                slot.update(|state| state.undecoded = 0);
                return Ok(Given {
                    frame,
                    taken,
                    decode,
                    first_frame: view
                        .first_frame_at
                        .map(|first| first.saturating_duration_since(slot.launched_at)),
                });
            }
            if let Some(end) = view.end {
                return Err(Missed::Ended(end));
            }
            let (until, missed) = match view.first_frame_at {
                Some(first) => {
                    let within =
                        self.bounds.fresh_wait + first.saturating_duration_since(slot.launched_at);
                    (first.max(wanted.called) + within, Missed::Stale(within))
                }
                None => (
                    slot.launched_at + self.bounds.first_frame + self.bounds.over_wait,
                    Missed::Ended(InputBridgeStreamEnd::NoFirstFrame),
                ),
            };
            let (until, missed) = if wanted.until < until {
                (wanted.until, Missed::OutOfTime)
            } else {
                (until, missed)
            };
            if now >= until {
                return Err(missed);
            }
            self.host.wait(slot, view.changes, until);
        }
    }

    /// Whether the break a capture just met, its first one unless `again`, is its failure: the
    /// second in one capture, or the last of those that count together.
    fn gives_up(&mut self, again: bool) -> bool {
        let now = self.source.clock.now();
        self.breaks.push_back(now);
        let within = self.bounds.breaks_within;
        self.breaks
            .retain(|at| now.saturating_duration_since(*at) < within);
        again || self.breaks.len() >= self.bounds.breaks
    }

    /// One capture: a frame `wanted` takes, of the stream that runs or of one started here. The
    /// report of each stream started again goes to `reopened`.
    fn take(
        &mut self,
        wanted: &Wanted,
        reopened: &mut Vec<BackendOpenObservation>,
    ) -> DeviceResult<Given> {
        let mut broke = false;
        // Why the stream this capture waits on was started, when another ended before it.
        let mut before: Option<InputBridgeStreamEnd> = None;
        loop {
            let started = match self.running.clone() {
                Some(slot) => Ok(slot),
                None => self.start(),
            };
            let slot = match started {
                Ok(slot) => slot,
                Err(error) => {
                    reopened.extend(before.map(|end| self.reopened(end, None, None)));
                    return Err(error);
                }
            };
            slot.update(|state| state.asking = true);
            let waited = self.wait_for(&slot, wanted);
            let answered_at = self.source.clock.now();
            slot.update(|state| {
                state.asking = false;
                state.asked_at = answered_at;
            });
            let frame = waited.as_ref().ok().map(|given| &given.frame);
            reopened.extend(
                before
                    .take()
                    .map(|end| self.reopened(end, Some(&slot), frame)),
            );
            let end = match waited {
                Ok(given) => return Ok(given),
                Err(Missed::Stale(waited)) => return Err(Self::stale(waited)),
                Err(Missed::OutOfTime) => return Err(self.out_of_time()),
                Err(Missed::Ended(end)) => end,
            };
            self.stop();
            if self.unconfirmed.is_some() {
                return Err(self.not_ended());
            }
            if end.broke() {
                if self.gives_up(broke) {
                    return Err(self.broken(end));
                }
                broke = true;
            }
            // No time is left for another stream to give anything.
            if self.source.clock.now() >= wanted.until {
                return Err(self.out_of_time());
            }
            before = Some(end);
        }
    }

    /// The failure of a capture after a stream that could not be confirmed ended.
    fn not_ended(&self) -> DeviceError {
        self.failed(
            AcipbProblem::NotEnded,
            DeviceErrorCategory::ChildExit,
            DeviceStage::CaptureAcipbStreamClose,
            self.unconfirmed.clone(),
        )
    }
}

/// The resource error of a stream whose watch did not say in time that it is over.
fn unconfirmed_watch() -> DeviceError {
    DeviceError::fatal("inputbridge stream watch did not end at close deadline")
        .with_resource_close_cause(
            DeviceResourceKind::InProcessWorker,
            DeviceResourceClosePhase::WorkerJoin,
            INPUTBRIDGE_BACKEND,
            None,
            None,
            DeviceResourceQuiescence::Unconfirmed,
            1,
        )
}

impl CaptureBackend for AcipbFrameStream {
    fn capture(&mut self) -> DeviceResult<Frame> {
        self.capture_fresh(None)
    }

    fn capture_timed(&mut self) -> DeviceResult<Frame> {
        self.capture_fresh(None)
    }

    /// A frame that meets `floor`, or none: `capture_frame_stale` when the stream gives frames and
    /// none is new enough, and when the capture's own time passed. The streams started again for it
    /// are reported on the frame, or on the failure. The frame says how old it is, how long its
    /// decoding took and, the first one of a stream, how long that stream took to start.
    fn capture_fresh(&mut self, floor: Option<CaptureFloor>) -> DeviceResult<Frame> {
        if self.unconfirmed.is_some() {
            return Err(self.not_ended());
        }
        if self.close_result.is_some() {
            return Err(self.broken(InputBridgeStreamEnd::Stopped));
        }
        let called = self.source.clock.now();
        let wanted = Wanted {
            called,
            until: called + self.bounds.capture_wait,
            after: floor.and_then(|floor| floor.after),
            after_sequence: floor.and_then(|floor| floor.after_sequence),
        };
        let mut reopened = Vec::new();
        match self.take(&wanted, &mut reopened) {
            Ok(given) => {
                let Given {
                    mut frame,
                    taken,
                    decode,
                    first_frame,
                } = given;
                let now = self.source.clock.now();
                frame.capture_acquire_us = micros(now - wanted.called);
                let untold = std::mem::take(&mut self.start_untold);
                frame.set_capture_timing(CaptureTiming {
                    frame_age_us: micros(now.saturating_duration_since(taken)),
                    stream_first_frame_us: first_frame.filter(|_| untold).and_then(micros),
                    decode_us: micros(decode),
                    ..CaptureTiming::default()
                });
                frame.backend_open_observations = reopened;
                if let CaptureGeometryObservation::Observed(geometry) = &frame.geometry {
                    self.last = Some(geometry.clone());
                }
                Ok(frame)
            }
            Err(error) => Err(reopened
                .into_iter()
                .fold(error, DeviceError::with_backend_open_observation)),
        }
    }

    /// The geometry of the frame given last, never of one that came since: what a caller compares
    /// with its frame. Before any it is unknown; no command is sent for it.
    fn observe_geometry(&mut self, _deadline: Instant) -> DeviceResult<CaptureGeometryObservation> {
        Ok(match &self.last {
            Some(geometry) => CaptureGeometryObservation::Observed(geometry.clone()),
            None => CaptureGeometryObservation::Unknown(
                CaptureGeometryUnknownReason::ProducerObservationAbsent,
            ),
        })
    }

    /// Ends the stream and confirms its end, one resource; none when none runs. A stream that could
    /// not be confirmed ended, now or when it ended before, is the close's failure.
    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        if let Some(result) = &self.close_result {
            return result.clone();
        }
        let held = u16::from(self.running.is_some());
        self.stop();
        let result = match &self.unconfirmed {
            Some(unconfirmed) => Err((**unconfirmed).clone()),
            None => Ok(DeviceResourceCloseOutcome::confirmed(held)),
        };
        self.close_result = Some(result.clone());
        result
    }
}

impl Drop for AcipbFrameStream {
    /// The fallback of a stream dropped without its close: it is ended. What that end meets has no
    /// one to read it; a close that must be confirmed is [`CaptureBackend::close_once`].
    fn drop(&mut self) {
        self.stop();
    }
}
