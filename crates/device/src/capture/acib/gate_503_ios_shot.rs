// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #503 IOS-SHOT-RETRY (contracts/device-binding.md, "An iOS handset", "The causes"; the
// slice's work order, its tests 1 to 6): a capture whose `acib screenshot`
// child ends with its answer `screenshot_failed` asks a new child, three asks at most, 200 ms and
// then 400 ms apart on the launcher's time, and not once the capture has used more than 3 s. The
// scripted launcher keeps that time itself: a child moves it on by what it takes, a pause by its
// span, so nothing sleeps. Its children end with their answers when first looked at. The answers
// are the F-3a gate's (`answer`, `refused`). No identifier of a phone exists anywhere here: the
// key is a neutral fake.

use super::gate_479_f3a::{answer, black_picture, refused, small_picture};
use super::*;
use actingcommand_contract::outcome::Category;
use serde_json::json;
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const KEY: &str = "sha256:503000000000000000000000000000000000000000000000000000000000a503";
const SALT: &str = "neutral-installation-secret-503";
const STDERR_MARKER: &str = "NEUTRAL-STDERR-MARKER-503";

/// One scripted child: what it prints, whether it ends with status 0, and how long it takes on
/// the launcher's time.
struct Ask {
    output: Vec<u8>,
    success: bool,
    takes: Duration,
}

impl Ask {
    /// A child that gives `picture` at once.
    fn picture(picture: &[u8]) -> Self {
        Self {
            output: answer(picture),
            success: true,
            takes: Duration::ZERO,
        }
    }

    /// A child that ends with its answer `word` (and `stage`) at once.
    fn refusing(word: &str, stage: Option<&str>) -> Self {
        Self {
            output: refused(word, stage),
            success: false,
            takes: Duration::ZERO,
        }
    }
}

/// The scripted `acib` and its time: each launch takes the next ask and moves the time on by what
/// it takes; each pause is kept and moves the time on by its span.
struct Launcher {
    asks: Mutex<VecDeque<Ask>>,
    launches: AtomicUsize,
    pauses: Mutex<Vec<Duration>>,
    moved: Mutex<Duration>,
}

impl Launcher {
    fn with(asks: Vec<Ask>) -> Arc<Self> {
        Arc::new(Self {
            asks: Mutex::new(asks.into()),
            launches: AtomicUsize::new(0),
            pauses: Mutex::new(Vec::new()),
            moved: Mutex::new(Duration::ZERO),
        })
    }

    fn launches(&self) -> usize {
        self.launches.load(Ordering::Acquire)
    }

    fn pauses(&self) -> Vec<Duration> {
        self.pauses.lock().expect("pauses").clone()
    }

    fn move_on(&self, span: Duration) {
        *self.moved.lock().expect("time") += span;
    }
}

impl AcibLauncher for Launcher {
    fn launch(&self, _command: &AcibCommand) -> io::Result<Box<dyn AcibProcess>> {
        let ask = self
            .asks
            .lock()
            .expect("asks")
            .pop_front()
            .expect("an ask for every launch");
        self.launches.fetch_add(1, Ordering::AcqRel);
        self.move_on(ask.takes);
        Ok(Box::new(ScriptedChild {
            output: Some(ask.output),
            errors: Some(STDERR_MARKER.as_bytes().to_vec()),
            success: ask.success,
        }))
    }

    fn now(&self) -> Duration {
        *self.moved.lock().expect("time")
    }

    fn pause(&self, span: Duration) {
        self.pauses.lock().expect("pauses").push(span);
        self.move_on(span);
    }
}

/// A scripted child that has ended with its answer when first looked at.
struct ScriptedChild {
    output: Option<Vec<u8>>,
    errors: Option<Vec<u8>>,
    success: bool,
}

impl AcibProcess for ScriptedChild {
    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        self.output
            .take()
            .map(|bytes| Box::new(Cursor::new(bytes)) as Box<dyn Read + Send>)
    }

    fn errors(&mut self) -> Option<Box<dyn Read + Send>> {
        self.errors
            .take()
            .map(|bytes| Box::new(Cursor::new(bytes)) as Box<dyn Read + Send>)
    }

    fn ended(&mut self) -> io::Result<Option<bool>> {
        Ok(Some(self.success))
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }

    fn pause(&mut self, _span: Duration) -> io::Result<()> {
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    }
}

/// The warnings a source gave, in order.
type Warnings = Arc<Mutex<Vec<Outcome>>>;

/// The capture backend of `launcher`'s `acib` (an existing file as the program, this test
/// executable; the neutral salt; the Runtime's bounds), its warnings kept in the list returned.
fn backend(launcher: &Arc<Launcher>) -> (Box<dyn CaptureBackend>, Warnings) {
    let warnings: Warnings = Arc::default();
    let kept = Arc::clone(&warnings);
    let scripted = Arc::clone(launcher);
    let source = AcibCaptureSource::new(
        Some(std::env::current_exe().expect("the test executable")),
        AcibKeySalt::new(SALT),
    )
    .with_launcher(scripted)
    .with_warnings(Arc::new(move |warning: &Outcome| {
        kept.lock().expect("warnings").push(warning.clone());
    }));
    (open_acib_screen_capture(&source, KEY).backend, warnings)
}

