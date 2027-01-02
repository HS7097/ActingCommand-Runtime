// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 S2c (contracts/device-binding.md, "The ACIPB backends"; contracts/
// backend-open-observation.md, "Stream backends and frame freshness"): an Android handset's frames
// as one stream. adb is scripted: each piece of its output comes at its own time, and it ends when
// the script or the Runtime ends it. The stream's three threads are scripted too (`Stage`): their
// own steps are run one after the other, on the gate's one thread, whenever a capture waits or the
// test lets time pass, and the time they go by is the stage's, which moves only to the next thing
// that happens. So no clock is read but for one instant to count from, and nothing sleeps; the
// last test alone runs the system's threads, on an output it sends itself. Every time below is the
// stage's, in milliseconds. A frame is told from another by the shade of its picture. No device is
// reached; the serial is a neutral fake. Workflow #515 S2d: the capture `acipb` on such a stream has
// its own gate on this stage.

// Workflow #515 S2d: the gate of the stream as the capture `acipb` (exec gate map row "#515 S2d").
mod gate_515_s2d;
// Workflow #531: what a capture says of its parts (exec gate map row "#531 capture timing").
mod gate_531_capture_timing;

use super::super::clock::InputBridgePhoneClock;
use super::super::command::InputBridgeCommand;
use super::super::frame::{
    INPUTBRIDGE_FRAME_MAGIC, InputBridgeFrameFormat, InputBridgeFrameProblem,
    InputBridgeFrameReader,
};
use super::super::stream::{
    AcipbFrameStream, InputBridgeStreamBounds, InputBridgeStreamErrors, InputBridgeStreamHost,
    InputBridgeStreamParts, InputBridgeStreamReader, InputBridgeStreamSlot, InputBridgeStreamWatch,
};
use super::super::{
    InputBridgeInvocation, InputBridgeLauncher, InputBridgeLine, InputBridgeProcess,
    InputBridgeSource,
};
use super::{ADB, STDERR, ms, samples, serial};
use crate::capture::scrcpy::{
    FrameSlot, FreshWaitFailure, ScrcpyConfig, SlotClock, SlotState, StreamPicture,
};
use crate::codes::DeviceStage;
use crate::{
    AcipbFrameSizes, AcipbProblem, BackendOpenObservation, CaptureBackend, CaptureExtent,
    CaptureFloor, CaptureGeometryObservation, CaptureRotation, CaptureRotationObservation,
    CaptureRotationSource, DeviceCloseAuthority, DeviceError, DeviceErrorCategory,
    DeviceResourceCloseOutcome, DeviceResourceClosePhase, DeviceResourceKind,
    DeviceResourceQuiescence, DeviceResult, Frame, PixelFormat, StreamCaptureCode, encode_png_fast,
};
use actingcommand_contract::{
    ACIPB_BACKEND, BackendObservationStatus, BackendOpenEntry, BackendOpenSource,
};
use std::collections::VecDeque;
use std::io::{self, Cursor, Read, Write};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

/// How far the phone's clock is ahead of the stage's time.
const PHONE_AHEAD: Duration = Duration::from_secs(435);
/// The size of every picture but where a test says another.
const SIZE: (u32, u32) = (4, 3);

fn host(at: Duration) -> Instant {
    samples::counted_from() + at
}

fn nanos(span: Duration) -> u64 {
    u64::try_from(span.as_nanos()).expect("a short time")
}

/// The phone's clock at `at`.
fn phone(at: Duration) -> u64 {
    nanos(at + PHONE_AHEAD)
}

fn held<T>(state: &Mutex<T>) -> MutexGuard<'_, T> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- frames ----

/// A PNG picture of `size` in one `shade`.
fn picture(shade: u8, size: (u32, u32)) -> Vec<u8> {
    let pixels = vec![shade; (size.0 * size.1 * 3) as usize];
    encode_png_fast(size.0, size.1, &pixels, PixelFormat::Rgb8).expect("a picture")
}

/// A frame as the module writes it: the 40-byte header of the time `captured_ns`, `size` and
/// `rotation`, then `payload`.
fn bytes(captured_ns: u64, size: (u32, u32), rotation: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = INPUTBRIDGE_FRAME_MAGIC.to_be_bytes().to_vec();
    bytes.extend_from_slice(&1_u16.to_be_bytes());
    bytes.extend_from_slice(&2_u16.to_be_bytes());
    bytes.extend_from_slice(&7_u64.to_be_bytes());
    bytes.extend_from_slice(&captured_ns.to_be_bytes());
    bytes.extend_from_slice(&size.0.to_be_bytes());
    bytes.extend_from_slice(&size.1.to_be_bytes());
    bytes.extend_from_slice(&rotation.to_be_bytes());
    let length = u32::try_from(payload.len()).expect("a short payload");
    bytes.extend_from_slice(&length.to_be_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// The frame taken at `taken` whose picture has the shade `shade`, the screen turned a quarter.
fn shot(taken: Duration, shade: u8) -> Vec<u8> {
    bytes(phone(taken), SIZE, 1, &picture(shade, SIZE))
}

/// A piece of an adb's output: when it comes, and its bytes.
type Piece = (Duration, Vec<u8>);

/// Whole frames, each taken, arriving and of a shade.
fn shots(frames: &[(u64, u64, u8)]) -> Vec<Piece> {
    frames
        .iter()
        .map(|(taken, arrives, shade)| (ms(*arrives), shot(ms(*taken), *shade)))
        .collect()
}

/// A frame every 200 ms from the one taken at `first` on, of the shades 1, 2, 3 and so on, each
/// 350 ms on its way, until one would arrive at `until` or later; the phone's clock is `ahead`
/// more than it is for the touch.
fn steady(first: u64, until: u64, ahead: Duration) -> Vec<Piece> {
    (0..)
        .map(|number| (number, first + 200 * number))
        .take_while(|(_, taken)| taken + 350 < until)
        .map(|(number, taken)| {
            let shade = u8::try_from(number % 250 + 1).expect("a shade");
            (ms(taken + 350), shot(ms(taken) + ahead, shade))
        })
        .collect()
}

// ---- the scripted adb ----

/// What one adb child does.
struct Script {
    pieces: Vec<Piece>,
    /// When it ends by itself, after its last piece.
    ends: Option<Duration>,
    /// Whether its end is confirmed when the Runtime ends it.
    end_confirmed: bool,
    /// How long after the Runtime ended it the reader of its errors comes to their end; `None`,
    /// never.
    errors_end: Option<Duration>,
}

impl Script {
    /// A child that gives `pieces` and goes on.
    fn giving(pieces: Vec<Piece>) -> Self {
        Self {
            pieces,
            ends: None,
            end_confirmed: true,
            errors_end: Some(Duration::ZERO),
        }
    }

    fn ending(self, at: u64) -> Self {
        Self {
            ends: Some(ms(at)),
            ..self
        }
    }
}

struct Child {
    pieces: VecDeque<Piece>,
    ends: Option<Duration>,
    end_confirmed: bool,
    errors_end: Option<Duration>,
    ended_by_runtime: Option<Duration>,
}

impl Child {
    /// When its output next has something to read: a piece, or its end.
    fn next_output(&self) -> Option<Duration> {
        if self.ended_by_runtime.is_some() {
            return Some(Duration::ZERO);
        }
        self.pieces.front().map(|(at, _)| *at).or(self.ends)
    }

    /// When the reader of its errors comes to their end, once that is known.
    fn errors_over(&self) -> Option<Duration> {
        let (ended, late) = self.ended_by_runtime.zip(self.errors_end)?;
        Some(ended + late)
    }

    fn ended(&self, now: Duration) -> bool {
        self.ended_by_runtime.is_some() || self.ends.is_some_and(|at| at <= now)
    }
}

/// A scripted child's output, read only when it has something to read.
struct ScriptedOutput(Arc<Mutex<Child>>);

impl Read for ScriptedOutput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut child = held(&self.0);
        if child.ended_by_runtime.is_some() {
            return Ok(0);
        }
        let Some((_, piece)) = child.pieces.front_mut() else {
            return Ok(0);
        };
        let count = piece.len().min(buffer.len());
        buffer[..count].copy_from_slice(&piece[..count]);
        piece.drain(..count);
        if piece.is_empty() {
            child.pieces.pop_front();
        }
        Ok(count)
    }
}