#[track_caller]
fn cause(error: &DeviceError) -> IosCaptureFailure {
    error
        .ios_capture_failure()
        .unwrap_or_else(|| panic!("an iOS capture cause: {error:?}"))
}

/// The cause of a refused screenshot after `attempts` asks (`None`: one ask).
fn screenshot_failed(attempts: Option<u32>) -> IosCaptureFailure {
    IosCaptureFailure {
        problem: IosCaptureProblem::IosScreenCaptureFailed,
        acib_problem: Some(AcibProblem::ScreenshotFailed),
        acib_stage: None,
        attempts,
    }
}

/// Test 1: a first ask answered `screenshot_failed` and a second that gives the picture: the
/// frame, two children, one wait of 200 ms between them, and one warning line,
/// `capture_ios_retried` with the ask's number 2 and `acib`'s word and nothing else, naming no
/// key, no salt and nothing of the child's standard error.
#[test]
fn ios_shot_1_a_refused_ask_then_a_picture_gives_the_frame_after_one_wait_and_one_line() {
    let launcher = Launcher::with(vec![
        Ask::refusing("screenshot_failed", None),
        Ask::picture(&small_picture()),
    ]);
    let (mut backend, warnings) = backend(&launcher);
    let frame = backend.capture().expect("the second ask's frame");
    assert_eq!((frame.width, frame.height), (2, 1));
    assert_eq!(frame.pixels, [10, 20, 30, 40, 50, 60]);
    assert_eq!(launcher.launches(), 2, "two children");
    assert_eq!(launcher.pauses(), [Duration::from_millis(200)]);
    let warnings = warnings.lock().expect("warnings");
    assert_eq!(warnings.len(), 1, "one line: {warnings:?}");
    let line = &warnings[0];
    assert!(line.is(IosCaptureCode::CaptureIosRetried), "{line:?}");
    assert_eq!(line.category(), Category::Warning);
    assert_eq!(line.value("attempts"), Some(&json!(2)));
    assert_eq!(
        line.value("acib_problem"),
        Some(&json!("screenshot_failed"))
    );
    assert_eq!(line.values().len(), 2, "nothing else: {line:?}");
    let text = format!("{line} {line:?}");
    for withheld in [KEY, SALT, STDERR_MARKER] {
        assert!(!text.contains(withheld), "{text}");
    }
}

/// Test 2: three asks answered `screenshot_failed`: the capture ends in the cause it ended in
/// before (`ios_screen_capture_failed`, `acib`'s word, the same text) with `attempts` 3 beside
/// it, nothing unconfirmed; three children, waits of 200 and then 400 ms, a line per ask again.
#[test]
fn ios_shot_2_three_refused_asks_end_in_the_cause_with_attempts_3() {
    let launcher = Launcher::with(
        (0..3)
            .map(|_| Ask::refusing("screenshot_failed", None))
            .collect(),
    );
    let (mut backend, warnings) = backend(&launcher);
    let error = backend.capture().expect_err("no frame");
    assert_eq!(cause(&error), screenshot_failed(Some(3)));
    assert_eq!(
        error.message(),
        "acib screenshot gave no frame: ios_screen_capture_failed (acib: screenshot_failed)"
    );
    assert_ne!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    assert_eq!(launcher.launches(), 3, "three children");
    assert_eq!(
        launcher.pauses(),
        [Duration::from_millis(200), Duration::from_millis(400)]
    );
    let numbers = warnings
        .lock()
        .expect("warnings")
        .iter()
        .map(|line| line.value("attempts").cloned())
        .collect::<Vec<_>>();
    assert_eq!(numbers, [Some(json!(2)), Some(json!(3))]);
}

/// Test 3: a first ask answered `screenshot_failed` and a second answered the tunnel's word: the
/// capture ends in the second's cause (`ios_tunnel_failed`, `tunnel_failed`) with `attempts` 2;
/// no third child (the script holds none), one wait of 200 ms.
#[test]
fn ios_shot_3_another_word_at_the_second_ask_ends_the_capture_with_attempts_2() {
    let launcher = Launcher::with(vec![
        Ask::refusing("screenshot_failed", None),
        Ask::refusing("tunnel_failed", None),
    ]);
    let (mut backend, warnings) = backend(&launcher);
    let error = backend.capture().expect_err("no frame");
    assert_eq!(
        cause(&error),
        IosCaptureFailure {
            problem: IosCaptureProblem::IosTunnelFailed,
            acib_problem: Some(AcibProblem::TunnelFailed),
            acib_stage: None,
            attempts: Some(2),
        }
    );
    assert_eq!(launcher.launches(), 2, "no third child");
    assert_eq!(launcher.pauses(), [Duration::from_millis(200)]);
    assert_eq!(warnings.lock().expect("warnings").len(), 1);
}