struct ScriptedChild {
    child: Arc<Mutex<Child>>,
    time: Arc<AtomicU64>,
    launched: Duration,
}

impl ScriptedChild {
    fn now(&self) -> Duration {
        Duration::from_nanos(self.time.load(Ordering::Acquire))
    }
}

/// The failure of a child whose end cannot be confirmed.
fn child_did_not_end() -> DeviceError {
    DeviceError::fatal("scripted adb child did not exit").with_resource_close_cause(
        DeviceResourceKind::ExternalChild,
        DeviceResourceClosePhase::Deadline,
        "inputbridge",
        None,
        None,
        DeviceResourceQuiescence::Unconfirmed,
        1,
    )
}

impl InputBridgeProcess for ScriptedChild {
    fn input(&mut self) -> Option<Box<dyn Write + Send>> {
        None
    }

    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(ScriptedOutput(Arc::clone(&self.child))))
    }

    fn errors(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(Cursor::new(STDERR.to_vec())))
    }

    fn next_line(&mut self, _span: Duration, _limit: usize) -> InputBridgeLine {
        InputBridgeLine::Unreadable
    }

    fn ended(&mut self) -> io::Result<bool> {
        Ok(held(&self.child).ended(self.now()))
    }

    fn elapsed(&self) -> Duration {
        self.now().saturating_sub(self.launched)
    }

    fn pause(&mut self, _span: Duration) -> io::Result<()> {
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        let now = self.now();
        let mut child = held(&self.child);
        if !child.end_confirmed {
            return Err(child_did_not_end());
        }
        child.ended_by_runtime = Some(now);
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

// ---- the scripted threads ----

/// The three threads of one stream, stepped by hand.
struct Running {
    child: Arc<Mutex<Child>>,
    watch: Option<InputBridgeStreamWatch>,
    frames: Option<InputBridgeStreamReader>,
    errors: Option<InputBridgeStreamErrors>,
    next_look: Duration,
}

impl Running {
    /// When the next thing of the stream happens.
    fn next(&self) -> Duration {
        let output = self
            .frames
            .as_ref()
            .and_then(|_| held(&self.child).next_output());
        let look = self.watch.as_ref().map(|_| self.next_look);
        let errors = self
            .errors
            .as_ref()
            .and_then(|_| held(&self.child).errors_over());
        output
            .into_iter()
            .chain(look)
            .chain(errors)
            .min()
            .unwrap_or(Duration::MAX)
    }

    fn output_due(&self, at: Duration) -> bool {
        held(&self.child)
            .next_output()
            .is_some_and(|next| next <= at)
    }

    fn errors_due(&self, at: Duration) -> bool {
        held(&self.child)
            .errors_over()
            .is_some_and(|over| over <= at)
    }

    /// What happens at `at`: its output is read as far as it came, then the watch looks, as it
    /// does at every change, and the errors are read when they come to their end. Whether something
    /// was read or the child is over.
    fn happen(&mut self, at: Duration) -> bool {
        let mut happened = false;
        while self.output_due(at) {
            let Some(frames) = &mut self.frames else {
                break;
            };
            happened = true;
            if !frames.read_on() {
                self.frames = None;
            }
        }
        if let Some(watch) = &mut self.watch {
            if watch.look() {
                self.next_look = at + InputBridgeStreamBounds::runtime().look;
            } else {
                self.watch = None;
                happened = true;
            }
        }
        if self.errors_due(at)
            && let Some(errors) = self.errors.take()
        {
            errors.run();
            happened = true;
        }
        happened
    }
}

struct Launched {
    arguments: Vec<String>,
    child: Arc<Mutex<Child>>,
}

/// The scripted adb and the scripted threads, on one time.
struct Stage {
    time: Arc<AtomicU64>,
    clock: Arc<InputBridgePhoneClock>,
    /// The children to come, `None` one the system does not start.
    scripts: Mutex<VecDeque<Option<Script>>>,
    launched: Mutex<Vec<Launched>>,
    running: Mutex<Vec<Running>>,
}

impl Stage {
    fn time(&self) -> Duration {
        Duration::from_nanos(self.time.load(Ordering::Acquire))
    }

    /// Lets time go on to the next thing that happens, at most to `until`; whether anything did.
    fn step(&self, until: Duration) -> bool {
        let mut running = held(&self.running);
        let next = running.iter().map(Running::next).min().unwrap_or(until);
        let at = next.min(until).max(self.time());
        self.time.store(nanos(at), Ordering::Release);
        let mut happened = false;
        for stream in running.iter_mut() {
            happened |= stream.happen(at);
        }
        happened
    }

    /// Lets time pass until `at`, no capture waiting.
    fn pass_until(&self, at: u64) {
        while self.time() < ms(at) {
            self.step(ms(at));
        }
    }

    fn launches(&self) -> usize {
        held(&self.launched).len()
    }

    fn ended_by_runtime(&self, index: usize) -> Option<Duration> {
        held(&held(&self.launched)[index].child).ended_by_runtime
    }

    /// The touch asked at `asked` and the phone answered 4 ms later on its way.
    fn touched(&self, asked: u64) {
        self.clock
            .touch_answered(host(ms(asked)), phone(ms(asked + 4)));
    }
}

impl InputBridgeLauncher for Stage {
    fn launch(
        &self,
        invocation: &InputBridgeInvocation,
    ) -> io::Result<Box<dyn InputBridgeProcess>> {
        let now = self.time();
        let mut launched = held(&self.launched);
        assert!(
            launched
                .iter()
                .all(|earlier| held(&earlier.child).ended(now)),
            "a stream starts only after the last one ended"
        );
        let script = held(&self.scripts)
            .pop_front()
            .expect("a script for every launch")
            .ok_or_else(|| io::Error::other("neutral launch refusal"))?;
        let child = Arc::new(Mutex::new(Child {
            pieces: script.pieces.into(),
            ends: script.ends,
            end_confirmed: script.end_confirmed,
            errors_end: script.errors_end,
            ended_by_runtime: None,
        }));
        launched.push(Launched {
            arguments: invocation.arguments(),
            child: Arc::clone(&child),
        });
        Ok(Box::new(ScriptedChild {
            child,
            time: Arc::clone(&self.time),
            launched: now,
        }))
    }
}

impl InputBridgeStreamHost for Stage {
    fn run(&self, parts: InputBridgeStreamParts) -> io::Result<()> {
        let child = held(&self.launched)
            .last()
            .map(|launched| Arc::clone(&launched.child))
            .expect("a launch");
        held(&self.running).push(Running {
            child,
            watch: Some(parts.watch),
            frames: Some(parts.frames),
            errors: Some(parts.errors),
            next_look: self.time(),
        });
        Ok(())
    }

    /// What the caller just changed is seen at once, as the watch sees it; when nothing comes of
    /// it, time goes on.
    fn wait(&self, _slot: &InputBridgeStreamSlot, _seen: u64, until: Instant) {
        if !self.step(self.time()) {
            self.step(until.saturating_duration_since(samples::counted_from()));
        }
    }
}

/// A stage whose children do what `scripts` say, in turn, and the phone reached through it.
fn staged(scripts: Vec<Option<Script>>) -> (Arc<Stage>, InputBridgeSource) {
    let time = Arc::new(AtomicU64::new(0));
    let read = Arc::clone(&time);
    let clock = Arc::new(InputBridgePhoneClock::on(Box::new(move || {
        host(Duration::from_nanos(read.load(Ordering::Acquire)))
    })));
    let stage = Arc::new(Stage {
        time,
        clock: Arc::clone(&clock),
        scripts: Mutex::new(scripts.into()),
        launched: Mutex::default(),
        running: Mutex::default(),
    });
    let source = InputBridgeSource::new(ADB, serial())
        .with_launcher(Arc::clone(&stage) as Arc<dyn InputBridgeLauncher>)
        .with_clock(clock);
    (stage, source)
}

/// A stream of frames on a stage whose children do what `scripts` say, in turn, within `bounds`.
fn streaming_within(
    bounds: InputBridgeStreamBounds,
    scripts: Vec<Option<Script>>,
) -> (Arc<Stage>, AcipbFrameStream) {
    let (stage, source) = staged(scripts);
    let stream = AcipbFrameStream::new(source, InputBridgeFrameFormat::Png)
        .on(Arc::clone(&stage) as Arc<dyn InputBridgeStreamHost>)
        .within(bounds);
    (stage, stream)
}

fn streaming(scripts: Vec<Script>) -> (Arc<Stage>, AcipbFrameStream) {
    streaming_within(
        InputBridgeStreamBounds::runtime(),
        scripts.into_iter().map(Some).collect(),
    )
}

// ---- what a capture gives ----

/// The floor of an input that completed at `at`.
fn after(at: u64) -> Option<CaptureFloor> {
    Some(CaptureFloor {
        after: Some(host(ms(at))),
        after_sequence: None,
    })
}

/// The floor of who waits for a frame newer than `frame`.
fn newer_than(frame: &Frame) -> Option<CaptureFloor> {
    Some(CaptureFloor {
        after: None,
        after_sequence: Some(sequence(frame)),
    })
}

fn sequence(frame: &Frame) -> u64 {
    frame.stream.expect("a stream's frame").sequence
}

fn shade(frame: &Frame) -> u8 {
    frame.pixels[0]
}

fn cause(error: &DeviceError) -> Option<AcipbProblem> {
    error.acipb_failure().map(|failure| failure.problem)
}

/// Where a failure arose, as the catalog names it.
fn step_of(error: &DeviceError) -> Option<&'static str> {
    error
        .diagnostic()
        .map(|diagnostic| diagnostic.stage().as_str())
}