/// Test 4: a first ask answered `deadline_passed` is not asked again: one child, no wait, no
/// line, and its cause is what it was before, with no `attempts`.
#[test]
fn ios_shot_4_acibs_own_deadline_is_not_asked_again() {
    let launcher = Launcher::with(vec![Ask::refusing("deadline_passed", Some("tunnel"))]);
    let (mut backend, warnings) = backend(&launcher);
    let error = backend.capture().expect_err("no frame");
    assert_eq!(
        cause(&error),
        IosCaptureFailure {
            problem: IosCaptureProblem::AcibDeadlinePassed,
            acib_problem: Some(AcibProblem::DeadlinePassed),
            acib_stage: Some(AcibStage::Tunnel),
            attempts: None,
        }
    );
    assert_eq!(launcher.launches(), 1, "one child");
    assert!(launcher.pauses().is_empty());
    assert!(warnings.lock().expect("warnings").is_empty());
}

/// Test 5: a first ask answered `screenshot_failed` once the capture has used 3.1 s is not asked
/// again: one child, no wait, no line, the cause as it was before, with no `attempts`.
#[test]
fn ios_shot_5_a_capture_past_three_seconds_does_not_ask_again() {
    let mut slow = Ask::refusing("screenshot_failed", None);
    slow.takes = Duration::from_millis(3_100);
    let launcher = Launcher::with(vec![slow]);
    let (mut backend, warnings) = backend(&launcher);
    let error = backend.capture().expect_err("no frame");
    assert_eq!(cause(&error), screenshot_failed(None));
    assert_eq!(launcher.launches(), 1, "one child");
    assert!(launcher.pauses().is_empty());
    assert!(warnings.lock().expect("warnings").is_empty());
}

/// Test 6: a first ask that gives the picture: one child, no wait, no line, and the frame as
/// before (its size, pixels, format, backend, no original, no stream, its geometry the picture's).
#[test]
fn ios_shot_6_a_first_picture_is_the_frame_as_before() {
    let launcher = Launcher::with(vec![Ask::picture(&small_picture())]);
    let (mut backend, warnings) = backend(&launcher);
    let frame = backend.capture().expect("a frame");
    assert_eq!((frame.width, frame.height), (2, 1));
    assert_eq!(frame.pixels, [10, 20, 30, 40, 50, 60]);
    assert_eq!(frame.pixel_format, PixelFormat::Rgb8);
    assert_eq!(frame.backend_name, CaptureBackendName::AcibScreenCapture);
    assert!(frame.original_png.is_none());
    assert!(frame.stream.is_none());
    let extent = CaptureExtent::new(2, 1).expect("an extent");
    assert_eq!(
        frame.geometry,
        CaptureGeometryObservation::Observed(acib_screen_geometry(extent, frame.captured_at))
    );
    assert_eq!(launcher.launches(), 1, "one child");
    assert!(launcher.pauses().is_empty());
    assert!(warnings.lock().expect("warnings").is_empty());
}

/// Workflow #479 IOS-BLACK (since 0.12.135; the coordinator's ruling 5 of 12-05): a black picture
/// takes none of the asks again. A first capture whose one ask gives an all-black picture is no
/// frame (`FrameRefusal::AllBlack`), with no wait, no line and no cause of `acib`'s; the next
/// capture on the same backend still asks three times: `screenshot_failed` twice, then the
/// picture, its frame after waits of 200 and 400 ms and two lines with `attempts` 2 and 3.
#[test]
fn ios_black_1_a_black_picture_takes_none_of_the_next_captures_asks() {
    let launcher = Launcher::with(vec![
        Ask::picture(&black_picture()),
        Ask::refusing("screenshot_failed", None),
        Ask::refusing("screenshot_failed", None),
        Ask::picture(&small_picture()),
    ]);
    let (mut backend, warnings) = backend(&launcher);
    let black = backend.capture().expect_err("a black picture is no frame");
    assert_eq!(black.frame_refused(), Some(FrameRefusal::AllBlack));
    assert_eq!(black.ios_capture_failure(), None, "no cause of acib's");
    assert_eq!(launcher.launches(), 1, "one child");
    assert!(launcher.pauses().is_empty(), "no wait");
    assert!(warnings.lock().expect("warnings").is_empty(), "no line");
    let frame = backend.capture().expect("the third ask's frame");
    assert_eq!(frame.pixels, [10, 20, 30, 40, 50, 60]);
    assert_eq!(
        launcher.launches(),
        4,
        "three children for the second capture"
    );
    assert_eq!(
        launcher.pauses(),
        [Duration::from_millis(200), Duration::from_millis(400)]
    );
    let numbers = warnings
        .lock()
        .expect("warnings")
        .iter()
        .map(|line| line.value("attempts").cloned())
        .collect::<Vec<_>>();
    assert_eq!(numbers, [Some(json!(2)), Some(json!(3))]);
}