/// The reports of the streams started again: each a capture's open of `acipb`, its connection as
/// `connected` says, passed with the picture's size when `passed` and else failed, with `words`.
fn assert_reopened(
    observations: &[BackendOpenObservation],
    connected: bool,
    passed: bool,
    words: &[&str],
) {
    let status = |passed: bool| {
        if passed {
            BackendObservationStatus::Passed
        } else {
            BackendObservationStatus::Failed
        }
    };
    let [observation] = observations else {
        panic!("one stream started again: {observations:?}");
    };
    let report = &observation.report;
    assert_eq!(report.entry, BackendOpenEntry::Capture);
    assert_eq!(report.source, BackendOpenSource::Native);
    assert_eq!(report.requested, ACIPB_BACKEND);
    assert_eq!(report.selected.as_deref(), passed.then_some(ACIPB_BACKEND));
    assert_eq!(report.connection, status(connected));
    assert_eq!(report.status, status(passed));
    assert_eq!(report.capture_check, status(passed));
    assert_eq!(report.frame_width, passed.then_some(SIZE.0));
    assert_eq!(report.frame_height, passed.then_some(SIZE.1));
    let said = report
        .warnings
        .iter()
        .map(|warning| warning.text())
        .collect::<Vec<_>>();
    assert_eq!(said, words);
}

// ---- the gate ----

/// scrcpy's clock standing still, for a slot that must answer at once.
struct Still(Instant);

impl SlotClock for Still {
    fn now(&self) -> Instant {
        self.0
    }

    fn wait<'a>(
        &self,
        _ready: &Condvar,
        _state: MutexGuard<'a, SlotState>,
        _deadline: Instant,
    ) -> Result<MutexGuard<'a, SlotState>, FreshWaitFailure> {
        Err(FreshWaitFailure::Poisoned)
    }
}

/// The rule the stream is for: a frame taken before an input is not given after it, though it
/// arrives after it. A frame is taken every 200 ms and is 350 ms on its way; the input completes at
/// 1100, its last answer asked at 1092. The frame taken at 1000 arrives at 1350 and is passed over,
/// as are the two older ones; the one given is the one taken at 1200, at 1550, when it arrives.
/// The same three arrivals and the same floor in the scrcpy backend's own slot, with its own
/// estimate of the clocks (the smallest difference between an arrival and its capture) and its own
/// margin: it gives the frame taken at 1000, whose way it takes for a difference of the clocks. An
/// input that completes at 1160 leaves the frame of 1200 out by the margin of 50 ms.
#[test]
fn s2c_1_a_frame_taken_before_an_input_is_not_given_though_it_arrives_after_it() {
    let frames = [
        (600, 950, 1),
        (800, 1_150, 2),
        (1_000, 1_350, 3),
        (1_200, 1_550, 4),
        (1_400, 1_750, 5),
    ];
    let (stage, mut stream) = streaming(vec![Script::giving(shots(&frames))]);
    assert_eq!(shade(&stream.capture().expect("the first frame")), 1);
    assert_eq!(stage.time(), ms(950));
    stage.pass_until(1_100);
    stage.touched(1_092);
    let frame = stream.capture_fresh(after(1_100)).expect("a frame");
    assert_eq!(shade(&frame), 4);
    assert_eq!(stage.time(), ms(1_550));

    let scrcpy = ScrcpyConfig::default();
    let slot = FrameSlot::new(host(Duration::ZERO), scrcpy.offset_window);
    for (taken, arrives, shade) in &frames[..3] {
        slot.update(|state| {
            state.publish(
                StreamPicture::rgb8(1, 1, vec![*shade; 3]),
                phone(ms(*taken)) / 1_000,
                host(ms(*arrives)),
            );
        });
    }
    let let_through = slot
        .wait_fresh(
            after(1_100),
            Duration::ZERO,
            scrcpy.fresh_margin,
            &Still(host(ms(1_350))),
        )
        .expect("scrcpy's estimate takes it for a frame of after the input");
    assert_eq!(
        let_through.stamp().device_pts_us,
        phone(ms(1_000)) / 1_000,
        "taken before the input"
    );

    let frame = stream.capture_fresh(after(1_160)).expect("a frame");
    assert_eq!(shade(&frame), 5);
    assert_eq!(stage.time(), ms(1_750));
    assert_eq!(stage.launches(), 1);
    assert!(frame.backend_open_observations.is_empty());
}

/// The touch's times are of another clock: the frames' went on for 10 s while the touch's stood
/// still. Told by the touch, every frame would be 10 s younger than it is and the first at hand
/// would pass for one of after the input. The touch's times are dropped at the first frame; the
/// start of the stream alone tells the time, some 600 ms early here, and the first frame it shows
/// to be of after the input at 1100 is given: the one taken at 1800. That it happened is said in
/// the report of the stream's next start, beside why that is.
#[test]
fn s2c_2_a_touch_of_another_clock_lets_no_old_frame_through_and_is_said_once() {
    let slept = ms(10_000);
    let (stage, mut stream) = streaming(vec![
        Script::giving(steady(600, 14_000, slept)),
        Script::giving(steady(12_900, 16_000, slept)),
    ]);
    stage.touched(0);
    stream.capture().expect("the first frame");
    stage.pass_until(1_100);
    stage.touched(1_092);
    let frame = stream.capture_fresh(after(1_100)).expect("a frame");
    assert_eq!(shade(&frame), 7);
    assert_eq!(stage.time(), ms(2_150));

    stage.pass_until(12_300);
    let frame = stream.capture().expect("a frame of the next stream");
    assert_eq!(stage.launches(), 2);
    assert_reopened(
        &frame.backend_open_observations,
        true,
        true,
        &["stream_reopened idle", "phone_clock touch_dropped"],
    );
}

/// Without an input: the newest frame alone is kept and given at once, the same one again to who
/// asks no more of it, the next one to who names it. A frame taken more than a second before the
/// capture was asked is passed over, though it is the newest: here one that was 1.5 s on its way.
/// A frame carries its number, its time on the phone's clock and when it arrived, how long the
/// capture took and its header's geometry; the display's geometry stays that of the frame given
/// last, whatever came since, and a frame of another size and rotation is given as it is.
#[test]
fn s2c_3_the_newest_frame_is_given_unless_it_is_too_old_and_the_geometry_is_the_given_ones() {
    let mut pieces = shots(&[
        (600, 950, 1),
        (800, 1_150, 2),
        (1_000, 1_350, 3),
        (1_400, 2_900, 4),
        (2_600, 3_400, 5),
    ]);
    let turned = (3, 4);
    pieces.push((
        ms(3_900),
        bytes(phone(ms(3_600)), turned, 0, &picture(6, turned)),
    ));
    let (stage, mut stream) = streaming(vec![Script::giving(pieces)]);
    stage.touched(0);
    stage.pass_until(10);
    assert_eq!(stage.launches(), 0, "nothing is started before a capture");
    assert_eq!(
        stream.observe_geometry(samples::unreached_deadline()),
        Ok(CaptureGeometryObservation::Unknown(
            crate::CaptureGeometryUnknownReason::ProducerObservationAbsent
        ))
    );
    stream.capture().expect("the first frame");

    stage.pass_until(1_200);
    let newest = stream.capture().expect("a frame");
    assert_eq!((shade(&newest), stage.time()), (2, ms(1_200)));
    let stamp = newest.stream.expect("a stream's frame");
    assert_eq!(stamp.device_pts_us, phone(ms(800)) / 1_000);
    assert_eq!(stamp.received_at, host(ms(1_150)));
    let again = stream.capture().expect("the same frame");
    assert_eq!(sequence(&again), sequence(&newest));
    let next = stream
        .capture_fresh(newer_than(&newest))
        .expect("the next frame");
    assert_eq!((shade(&next), stage.time()), (3, ms(1_350)));
    assert!(sequence(&next) > sequence(&newest));
    assert_eq!(next.capture_acquire_us(), Some(150_000));

    stage.pass_until(2_950);
    let given = stream.capture().expect("a frame young enough");
    assert_eq!((shade(&given), stage.time()), (5, ms(3_400)));

    let geometry = |frame: &Frame| match &frame.geometry {
        CaptureGeometryObservation::Observed(geometry) => {
            (geometry.logical_display_extent, geometry.rotation)
        }
        other => panic!("a frame carries its geometry: {other:?}"),
    };
    let observed = |rotation| CaptureRotationObservation::Observed {
        rotation,
        source: CaptureRotationSource::FrameHeader,
    };
    let extent = |(width, height)| CaptureExtent::new(width, height).expect("an extent");
    assert_eq!(
        geometry(&given),
        (extent(SIZE), observed(CaptureRotation::R90))
    );
    stage.pass_until(3_950);
    assert_eq!(
        stream.observe_geometry(samples::unreached_deadline()),
        Ok(given.geometry.clone()),
        "not the one that came since"
    );
    let last = stream.capture().expect("the turned frame");
    assert_eq!(shade(&last), 6);
    assert_eq!(
        geometry(&last),
        (extent(turned), observed(CaptureRotation::R0))
    );
    assert_eq!(
        stream.observe_geometry(samples::unreached_deadline()),
        Ok(last.geometry.clone())
    );
    assert_eq!(stage.launches(), 1);
}

/// A stream's frames are read out of its output in whatever pieces it comes, one byte at a time or
/// all at once: the same frames, and between two of them alone it is between frames. A whole frame
/// whose picture is of another size than its header names, or is none, says so and the next begins
/// after it. A header that is none is refused, and so is one of another format than was asked.
#[test]
fn s2c_4_frames_are_read_out_of_any_pieces() {
    let mut wire = shot(ms(600), 1);
    wire.extend(bytes(phone(ms(800)), (3, 4), 0, &picture(2, SIZE)));
    wire.extend(bytes(phone(ms(900)), SIZE, 0, b"neutral"));
    wire.extend(shot(ms(1_000), 3));
    let reader = || InputBridgeFrameReader::new(InputBridgeFrameFormat::Png, 4_096);
    for size in [1, 7, 39, 40, 41, wire.len()] {
        let mut frames = reader();
        let mut read = Vec::new();
        for piece in wire.chunks(size) {
            let mut rest = piece;
            while let Some(frame) = frames.take(&mut rest).expect("headers") {
                read.push((
                    frame.header.capture_monotonic_ns,
                    frame.payload,
                    frame.picture,
                ));
            }
            assert!(rest.is_empty(), "{size}");
        }
        assert_eq!(
            read,
            [
                (phone(ms(600)), picture(1, SIZE), Ok(())),
                (
                    phone(ms(800)),
                    picture(2, SIZE),
                    Err(InputBridgeFrameProblem::PictureSizeMismatch {
                        header: (3, 4),
                        picture: SIZE,
                    })
                ),
                (
                    phone(ms(900)),
                    b"neutral".to_vec(),
                    Err(InputBridgeFrameProblem::PictureUnreadable)
                ),
                (phone(ms(1_000)), picture(3, SIZE), Ok(())),
            ],
            "{size}"
        );
        assert!(frames.between_frames(), "{size}");
    }

    for cut in [1, 39, 40, 60] {
        let mut frames = reader();
        let mut rest = &wire[..cut];
        assert!(matches!(frames.take(&mut rest), Ok(None)), "{cut}");
        assert!(!frames.between_frames(), "{cut}");
    }

    let refused = |at: usize, value: u8| {
        let mut wire = wire.clone();
        wire[at] = value;
        reader().take(&mut wire.as_slice()).err()
    };
    assert_eq!(refused(3, 0), Some(InputBridgeFrameProblem::MagicWrong));
    assert_eq!(refused(7, 1), Some(InputBridgeFrameProblem::FormatNotPng));
}

/// The output ends in the middle of a frame while a capture waits: the half frame is never given,
/// another stream is started by the same command once the first is over, and the capture gets a
/// frame of it that meets the floor it had; the report of that start is on the frame. An output
/// that ends again in the same capture is its failure, `session_ended`, with that start's report,
/// failed, on it; no third stream is started.
#[test]
fn s2c_5_a_stream_that_breaks_is_started_again_once_in_a_capture() {
    let halved = || {
        let mut pieces = shots(&[(600, 950, 1)]);
        let mut half = shot(ms(800), 2);
        half.truncate(60);
        pieces.push((ms(1_150), half));
        Script::giving(pieces).ending(1_200)
    };
    let (stage, mut stream) =
        streaming(vec![halved(), Script::giving(shots(&[(1_800, 2_150, 3)]))]);
    let first = stream.capture().expect("the first frame");
    stage.pass_until(1_000);
    stage.touched(992);
    let frame = stream
        .capture_fresh(after(1_000))
        .expect("of the next stream");
    assert_eq!((shade(&frame), stage.time()), (3, ms(2_150)));
    assert!(sequence(&frame) > sequence(&first));
    assert_reopened(
        &frame.backend_open_observations,
        true,
        true,
        &["stream_reopened broken"],
    );
    assert_eq!(stage.launches(), 2);
    let command = InputBridgeCommand::Stream {
        format: InputBridgeFrameFormat::Png,
    };
    for launched in held(&stage.launched).iter() {
        assert_eq!(launched.arguments, command.adb_arguments(&serial()));
    }

    let (stage, mut stream) = streaming(vec![halved(), Script::giving(Vec::new()).ending(1_700)]);
    stream.capture().expect("the first frame");
    stage.pass_until(1_000);
    let error = stream
        .capture_fresh(after(1_000))
        .expect_err("broken twice");
    assert_eq!(cause(&error), Some(AcipbProblem::SessionEnded));
    assert_eq!(step_of(&error), Some("capture_acipb_stream_read"));
    assert_eq!((stage.launches(), stage.time()), (2, ms(1_700)));
    assert_reopened(
        error.backend_open_observations(),
        false,
        false,
        &["stream_reopened broken"],
    );
}

/// Bytes that are no header where one belongs end the stream, whose child still runs, in that same
/// look; the second time in a capture is its failure, a frame of no usable layout. A picture that
/// cannot be used is passed over alone: one of another size than its header names, and one that
/// begins as a picture and cannot be decoded. Three in a row end the stream, and the second such
/// stream in a capture is its failure with both sizes.
#[test]
fn s2c_6_a_bad_header_ends_the_stream_and_a_bad_picture_is_passed_over_until_the_third() {
    let garbage = |at: u64| (ms(at), vec![0x55; 40]);
    let mut first = shots(&[(600, 950, 1)]);
    first.push(garbage(1_150));
    let (stage, mut stream) = streaming(vec![
        Script::giving(first),
        Script::giving(vec![garbage(1_700)]),
    ]);
    let given = stream.capture().expect("the first frame");
    let error = stream
        .capture_fresh(newer_than(&given))
        .expect_err("no headers");
    assert_eq!(cause(&error), Some(AcipbProblem::FrameUnreadable));
    assert_eq!(
        error.diagnostic().map(|diagnostic| diagnostic.category()),
        Some(DeviceErrorCategory::FrameLayout)
    );
    assert_eq!(stage.ended_by_runtime(0), Some(ms(1_150)));
    assert_eq!(stage.ended_by_runtime(1), Some(ms(1_700)));

    let missized = |taken: u64, at: u64| {
        let payload = picture(9, SIZE);
        (ms(at), bytes(phone(ms(taken)), (3, 4), 0, &payload))
    };
    let mut undecodable = picture(9, SIZE);
    undecodable.truncate(33);
    let mut pieces = shots(&[(600, 950, 1)]);
    pieces.push(missized(800, 1_150));
    pieces.push((ms(1_350), bytes(phone(ms(1_000)), SIZE, 1, &undecodable)));
    pieces.extend(shots(&[(1_200, 1_550, 4)]));
    let (stage, mut stream) = streaming(vec![Script::giving(pieces)]);
    let given = stream.capture().expect("the first frame");
    let frame = stream
        .capture_fresh(newer_than(&given))
        .expect("the next good one");
    assert_eq!((shade(&frame), stage.time()), (4, ms(1_550)));
    assert_eq!(stage.launches(), 1);

    let mut first = shots(&[(600, 950, 1)]);
    first.extend([
        missized(800, 1_150),
        missized(1_000, 1_350),
        missized(1_200, 1_550),
    ]);
    let second = vec![
        missized(2_150, 2_500),
        missized(2_350, 2_700),
        missized(2_550, 2_900),
    ];
    let (stage, mut stream) = streaming(vec![Script::giving(first), Script::giving(second)]);
    let given = stream.capture().expect("the first frame");
    let error = stream
        .capture_fresh(newer_than(&given))
        .expect_err("three and three");
    let failure = error.acipb_failure().expect("its cause");
    assert_eq!(failure.problem, AcipbProblem::PictureSizeMismatch);
    assert_eq!(
        failure.sizes,
        Some(AcipbFrameSizes {
            header_width: 3,
            header_height: 4,
            picture_width: 4,
            picture_height: 3,
        })
    );
    assert_eq!((stage.launches(), stage.time()), (2, ms(2_900)));
    assert_reopened(
        error.backend_open_observations(),
        true,
        false,
        &["stream_reopened broken"],
    );
}

/// Ten seconds after the last capture, and not before, the stream is ended; the next capture starts
/// another, reports it as idle's, and its frames are numbered above the last one's. A stream that
/// gave all its frames and ended between two of them is started again the same way, reported as
/// expired: five times in a row within a few seconds, which as breaks would have been a failure at
/// the third.
#[test]
fn s2c_7_an_idle_or_expired_stream_is_started_again_and_counts_as_no_break() {
    let none = Duration::ZERO;
    let (stage, mut stream) = streaming(vec![
        Script::giving(steady(600, 23_000, none)),
        Script::giving(steady(21_600, 23_000, none)),
    ]);
    stream.capture().expect("the first frame");
    stage.pass_until(10_900);
    assert_eq!(stage.ended_by_runtime(0), None);
    let kept = stream.capture().expect("of the same stream");
    assert_eq!((stage.launches(), stage.time()), (1, ms(10_950)));
    stage.pass_until(20_850);
    assert_eq!(stage.ended_by_runtime(0), None);
    stage.pass_until(21_100);
    assert_eq!(stage.ended_by_runtime(0), Some(ms(20_950)));
    let frame = stream.capture().expect("of another stream");
    assert_eq!((stage.launches(), stage.time()), (2, ms(21_950)));
    assert!(sequence(&frame) > sequence(&kept));
    assert_reopened(
        &frame.backend_open_observations,
        true,
        true,
        &["stream_reopened idle"],
    );

    let round = 1_250;
    let scripts = (0..6_u64)
        .map(|number| {
            let start = number * round;
            let frames = [
                (start + 600, start + 950, 1),
                (start + 800, start + 1_150, 2),
            ];
            Some(Script::giving(shots(&frames)).ending(start + 1_200))
        })
        .collect();
    let two = InputBridgeStreamBounds {
        frames: 2,
        ..InputBridgeStreamBounds::runtime()
    };
    let (stage, mut stream) = streaming_within(two, scripts);
    stream.capture().expect("the first frame");
    for number in 1..6_u64 {
        stage.pass_until(number * round);
        let frame = stream.capture().expect("of another stream");
        assert_eq!(stage.time(), ms(number * round + 950));
        assert_reopened(
            &frame.backend_open_observations,
            true,
            true,
            &["stream_reopened expired"],
        );
    }
    assert_eq!(stage.launches(), 6);
}

/// Three breaks within a minute are a failure, though each is the first of its own capture: the
/// first two streams that broke were started again silently, the third is not. A minute later the
/// earlier breaks no longer count and the same break is one again.
#[test]
fn s2c_8_the_third_break_in_a_minute_is_a_failure() {
    let brief =
        |start: u64| Script::giving(shots(&[(start + 600, start + 950, 1)])).ending(start + 1_000);
    let broken_twice = || {
        let (stage, mut stream) =
            streaming(vec![brief(0), brief(1_050), brief(2_100), brief(62_200)]);
        stream.capture().expect("the first frame");
        for again in [1_050, 2_100] {
            stage.pass_until(again);
            let frame = stream.capture().expect("of another stream");
            assert_reopened(
                &frame.backend_open_observations,
                true,
                true,
                &["stream_reopened broken"],
            );
        }
        (stage, stream)
    };

    let (stage, mut stream) = broken_twice();
    stage.pass_until(3_150);
    let error = stream.capture().expect_err("the third break");
    assert_eq!(cause(&error), Some(AcipbProblem::SessionEnded));
    assert_eq!((stage.launches(), stage.time()), (3, ms(3_150)));
    assert!(error.backend_open_observations().is_empty());

    let (stage, mut stream) = broken_twice();
    stage.pass_until(62_200);
    stream.capture().expect("of a fourth stream");
    assert_eq!((stage.launches(), stage.time()), (4, ms(63_150)));
}

/// A stream that gave a frame and then none for 3 s is stuck: its child is ended and another is
/// started, reported as stuck. One that gives no first frame is given 10 s; the second in a capture
/// is its failure, `no_answer` (the capture given longer here than the Runtime gives one, whose own
/// limit is S2d's gate). A stream that goes on giving frames, all of them taken long ago, is
/// not broken: the capture waits for one new enough, 5 s and the 950 ms this stream took to its first
/// frame (S2d), and fails `capture_frame_stale`, the stream going on.
#[test]
fn s2c_9_a_stream_that_gives_nothing_is_stuck_and_one_that_gives_old_frames_is_stale() {
    let (stage, mut stream) = streaming(vec![
        Script::giving(shots(&[(600, 950, 1)])),
        Script::giving(shots(&[(4_550, 4_900, 2)])),
    ]);
    let given = stream.capture().expect("the first frame");
    let frame = stream
        .capture_fresh(newer_than(&given))
        .expect("of another stream");
    assert_eq!(stage.ended_by_runtime(0), Some(ms(3_950)));
    assert_eq!((shade(&frame), stage.time()), (2, ms(4_900)));
    assert_reopened(
        &frame.backend_open_observations,
        true,
        true,
        &["stream_reopened stuck"],
    );

    let silent = || Some(Script::giving(Vec::new()));
    let patient = InputBridgeStreamBounds {
        capture_wait: ms(60_000),
        ..InputBridgeStreamBounds::runtime()
    };
    let (stage, mut stream) = streaming_within(patient, vec![silent(), silent()]);
    let error = stream.capture().expect_err("no frame");
    assert_eq!(cause(&error), Some(AcipbProblem::NoAnswer));
    assert_eq!(step_of(&error), Some("capture_acipb_stream_first_frame"));
    assert_eq!(stage.ended_by_runtime(0), Some(ms(10_000)));
    assert_eq!(stage.ended_by_runtime(1), Some(ms(20_000)));
    assert_reopened(
        error.backend_open_observations(),
        false,
        false,
        &["stream_reopened stuck"],
    );

    let old = (0..15_u64)
        .map(|number| (600, 950 + 500 * number, 1))
        .collect::<Vec<_>>();
    let (stage, mut stream) = streaming(vec![Script::giving(shots(&old))]);
    stream.capture().expect("the first frame");
    stage.pass_until(1_000);
    stage.touched(992);
    let error = stream.capture_fresh(after(1_000)).expect_err("all old");
    assert_eq!(
        error.stream_capture_code(),
        Some(StreamCaptureCode::CaptureFrameStale)
    );
    assert_eq!(cause(&error), None);
    assert_eq!(
        error.diagnostic().map(|diagnostic| diagnostic.stage()),
        Some(DeviceStage::CaptureAcipbStreamFreshWait.location())
    );
    assert_eq!((stage.launches(), stage.time()), (1, ms(6_950)));
    assert_eq!(stage.ended_by_runtime(0), None);
}

fn close(stream: &mut AcipbFrameStream) -> DeviceResult<DeviceResourceCloseOutcome> {
    stream.close_once(DeviceCloseAuthority::LocalOnly)
}

/// The close ends the stream's child and confirms one resource, and answers the same again; one
/// that started nothing confirms none; after it no capture starts a stream. A child whose end
/// cannot be confirmed, and a reader that never comes to its end, make the close fail unconfirmed.
/// So does a stream that ended by itself with nobody there to be told: the next capture fails
/// `not_ended` with its resources and starts no other, and the close still says it.
#[test]
fn s2c_10_the_close_confirms_the_stream_ended_or_says_it_could_not() {
    let steadily = || Script::giving(steady(600, 14_000, Duration::ZERO));
    let (stage, mut stream) = streaming(vec![steadily()]);
    stream.capture().expect("a frame");
    for _ in 0..2 {
        assert_eq!(
            close(&mut stream),
            Ok(DeviceResourceCloseOutcome::confirmed(1))
        );
    }
    assert_eq!(stage.ended_by_runtime(0), Some(ms(950)));
    let error = stream.capture().expect_err("closed");
    assert_eq!(cause(&error), Some(AcipbProblem::SessionEnded));
    assert_eq!(stage.launches(), 1);

    let (_stage, mut stream) = streaming(Vec::new());
    assert_eq!(
        close(&mut stream),
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    );

    let kinds = |error: &DeviceError| {
        assert_eq!(
            error.resource_quiescence(),
            Some(DeviceResourceQuiescence::Unconfirmed)
        );
        error
            .resource_close_causes()
            .iter()
            .map(|cause| cause.resource())
            .collect::<Vec<_>>()
    };
    let unconfirmed = || Script {
        end_confirmed: false,
        ..steadily()
    };
    let (_stage, mut stream) = streaming(vec![unconfirmed()]);
    stream.capture().expect("a frame");
    let error = close(&mut stream).expect_err("the child runs on");
    assert_eq!(kinds(&error), [DeviceResourceKind::ExternalChild]);

    let (stage, mut stream) = streaming(vec![Script {
        errors_end: None,
        ..steadily()
    }]);
    stream.capture().expect("a frame");
    let error = close(&mut stream).expect_err("a reader reads on");
    assert_eq!(kinds(&error), [DeviceResourceKind::PipeReader]);
    assert_eq!(stage.ended_by_runtime(0), Some(ms(950)));

    let (stage, mut stream) = streaming(vec![unconfirmed()]);
    stream.capture().expect("a frame");
    stage.pass_until(12_040);
    for _ in 0..2 {
        let error = stream.capture().expect_err("not confirmed ended");
        assert_eq!(cause(&error), Some(AcipbProblem::NotEnded));
        assert_eq!(step_of(&error), Some("capture_acipb_stream_close"));
        assert_eq!(kinds(&error), [DeviceResourceKind::ExternalChild]);
    }
    assert_eq!(stage.launches(), 1, "no other is started");
    let error = close(&mut stream).expect_err("still not confirmed");
    assert_eq!(kinds(&error), [DeviceResourceKind::ExternalChild]);
}

/// A stream dropped without its close has its child ended. An adb the system does not start is the
/// capture's failure at once, `adb_not_started`, also when it was to start a stream again: then the
/// report of that start is on it.
#[test]
fn s2c_11_a_dropped_stream_ends_its_child_and_an_adb_not_started_is_the_failure() {
    let (stage, mut stream) = streaming(vec![Script::giving(steady(600, 5_000, Duration::ZERO))]);
    stream.capture().expect("a frame");
    assert_eq!(stage.ended_by_runtime(0), None);
    drop(stream);
    assert_eq!(stage.ended_by_runtime(0), Some(ms(950)));

    let bounds = InputBridgeStreamBounds::runtime();
    let (_stage, mut stream) = streaming_within(bounds, vec![None]);
    let error = stream.capture().expect_err("not started");
    assert_eq!(cause(&error), Some(AcipbProblem::AdbNotStarted));
    assert_eq!(step_of(&error), Some("capture_acipb_stream_start"));
    assert!(error.backend_open_observations().is_empty());

    let brief = Script::giving(shots(&[(600, 950, 1)])).ending(1_000);
    let (stage, mut stream) = streaming_within(bounds, vec![Some(brief), None]);
    stream.capture().expect("a frame");
    stage.pass_until(1_050);
    let error = stream.capture().expect_err("not started again");
    assert_eq!(cause(&error), Some(AcipbProblem::AdbNotStarted));
    assert_reopened(
        error.backend_open_observations(),
        false,
        false,
        &["stream_reopened broken"],
    );
}

// ---- the system's threads ----

/// An output that gives what was sent into it and ends when its sender is gone; a read of it waits.
struct SentOutput {
    pieces: mpsc::Receiver<Vec<u8>>,
    rest: Cursor<Vec<u8>>,
}

impl Read for SentOutput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let count = self.rest.read(buffer)?;
            if count > 0 {
                return Ok(count);
            }
            match self.pieces.recv() {
                Ok(piece) => self.rest = Cursor::new(piece),
                Err(mpsc::RecvError) => return Ok(0),
            }
        }
    }
}

/// An adb that sent one frame and runs on until it is ended, which ends its output.
struct SendingChild {
    sender: Option<mpsc::Sender<Vec<u8>>>,
    output: Option<SentOutput>,
    ends: Arc<AtomicUsize>,
}

impl InputBridgeProcess for SendingChild {
    fn input(&mut self) -> Option<Box<dyn Write + Send>> {
        None
    }

    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        self.output
            .take()
            .map(|output| Box::new(output) as Box<dyn Read + Send>)
    }

    fn errors(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(Cursor::new(STDERR.to_vec())))
    }

    fn next_line(&mut self, _span: Duration, _limit: usize) -> InputBridgeLine {
        InputBridgeLine::Unreadable
    }

    fn ended(&mut self) -> io::Result<bool> {
        Ok(self.sender.is_none())
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }

    fn pause(&mut self, _span: Duration) -> io::Result<()> {
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.sender = None;
        self.ends.fetch_add(1, Ordering::AcqRel);
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

/// Starts such children, counting how many were ended.
#[derive(Default)]
struct Sending {
    ends: Arc<AtomicUsize>,
}

impl InputBridgeLauncher for Sending {
    fn launch(
        &self,
        _invocation: &InputBridgeInvocation,
    ) -> io::Result<Box<dyn InputBridgeProcess>> {
        let (sender, pieces) = mpsc::channel();
        sender
            .send(shot(ms(600), 1))
            .map_err(|_| io::Error::other("nobody reads"))?;
        Ok(Box::new(SendingChild {
            sender: Some(sender),
            output: Some(SentOutput {
                pieces,
                rest: Cursor::default(),
            }),
            ends: Arc::clone(&self.ends),
        }))
    }
}

/// On the system's threads and clock: the frame the reader reads reaches the capture that waits for
/// it; the close has the watch end the child, whose reader, waiting in a read until then, comes to
/// its end, and confirms both; a drop without a close ends the child before it returns. Nothing here
/// waits for a time to pass: each wait ends with what it is for.
#[test]
fn s2c_12_on_the_systems_threads_a_frame_arrives_and_the_close_and_the_drop_end_the_child() {
    let sending = Arc::new(Sending::default());
    let stream = || {
        let source = InputBridgeSource::new(ADB, serial())
            .with_launcher(Arc::clone(&sending) as Arc<dyn InputBridgeLauncher>);
        AcipbFrameStream::new(source, InputBridgeFrameFormat::Png)
    };
    let ends = || sending.ends.load(Ordering::Acquire);

    let mut closed = stream();
    assert_eq!(shade(&closed.capture().expect("a frame")), 1);
    assert_eq!(ends(), 0);
    assert_eq!(
        close(&mut closed),
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    );
    assert_eq!(ends(), 1);

    let mut dropped = stream();
    dropped.capture().expect("a frame");
    drop(dropped);
    assert_eq!(ends(), 2);
}
