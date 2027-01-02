// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-RUN (contracts/device-binding.md, "An iOS handset", "The orientation before an
// input" and "The input"; the coordinator's work order rd-1123/brief-479-ios-input.md; since 0.12.196
// the read before an input is `acib orientation`, not `acib front`): `acib` is scripted as
// a child behind the launcher, as the gates of the capture and of the application commands script
// it; the scripted child's time is its own (`pause` adds to `elapsed`, and a child ends by itself
// once its own time reaches its end), so no clock is read here. The coordinator's fixed rules each
// have their test: `acib`'s own deadline below the Runtime's wait and no touching child ended
// before that wait (t2); a child that is gone leaves the input's result unknown and every later
// coordinate input refused until the application was stopped and launched again, a release not
// enough (t3, t4); no key, no text and no command but the touch's own (t5). The key is a neutral
// fake; no identifier of a phone exists anywhere here.

use super::*;
use crate::{
    AcibKeySalt, AcibProbePart, AcibProcess, DeviceResourceCloseOutcome, DeviceResourceClosePhase,
    DeviceResourceKind, DeviceResourceQuiescence, DragWithPauseAndBrakeAction, InputCheckPhase,
    InputCheckStop, InputOperationCheck, IosCable, IosFront, IosFrontMismatch, IosFrontProblem,
    IosFrontUnknown, IosScreenStream, PathDragAction, observe_acib_application_front,
    observe_acib_cable, observe_acib_front, observe_acib_orientation, observe_acib_screen_stream,
    prepare_drag_with_pause_and_brake, prepare_path_drag,
};
use actingcommand_contract::outcome::Category;
use serde_json::json;
use std::collections::VecDeque;
use std::io::{self, Cursor, Read};
use std::sync::atomic::{AtomicUsize, Ordering};

const KEY: &str = "sha256:479105a10000000000000000000000000000000000000000000000000000105a";
const SALT: &str = "neutral-installation-secret-ios-run";
/// What every scripted child writes on its standard error, which nothing may carry on.
const STDERR_MARKER: &str = "NEUTRAL-STDERR-IOS-RUN";
const BUNDLE: &str = "com.example.neutral";
const LANDSCAPE: (u32, u32) = (1334, 750);
const PORTRAIT: (u32, u32) = (750, 1334);

/// The commands a touch, its open and the read before it ever start: none of them presses a button,
/// types or turns the phone, and none asks what is in front.
const TOUCH_VERBS: [&str; 7] = [
    "hid-probe",
    "orientation",
    "tap",
    "long-tap",
    "swipe",
    "drag",
    "release",
];

/// One scripted `acib`: what it prints, when (in its own time) it ends by itself and with what
/// status (`None`: it never does), whether its end can be confirmed, and (fix round 2) whether no
/// look can read its state. Workflow #479 IOS-INPUT: or a child the system does not start at all.
struct Script {
    output: Vec<u8>,
    ends: Option<(Duration, bool)>,
    end_confirmed: bool,
    state_unreadable: bool,
    not_started: bool,
}

impl Script {
    fn answering(line: &str, success: bool) -> Self {
        Self::ending_at(line, success, Duration::ZERO)
    }

    fn ending_at(line: &str, success: bool, at: Duration) -> Self {
        Self {
            output: format!("{line}\n").into_bytes(),
            ends: Some((at, success)),
            end_confirmed: true,
            state_unreadable: false,
            not_started: false,
        }
    }

    /// A child that is gone: it ended otherwise than with its answer, and printed nothing.
    fn gone() -> Self {
        Self {
            output: Vec::new(),
            ends: Some((Duration::from_millis(400), false)),
            end_confirmed: true,
            state_unreadable: false,
            not_started: false,
        }
    }

    fn hanging(end_confirmed: bool) -> Self {
        Self {
            output: Vec::new(),
            ends: None,
            end_confirmed,
            state_unreadable: false,
            not_started: false,
        }
    }

    /// Fix round 2: a child whose state no look can read, until the Runtime ends it.
    fn unreadable() -> Self {
        Self {
            output: Vec::new(),
            ends: None,
            end_confirmed: true,
            state_unreadable: true,
            not_started: false,
        }
    }

    /// Workflow #479 IOS-INPUT: a child the system does not start: its launch fails.
    fn not_started() -> Self {
        Self {
            output: Vec::new(),
            ends: None,
            end_confirmed: true,
            state_unreadable: false,
            not_started: true,
        }
    }
}

#[derive(Default)]
struct ScriptedLauncher {
    scripts: Mutex<VecDeque<Script>>,
    arguments: Mutex<Vec<Vec<String>>>,
    debugs: Mutex<Vec<String>>,
    salts: Mutex<Vec<String>>,
    /// The own time of each child the Runtime ended, when it ended it.
    ended_at: Mutex<Vec<Duration>>,
    launches: AtomicUsize,
    /// Workflow #479 IOS-INPUT: the launcher's time, moved on by every wait of the Runtime for a
    /// child (the child's own time) and by every pause between two asks, kept in `pauses`; nothing
    /// sleeps and no clock is read.
    moved: Mutex<Duration>,
    pauses: Mutex<Vec<Duration>>,
    /// Workflow #479 IOS-INPUT fix round 1: answers kept apart by the command's verb, each verb's
    /// in turn ([`Self::by_verb`]); a launch of a verb with none left takes `scripts`.
    by_verb: Mutex<Vec<(&'static str, VecDeque<Script>)>>,
}

impl ScriptedLauncher {
    fn with(scripts: Vec<Script>) -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(scripts.into()),
            ..Self::default()
        })
    }

    /// Workflow #479 IOS-INPUT fix round 1: a launcher that answers each verb's children from that
    /// verb's own answers, in turn.
    fn by_verb(answers: Vec<(&'static str, Vec<Script>)>) -> Arc<Self> {
        Arc::new(Self {
            by_verb: Mutex::new(
                answers
                    .into_iter()
                    .map(|(verb, scripts)| (verb, scripts.into()))
                    .collect(),
            ),
            ..Self::default()
        })
    }

    fn arguments(&self) -> Vec<Vec<String>> {
        self.arguments.lock().expect("arguments").clone()
    }

    fn verbs(&self) -> Vec<String> {
        self.arguments()
            .iter()
            .map(|arguments| arguments.first().cloned().unwrap_or_default())
            .collect()
    }

    fn ended_at(&self) -> Vec<Duration> {
        self.ended_at.lock().expect("ends").clone()
    }

    fn pauses(&self) -> Vec<Duration> {
        self.pauses.lock().expect("pauses").clone()
    }

    fn move_on(&self, span: Duration) {
        *self.moved.lock().expect("time") += span;
    }
}

struct Shared(Arc<ScriptedLauncher>);

impl AcibLauncher for Shared {
    fn launch(&self, command: &AcibCommand) -> io::Result<Box<dyn AcibProcess>> {
        self.0.launches.fetch_add(1, Ordering::AcqRel);
        self.0
            .arguments
            .lock()
            .expect("arguments")
            .push(command.arguments.clone());
        self.0
            .debugs
            .lock()
            .expect("debugs")
            .push(format!("{command:?}"));
        self.0.salts.lock().expect("salts").extend(
            command
                .environment
                .iter()
                .map(|(_, salt)| salt.expose().to_owned()),
        );
        let verb = command.arguments.first().map(String::as_str);
        let own = self
            .0
            .by_verb
            .lock()
            .expect("verbs")
            .iter_mut()
            .find(|answers| Some(answers.0) == verb)
            .and_then(|answers| answers.1.pop_front());
        let script = own.unwrap_or_else(|| {
            self.0
                .scripts
                .lock()
                .expect("scripts")
                .pop_front()
                .expect("a script for every launch")
        });
        if script.not_started {
            return Err(io::Error::other("neutral launch refusal"));
        }
        Ok(Box::new(Scripted {
            script,
            ended_by_runtime: false,
            waited: Duration::ZERO,
            launcher: Arc::clone(&self.0),
        }))
    }

    fn now(&self) -> Duration {
        *self.0.moved.lock().expect("time")
    }

    fn pause(&self, span: Duration) {
        self.0.pauses.lock().expect("pauses").push(span);
        self.0.move_on(span);
    }
}

struct Scripted {
    script: Script,
    ended_by_runtime: bool,
    waited: Duration,
    launcher: Arc<ScriptedLauncher>,
}

impl AcibProcess for Scripted {
    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        let output = std::mem::take(&mut self.script.output);
        Some(Box::new(Cursor::new(output)))
    }

    fn errors(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(Cursor::new(STDERR_MARKER.as_bytes().to_vec())))
    }

    fn ended(&mut self) -> io::Result<Option<bool>> {
        if self.ended_by_runtime {
            return Ok(Some(false));
        }
        if self.script.state_unreadable {
            return Err(io::Error::other("neutral state read failure"));
        }
        Ok(self
            .script
            .ends
            .filter(|(at, _)| self.waited >= *at)
            .map(|(_, success)| success))
    }

    fn elapsed(&self) -> Duration {
        self.waited
    }

    fn pause(&mut self, span: Duration) -> io::Result<()> {
        self.waited += span;
        self.launcher.move_on(span);
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.launcher
            .ended_at
            .lock()
            .expect("ends")
            .push(self.waited);
        if self.script.end_confirmed {
            self.ended_by_runtime = true;
            return Ok(DeviceResourceCloseOutcome::confirmed(1));
        }
        Err(
            DeviceError::fatal("scripted acib child did not exit").with_resource_close_cause(
                DeviceResourceKind::ExternalChild,
                DeviceResourceClosePhase::Deadline,
                "acib",
                None,
                None,
                DeviceResourceQuiescence::Unconfirmed,
                1,
            ),
        )
    }
}

fn source(launcher: &Arc<ScriptedLauncher>) -> AcibCaptureSource {
    AcibCaptureSource::new(
        Some(std::env::current_exe().expect("the test executable")),
        AcibKeySalt::new(SALT),
    )
    .with_launcher(Arc::new(Shared(Arc::clone(launcher))))
}

fn backend(launcher: &Arc<ScriptedLauncher>, touch: &Arc<AcibTouchState>) -> AcibInputBackend {
    AcibInputBackend {
        source: source(launcher),
        device_key: KEY.to_owned(),
        touch: Arc::clone(touch),
        bounds: TouchBounds::runtime(),
    }
}

/// Workflow #479 IOS-INPUT: the warnings a source gave, in order.
type Warnings = Arc<Mutex<Vec<Outcome>>>;

/// Workflow #479 IOS-INPUT: [`source`], its warnings kept in the list returned.
fn warning_source(launcher: &Arc<ScriptedLauncher>) -> (AcibCaptureSource, Warnings) {
    let warnings: Warnings = Arc::default();
    let kept = Arc::clone(&warnings);
    let source = source(launcher).with_warnings(Arc::new(move |warning: &Outcome| {
        kept.lock().expect("warnings").push(warning.clone());
    }));
    (source, warnings)
}

/// Workflow #479 IOS-INPUT: [`backend`] on [`warning_source`], with its warnings.
fn warning_backend(
    launcher: &Arc<ScriptedLauncher>,
    touch: &Arc<AcibTouchState>,
) -> (AcibInputBackend, Warnings) {
    let (source, warnings) = warning_source(launcher);
    let input = AcibInputBackend {
        source,
        device_key: KEY.to_owned(),
        touch: Arc::clone(touch),
        bounds: TouchBounds::runtime(),
    };
    (input, warnings)
}

/// A scheduler-shaped step witness, test-only like the device crate's other gates' own.
#[cfg(test)]
fn witness() -> FencedWrite {
    let issuer = actingcommand_contract::IdentifierIssuer::new().expect("ids");
    actingcommand_contract::issue_fenced_write(
        actingcommand_contract::LeaseToken::new(
            *issuer.mint_owner_epoch().expect("epoch").transport(),
            *issuer.mint_lease_id().expect("lease").transport(),
            *issuer.mint_instance_id().expect("instance").transport(),
            *issuer.mint_holder_id().expect("holder").transport(),
            100,
        )
        .expect("test step token"),
        1,
        std::num::NonZeroU64::new(1).expect("step"),
        actingcommand_contract::FencedWritePurpose::Business,
    )
}

/// `acib front`'s answer `in_front`, the interface in `orientation`.
fn in_front(orientation: &str) -> Script {
    Script::answering(
        &format!(
            "{{\"command\":\"front\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"expect\":\"landscape\",\"process\":{{\"installed\":true,\"running\":true,\"pids\":[412],\"extension_pids\":[],\"located\":180,\"application_located\":\"directly_inside\"}},\"app_state\":{{\"via\":\"notifications\",\"state\":\"Running\",\"pid\":412,\"ms\":3,\"by\":[\"pid\",\"path\"],\"received\":181,\"turned_off\":true}},\"interface\":{{\"via\":\"springboard\",\"orientation\":\"{orientation}\"}},\"front\":\"in_front\"}}"
        ),
        true,
    )
}

/// A gesture's answer: pressed and lifted, status 0.
fn touched() -> Script {
    Script::answering(
        "{\"command\":\"tap\",\"device\":3,\"frame\":{\"width\":1334,\"height\":750},\"orientation\":\"landscape_right\",\"points\":[{\"x\":26258,\"y\":60303}],\"planned_ms\":50,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":1,\"ended\":\"completed\",\"released\":true},\"stream\":{\"start_sent\":true,\"audio_started\":true,\"video_started\":true,\"stopped\":true,\"audio_datagrams\":12,\"video_datagrams\":40}}",
        true,
    )
}

/// `acib release`'s answer: the clearing sent and the stream stopped.
fn released() -> Script {
    Script::answering(
        "{\"command\":\"release\",\"device\":3,\"cleared\":true,\"stream\":{\"start_sent\":true,\"audio_started\":true,\"video_started\":true,\"stopped\":true,\"audio_datagrams\":3,\"video_datagrams\":4}}",
        true,
    )
}

/// Since 0.12.196: `acib orientation --via springboard`'s answer, the interface in `orientation`.
fn turned(orientation: &str) -> Script {
    Script::answering(
        &format!(
            "{{\"command\":\"orientation\",\"device\":3,\"candidates\":[{{\"via\":\"springboard\",\"orientation\":\"{orientation}\"}}]}}"
        ),
        true,
    )
}

/// The host's read before a coordinate input on a frame of `frame`, through `launcher`.
fn orientation_of(
    launcher: &Arc<ScriptedLauncher>,
    touch: &AcibTouchState,
    frame: (u32, u32),
) -> DeviceResult<IosFrameOrientation> {
    observe_acib_orientation(&source(launcher), KEY, frame, touch, false)
}

/// What is in front, asked for a frame of `frame`, through `launcher`.
fn front_of(
    launcher: &Arc<ScriptedLauncher>,
    touch: &AcibTouchState,
    frame: (u32, u32),
) -> DeviceResult<IosFront> {
    observe_acib_front(&source(launcher), KEY, BUNDLE, frame, touch)
}

/// The value of `flag` in `arguments`.
fn value_of<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
    arguments
        .windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
}

fn problem_of(error: &DeviceError) -> IosInputProblem {
    error
        .ios_input_failure()
        .expect("an iOS input failure")
        .problem
}

/// Each gesture is one child on the frame and the orientation read right before it: one
/// `orientation --via springboard --timeout-ms 8000`, that one reader and no application named, then
/// `tap`, `long-tap`, `swipe` and `drag` with
/// `--frame 1334x750 --orientation landscape_right`, the handset's key and the gesture's own
/// flags; the drag of a path drag passes its points with its corner hold at each inner point, the
/// drag with a pause and a brake its three points; each `--timeout-ms` is `acib`'s own deadline for
/// the gesture, below the Runtime's wait; the salt is in each child's environment alone, never an
/// argument or a `Debug`.
#[test]
fn ios_run_t1_each_gesture_is_one_child_on_the_frame_and_orientation_its_gate_read() {
    let launcher = ScriptedLauncher::with(vec![
        turned("landscape_right"),
        touched(),
        turned("landscape_right"),
        touched(),
        turned("landscape_right"),
        touched(),
        turned("landscape_right"),
        touched(),
        turned("landscape_right"),
        touched(),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let witness = witness();
    let path = prepare_path_drag(PathDragAction {
        points: vec![(100, 100), (400, 120), (150, 380)],
        segment_duration_ms: vec![300, 250],
        corner_hold_ms: 120,
    })
    .expect("a path drag");
    let braked = prepare_drag_with_pause_and_brake(DragWithPauseAndBrakeAction {
        points: [(1000, 360), (200, 360), (200, 260)],
        drag_duration_ms: 400,
        pause_ms: 150,
        brake_duration_ms: 200,
    })
    .expect("a drag with a pause and a brake");
    for (index, verb) in ["tap", "long-tap", "swipe", "drag", "drag"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read"),
            IosFrameOrientation::Fits(IosOrientation::LandscapeRight)
        );
        let done = match index {
            0 => input.tap(&witness, 10, 20),
            1 => input.long_tap(&witness, 10, 20, 1500),
            2 => input.swipe(&witness, 10, 20, 300, 400, 300),
            3 => input.segmented_swipe_prepared(&witness, &path),
            _ => input.segmented_swipe_prepared(&witness, &braked),
        };
        done.unwrap_or_else(|error| panic!("{verb}: {error:?}"));
    }
    let arguments = launcher.arguments();
    assert_eq!(arguments.len(), 10, "{arguments:?}");
    for pair in arguments.chunks(2) {
        assert_eq!(
            pair[0],
            [
                "orientation",
                "--device-key",
                KEY,
                "--key-salt-env",
                ACIB_KEY_SALT_VARIABLE,
                "--via",
                "springboard",
                "--timeout-ms",
                "8000",
            ]
        );
        assert_eq!(value_of(&pair[1], "--frame"), Some("1334x750"));
        assert_eq!(value_of(&pair[1], "--orientation"), Some("landscape_right"));
        for command in pair {
            assert_eq!(value_of(command, "--device-key"), Some(KEY));
            assert_eq!(
                value_of(command, "--key-salt-env"),
                Some(ACIB_KEY_SALT_VARIABLE)
            );
            assert!(command.iter().all(|argument| !argument.contains(SALT)));
        }
    }
    let gesture_commands = arguments.iter().skip(1).step_by(2).collect::<Vec<_>>();
    assert_eq!(
        gesture_commands
            .iter()
            .map(|command| command[0].as_str())
            .collect::<Vec<_>>(),
        ["tap", "long-tap", "swipe", "drag", "drag"]
    );
    assert_eq!(value_of(gesture_commands[0], "--at"), Some("10,20"));
    assert_eq!(value_of(gesture_commands[1], "--hold-ms"), Some("1500"));
    assert_eq!(value_of(gesture_commands[2], "--from"), Some("10,20"));
    assert_eq!(value_of(gesture_commands[2], "--to"), Some("300,400"));
    assert_eq!(value_of(gesture_commands[2], "--duration-ms"), Some("300"));
    assert_eq!(
        value_of(gesture_commands[3], "--points"),
        Some("100,100;400,120;150,380")
    );
    assert_eq!(
        value_of(gesture_commands[3], "--segment-ms"),
        Some("300,250")
    );
    assert_eq!(value_of(gesture_commands[3], "--pauses-ms"), Some("120,0"));
    assert_eq!(
        value_of(gesture_commands[4], "--points"),
        Some("1000,360;200,360;200,260")
    );
    assert_eq!(
        value_of(gesture_commands[4], "--segment-ms"),
        Some("400,200")
    );
    assert_eq!(value_of(gesture_commands[4], "--pauses-ms"), Some("150,0"));
    for (command, planned_ms) in gesture_commands.iter().zip([50_u64, 1500, 300, 670, 750]) {
        let deadline = value_of(command, "--timeout-ms")
            .and_then(|value| value.parse::<u64>().ok())
            .expect("acib's own deadline");
        assert_eq!(deadline, acib_touch_deadline_ms(planned_ms), "{command:?}");
        assert!(deadline < acib_touch_wait_ms(planned_ms), "{command:?}");
        assert!(
            deadline >= planned_ms + ACIB_TOUCH_RESERVE_MS,
            "{command:?}"
        );
    }
    assert!(
        launcher
            .salts
            .lock()
            .expect("salts")
            .iter()
            .all(|salt| salt == SALT)
    );
    for debug in launcher.debugs.lock().expect("debugs").iter() {
        assert!(!debug.contains(SALT), "{debug}");
    }
    assert!(launcher.ended_at().is_empty(), "no child was ended");
    assert!(!touch.press_unsettled());
}

/// The Runtime never ends a touching child before its wait: a long tap whose child ends by itself
/// just before the wait, past its own deadline, is never ended and is done; one whose child never
/// ends is ended once, only when its own time reached the wait, which is past `acib`'s own
/// deadline: the input fails `acib_no_answer_in_time`, its result unknown, and the press is
/// unsettled. Fix round 2: one `acib release` follows it, which ends by itself.
#[test]
fn ios_run_t2_the_runtime_never_ends_a_touching_child_before_its_wait() {
    let hold_ms = 5_000;
    let wait = Duration::from_millis(acib_touch_wait_ms(hold_ms));
    let deadline = Duration::from_millis(acib_touch_deadline_ms(hold_ms));
    assert!(deadline < wait);
    let late = wait - Duration::from_millis(100);
    let launcher = ScriptedLauncher::with(vec![
        turned("landscape_left"),
        Script::ending_at(
            "{\"command\":\"long-tap\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":1,\"ended\":\"completed\",\"released\":true}}",
            true,
            late,
        ),
        turned("landscape_left"),
        Script::hanging(true),
        released(),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let witness = witness();

    orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read");
    input
        .long_tap(&witness, 30, 40, hold_ms)
        .expect("a child that ends by itself before the wait is waited for");
    assert!(launcher.ended_at().is_empty(), "it was never ended");

    orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read");
    let error = input
        .long_tap(&witness, 30, 40, hold_ms)
        .expect_err("a child past its wait");
    assert_eq!(problem_of(&error), IosInputProblem::AcibNoAnswerInTime);
    assert_ne!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed),
        "its end is confirmed"
    );
    let ended_at = launcher.ended_at();
    assert_eq!(ended_at.len(), 1, "ended once");
    assert!(
        ended_at[0] >= wait,
        "{ended_at:?} ended before the wait {wait:?}"
    );
    assert!(ended_at[0] > deadline);
    assert!(
        touch.press_unsettled(),
        "its press is not known to have ended"
    );
    assert_eq!(
        launcher.verbs(),
        [
            "orientation",
            "long-tap",
            "orientation",
            "long-tap",
            "release"
        ],
        "one release follows the child the Runtime ended"
    );
    assert_eq!(
        error.ios_input_release_failure(),
        None,
        "the release was done"
    );
}

/// A child that is gone (it ended otherwise than with its answer and printed nothing) fails the
/// input `acib_answer_incomplete`, its result unknown, and leaves the press unsettled; fix round
/// 2: one `acib release` follows it at once and settles nothing. Then the gate asks nothing
/// (`PressUnsettled`) and a tap is refused `ios_press_unsettled`, no child started; a release runs
/// and lifts nothing of that state; a launch alone does not either; a stop and then a launch do,
/// and the next tap is one child again.
#[test]
fn ios_run_t3_a_child_that_is_gone_refuses_every_coordinate_input_until_a_restart() {
    let launcher = ScriptedLauncher::with(vec![
        turned("landscape_right"),
        Script::gone(),
        released(),
        released(),
        turned("landscape_right"),
        touched(),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let witness = witness();

    orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read");
    let error = input.tap(&witness, 10, 20).expect_err("the child is gone");
    assert_eq!(problem_of(&error), IosInputProblem::AcibAnswerIncomplete);
    assert_eq!(
        error.ios_input_release_failure(),
        None,
        "the release was done"
    );
    assert!(touch.press_unsettled(), "the release settles nothing");
    assert_eq!(launcher.verbs(), ["orientation", "tap", "release"]);

    let launched = launcher.launches.load(Ordering::Acquire);
    assert_eq!(
        orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate"),
        IosFrameOrientation::PressUnsettled
    );
    let refused = input.tap(&witness, 10, 20).expect_err("refused");
    assert_eq!(problem_of(&refused), IosInputProblem::IosPressUnsettled);
    assert_eq!(
        launcher.launches.load(Ordering::Acquire),
        launched,
        "neither the gate nor the tap started a child"
    );

    input.reset(&witness).expect("the release runs");
    assert!(
        touch.press_unsettled(),
        "a release does not settle the press"
    );
    touch.application_launched();
    assert!(touch.press_unsettled(), "a launch alone does not settle it");
    touch.application_stopped();
    assert!(touch.press_unsettled(), "a stop alone does not settle it");
    touch.application_launched();
    assert!(
        !touch.press_unsettled(),
        "a stop, then a launch, settles it"
    );

    orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read");
    input.tap(&witness, 10, 20).expect("the next tap");
    assert_eq!(
        launcher.verbs(),
        [
            "orientation",
            "tap",
            "release",
            "release",
            "orientation",
            "tap"
        ]
    );
}

/// An answer settles the press only when it says nothing was pressed or the press was lifted:
/// `release_failed` (pressed, not lifted) leaves it unsettled (`ios_release_failed`); a refusal of
/// the display service before any gesture (`service_unreachable`, no `gesture`) and a cut gesture
/// whose lift was sent (`gesture_deadline_reached`, released) settle it, each with its cause; a
/// child that cannot be ended is `acib_not_ended`, its resources unconfirmed. Fix round 2: an
/// `acib release` follows the unsettled `release_failed` alone, none the two settled gestures nor
/// the child that may still run. Workflow #479 IOS-INPUT (the coordinator's rulings of 12-05): the
/// refusal before any gesture pressed nothing, so its tap is asked three times, each answered the
/// same, and ends with that cause as before; every other input here is one child. Fix round 1
/// (ruling 6): each ask again follows one more read of the orientation that answers the same.
#[test]
fn ios_run_t4_only_an_answer_that_says_the_press_was_lifted_settles_it() {
    let refused_by_the_phone = || {
        Script::answering(
            "{\"command\":\"tap\",\"device\":3,\"problem\":\"service_unreachable\",\"error_kind\":\"neutral\"}",
            false,
        )
    };
    let launcher = ScriptedLauncher::with(vec![
        turned("portrait"),
        refused_by_the_phone(),
        turned("portrait"),
        refused_by_the_phone(),
        turned("portrait"),
        refused_by_the_phone(),
        turned("portrait"),
        Script::answering(
            "{\"command\":\"swipe\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":3,\"ended\":\"deadline_reached\",\"released\":true},\"problem\":\"gesture_deadline_reached\"}",
            false,
        ),
        turned("portrait"),
        Script::answering(
            "{\"command\":\"tap\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":1,\"ended\":\"completed\",\"released\":false},\"problem\":\"release_failed\"}",
            false,
        ),
        released(),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let witness = witness();

    orientation_of(&launcher, &touch, PORTRAIT).expect("the gate's read");
    let refused = input
        .tap(&witness, 10, 20)
        .expect_err("refused by the phone");
    let failure = refused.ios_input_failure().expect("its failure");
    assert_eq!(failure.problem, IosInputProblem::IosTouchServiceFailed);
    assert_eq!(failure.acib_problem, Some(AcibProblem::ServiceUnreachable));
    assert!(!touch.press_unsettled());

    orientation_of(&launcher, &touch, PORTRAIT).expect("the gate's read");
    let cut = input
        .swipe(&witness, 10, 20, 10, 900, 300)
        .expect_err("cut by its deadline");
    assert_eq!(problem_of(&cut), IosInputProblem::IosGestureCut);
    assert!(!touch.press_unsettled(), "its lift was sent");

    orientation_of(&launcher, &touch, PORTRAIT).expect("the gate's read");
    let held = input.tap(&witness, 10, 20).expect_err("not lifted");
    assert_eq!(problem_of(&held), IosInputProblem::IosReleaseFailed);
    assert!(
        touch.press_unsettled(),
        "the phone may still hold the press"
    );
    assert_eq!(
        launcher.verbs(),
        [
            "orientation",
            "tap",
            "orientation",
            "tap",
            "orientation",
            "tap",
            "orientation",
            "swipe",
            "orientation",
            "tap",
            "release"
        ],
        "the refusal asked three times; a release follows the unsettled press alone"
    );
    assert_eq!(
        launcher.pauses(),
        [Duration::from_millis(200), Duration::from_millis(400)],
        "the waits between the refusal's asks alone"
    );

    let stuck = ScriptedLauncher::with(vec![turned("portrait"), Script::hanging(false)]);
    let stuck_touch = Arc::new(AcibTouchState::new());
    let mut stuck_input = backend(&stuck, &stuck_touch);
    orientation_of(&stuck, &stuck_touch, PORTRAIT).expect("the gate's read");
    let error = stuck_input
        .tap(&witness, 10, 20)
        .expect_err("a child that cannot be ended");
    assert_eq!(problem_of(&error), IosInputProblem::AcibNotEnded);
    assert_eq!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    assert!(stuck_touch.press_unsettled());
    assert_eq!(
        stuck.verbs(),
        ["orientation", "tap"],
        "no release while the child may still run"
    );
}

/// No key, no text and nothing outside the frame the gate read: a key and a text are refused as
/// inputs this backend does not perform, a tap with no reading of its frame `ios_front_unread`, a
/// point outside the frame `ios_point_outside_frame` and a drag longer than `acib` takes
/// `ios_gesture_too_long`, each before any child; and every command a touch, its open and its gate
/// started in this file's tests is one of the touch's own verbs.
#[test]
fn ios_run_t5_no_key_no_text_and_no_command_but_the_touchs_own() {
    let launcher =
        ScriptedLauncher::with(vec![turned("landscape_right"), turned("landscape_right")]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let witness = witness();

    let key = input.key(&witness, "back").expect_err("no key");
    assert!(key.input_unsupported());
    let text = input.text(&witness, "neutral").expect_err("no text");
    assert!(text.input_unsupported());
    let unread = input.tap(&witness, 10, 20).expect_err("no reading");
    assert_eq!(problem_of(&unread), IosInputProblem::IosFrontUnread);
    orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read");
    let outside = input
        .tap(&witness, 1334, 20)
        .expect_err("outside the frame");
    assert_eq!(problem_of(&outside), IosInputProblem::IosPointOutsideFrame);
    orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read");
    let long = prepare_path_drag(PathDragAction {
        points: vec![(10, 10), (20, 20), (30, 30)],
        segment_duration_ms: vec![40_000, 40_000],
        corner_hold_ms: 0,
    })
    .expect("a long path drag");
    let too_long = input
        .segmented_swipe_prepared(&witness, &long)
        .expect_err("longer than acib takes");
    assert_eq!(problem_of(&too_long), IosInputProblem::IosGestureTooLong);
    assert_eq!(
        launcher.verbs(),
        ["orientation", "orientation"],
        "no gesture child"
    );
    assert!(!touch.press_unsettled());
    for verb in launcher.verbs() {
        assert!(TOUCH_VERBS.contains(&verb.as_str()), "{verb}");
    }
}

/// `acib front`'s words for a frame are answered each as it is: `in_front` portrait on a portrait
/// frame (`--expect portrait`);
/// `not_in_front` with `suspended`; `unknown` with `state_not_heard`; a refusal of the whole
/// command, `not_paired`, with `acib`'s word beside its cause; `in_front` upside down,
/// `ios_orientation_unsupported`; `in_front` of the other shape, unreadable; a child that cannot be
/// ended, an error whose resources are unconfirmed. Since 0.12.196 no answer leaves a reading: no
/// input asks what is in front.
#[test]
fn ios_run_t6_each_word_of_acib_front_is_answered_and_leaves_no_reading() {
    let launcher = ScriptedLauncher::with(vec![
        in_front("portrait"),
        Script::answering(
            "{\"command\":\"front\",\"device\":3,\"front\":\"not_in_front\",\"mismatch\":\"suspended\"}",
            true,
        ),
        Script::answering(
            "{\"command\":\"front\",\"device\":3,\"front\":\"unknown\",\"problem\":\"state_not_heard\"}",
            false,
        ),
        Script::answering(
            "{\"command\":\"front\",\"device\":3,\"problem\":\"not_paired\"}",
            false,
        ),
        in_front("portrait_upside_down"),
        in_front("landscape_right"),
        Script::hanging(false),
    ]);
    let touch = AcibTouchState::new();

    assert_eq!(
        front_of(&launcher, &touch, PORTRAIT).expect("in front"),
        IosFront::InFront(IosOrientation::Portrait)
    );
    assert!(touch.take_reading().is_none(), "in_front leaves none");
    assert_eq!(
        front_of(&launcher, &touch, PORTRAIT).expect("not in front"),
        IosFront::NotInFront(IosFrontMismatch::IosSuspended)
    );
    assert_eq!(
        front_of(&launcher, &touch, PORTRAIT).expect("unknown"),
        IosFront::Unknown(IosFrontUnknown::of(IosFrontProblem::IosStateUnheard))
    );
    assert_eq!(
        front_of(&launcher, &touch, PORTRAIT).expect("refused"),
        IosFront::Unknown(IosFrontUnknown {
            problem: IosFrontProblem::IosNotPaired,
            acib_problem: Some(AcibProblem::NotPaired),
        })
    );
    assert_eq!(
        front_of(&launcher, &touch, PORTRAIT).expect("upside down"),
        IosFront::Unknown(IosFrontUnknown::of(
            IosFrontProblem::IosOrientationUnsupported
        ))
    );
    assert_eq!(
        front_of(&launcher, &touch, PORTRAIT).expect("the other shape"),
        IosFront::Unknown(IosFrontUnknown::of(IosFrontProblem::AcibAnswerUnreadable))
    );
    assert!(touch.take_reading().is_none(), "nor does another answer");
    let error = front_of(&launcher, &touch, PORTRAIT).expect_err("a child not ended");
    assert_eq!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    for arguments in launcher.arguments() {
        assert_eq!(value_of(&arguments, "--expect"), Some("portrait"));
        assert_eq!(value_of(&arguments, "--bundle"), Some(BUNDLE));
    }
}

/// Since 0.12.196: `acib orientation`'s answer whose one reader could not read the orientation.
fn orientation_failed() -> Script {
    Script::answering(
        "{\"command\":\"orientation\",\"device\":3,\"candidates\":[{\"via\":\"springboard\",\"problem\":\"orientation_failed\",\"error\":\"unexpected response from device: missing interfaceOrientation in response\"}]}",
        false,
    )
}

/// Since 0.12.196 (the owner's decision of 12-24; the coordinator's rulings of 12-25 on the
/// foreground gate, ruling 2): the read before an input answers whether the interface is turned as
/// the input's frame. Of the frame's shape it is the input's (each of the three `acib`'s touch
/// takes) and leaves its reading once; of the other shape, either way round and upside down for a
/// landscape frame, the frame is stale. It is not read, with why: `unknown`, `orientation_failed`,
/// the reader's `service_unreachable` and a refusal of the whole command, `not_paired`, each with
/// `acib`'s word where it is one of the device's; upside down for a portrait frame, which the touch
/// does not take; another reader's answer, no reader's, and an `acib front`'s are unreadable; a child
/// that ended without its answer, by the status alone too; no `acib` at all. None of those leaves a
/// reading. A child that cannot be ended is an error whose resources are unconfirmed, and a press not
/// known to have ended asks nothing.
#[test]
fn ios_front_gate_t1_the_orientation_is_the_frames_or_the_frame_is_stale_or_it_is_unread() {
    let one = |answer: &str| {
        format!("{{\"command\":\"orientation\",\"device\":3,\"candidates\":[{answer}]}}")
    };
    let unread = |problem| IosFrameOrientation::Unread(IosFrontUnknown::of(problem));
    let worded = |problem, word| {
        IosFrameOrientation::Unread(IosFrontUnknown {
            problem,
            acib_problem: Some(word),
        })
    };
    let cases = [
        (
            LANDSCAPE,
            turned("landscape_right"),
            IosFrameOrientation::Fits(IosOrientation::LandscapeRight),
        ),
        (
            LANDSCAPE,
            turned("landscape_left"),
            IosFrameOrientation::Fits(IosOrientation::LandscapeLeft),
        ),
        (
            PORTRAIT,
            turned("portrait"),
            IosFrameOrientation::Fits(IosOrientation::Portrait),
        ),
        (LANDSCAPE, turned("portrait"), IosFrameOrientation::Differs),
        (
            LANDSCAPE,
            turned("portrait_upside_down"),
            IosFrameOrientation::Differs,
        ),
        (
            PORTRAIT,
            turned("landscape_right"),
            IosFrameOrientation::Differs,
        ),
        (
            PORTRAIT,
            turned("landscape_left"),
            IosFrameOrientation::Differs,
        ),
        (
            PORTRAIT,
            turned("portrait_upside_down"),
            unread(IosFrontProblem::IosOrientationUnsupported),
        ),
        (
            LANDSCAPE,
            turned("unknown"),
            unread(IosFrontProblem::IosOrientationUnread),
        ),
        (
            LANDSCAPE,
            orientation_failed(),
            unread(IosFrontProblem::IosOrientationUnread),
        ),
        (
            LANDSCAPE,
            Script::answering(
                &one("{\"via\":\"springboard\",\"problem\":\"service_unreachable\"}"),
                false,
            ),
            worded(
                IosFrontProblem::IosOrientationUnread,
                AcibProblem::ServiceUnreachable,
            ),
        ),
        (
            LANDSCAPE,
            Script::answering(
                "{\"command\":\"orientation\",\"device\":3,\"problem\":\"not_paired\"}",
                false,
            ),
            worded(IosFrontProblem::IosNotPaired, AcibProblem::NotPaired),
        ),
        (
            LANDSCAPE,
            Script::answering(
                &one("{\"via\":\"springboard_shim\",\"orientation\":\"landscape_right\"}"),
                true,
            ),
            unread(IosFrontProblem::AcibAnswerUnreadable),
        ),
        (
            LANDSCAPE,
            Script::answering(&one(""), true),
            unread(IosFrontProblem::AcibAnswerUnreadable),
        ),
        (
            LANDSCAPE,
            in_front("landscape_right"),
            unread(IosFrontProblem::AcibAnswerUnreadable),
        ),
        (
            LANDSCAPE,
            Script::gone(),
            unread(IosFrontProblem::AcibAnswerIncomplete),
        ),
        (
            LANDSCAPE,
            Script::answering(
                &one("{\"via\":\"springboard\",\"orientation\":\"landscape_right\"}"),
                false,
            ),
            unread(IosFrontProblem::AcibAnswerIncomplete),
        ),
    ];
    let touch = AcibTouchState::new();
    for (index, (frame, script, expected)) in cases.into_iter().enumerate() {
        let launcher = ScriptedLauncher::with(vec![script]);
        let answer = orientation_of(&launcher, &touch, frame).expect("an answer");
        assert_eq!(answer, expected, "case {index}");
        assert_eq!(launcher.verbs(), ["orientation"], "case {index}");
        assert_eq!(
            touch.take_reading().map(|reading| reading.orientation),
            match expected {
                IosFrameOrientation::Fits(orientation) => Some(orientation),
                _ => None,
            },
            "case {index}"
        );
        assert!(touch.take_reading().is_none(), "case {index}: taken once");
    }

    let nowhere = AcibCaptureSource::new(None, AcibKeySalt::new(SALT));
    assert_eq!(
        observe_acib_orientation(&nowhere, KEY, LANDSCAPE, &touch, false).expect("no acib"),
        unread(IosFrontProblem::AcibMissing)
    );

    let stuck = ScriptedLauncher::with(vec![Script::hanging(false)]);
    let error = orientation_of(&stuck, &touch, LANDSCAPE).expect_err("a child not ended");
    assert_eq!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    assert_eq!(
        stuck.ended_at(),
        [Duration::from_millis(crate::ACIB_FRONT_WAIT_MS)]
    );

    touch.mark_unsettled();
    let silent = ScriptedLauncher::with(Vec::new());
    assert_eq!(
        orientation_of(&silent, &touch, LANDSCAPE).expect("nothing asked"),
        IosFrameOrientation::PressUnsettled
    );
    assert!(silent.verbs().is_empty());
}

/// Workflow #479 IOS-PROBE (0.12.118): one line `acib hid-probe` answered on a phone, whole as it
/// was printed (it names no device: the number is `acib`'s own count, every product `withheld`).
/// Whether the main touchscreen is listed is a member of its `hid_surfaces` part.
const PROBE_LINE_OF_A_PHONE: &str = r#"{"command":"hid_probe","device":5,"wait_ms":4000,"media_support":{"outcome":"answered","shape":{"kind":"dictionary","count":3,"members":[{"name":"supportedFeaturesDescription","kind":"text"},{"name":"supportedFeatures","kind":"number"},{"name":"avcFrameworkVersion","kind":"text"}]}},"stream_status":{"outcome":"answered","shape":{"kind":"dictionary","count":3,"members":[{"name":"sessions","kind":"list","count":0},{"name":"running","kind":"boolean","value":false},{"name":"runDurationSeconds","kind":"number"}]}},"hid_surfaces":{"outcome":"answered","surfaces":[{"service_id":257,"usage_page":13,"usage":4,"product":"withheld"},{"service_id":512,"usage_page":0,"usage":0,"product":"withheld"},{"service_id":1026,"usage_page":11,"usage":1,"product":"withheld"},{"service_id":1280,"usage_page":65377,"usage":91,"product":"withheld"},{"service_id":1281,"usage_page":1,"usage":2,"product":"withheld"}],"touchscreen":true},"stage_ms":{"usbmuxd":4,"proxy_tunnel":62,"discovery_handshake":24,"display_connection":1,"media_support":16,"stream_status":3,"hid_connection":1,"hid_surfaces":30}}"#;

/// The open runs one read-only `acib hid-probe`: a probe that found the touchscreen opens the
/// backend, its report `acib_touch` with its status, connection and input check passed; one whose
/// HID service lists no touchscreen fails the open `ios_touchscreen_not_listed`, its report failed.
/// Workflow #479 IOS-PROBE (0.12.118): the first answer is a phone's own line
/// ([`PROBE_LINE_OF_A_PHONE`]); the word is read in the line's `hid_surfaces` part, so a line that
/// carries it at its top alone, a shape `acib` never writes, is `acib_answer_unreadable`.
#[test]
fn ios_run_t7_the_open_probes_the_touch_and_reports_acib_touch() {
    let launcher = ScriptedLauncher::with(vec![
        Script::answering(PROBE_LINE_OF_A_PHONE, true),
        Script::answering(
            "{\"command\":\"hid_probe\",\"device\":3,\"media_support\":{\"outcome\":\"answered\"},\"stream_status\":{\"outcome\":\"answered\"},\"hid_surfaces\":{\"outcome\":\"answered\",\"surfaces\":[],\"touchscreen\":false}}",
            true,
        ),
        Script::answering(
            "{\"command\":\"hid_probe\",\"device\":3,\"media_support\":{\"outcome\":\"answered\"},\"stream_status\":{\"outcome\":\"answered\"},\"hid_surfaces\":{\"outcome\":\"answered\"},\"touchscreen\":true}",
            true,
        ),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let opened = open_acib_touch(&source(&launcher), KEY, Arc::clone(&touch)).expect("opened");
    let report = &opened.observation.report;
    assert_eq!(report.requested, ACIB_TOUCH_BACKEND);
    assert_eq!(report.selected.as_deref(), Some(ACIB_TOUCH_BACKEND));
    assert_eq!(report.status, BackendObservationStatus::Passed);
    assert_eq!(report.connection, BackendObservationStatus::Passed);
    assert_eq!(report.input_check, BackendObservationStatus::Passed);

    let Err(error) = open_acib_touch(&source(&launcher), KEY, Arc::clone(&touch)) else {
        panic!("no touchscreen opens nothing");
    };
    assert_eq!(problem_of(&error), IosInputProblem::IosTouchscreenNotListed);
    let observations = error.backend_open_observations();
    assert_eq!(
        observations
            .iter()
            .map(|observation| observation.report.status)
            .collect::<Vec<_>>(),
        [BackendObservationStatus::Failed]
    );

    // The word at the top of the line alone is not read: the list was not seen to hold the screen.
    let Err(error) = open_acib_touch(&source(&launcher), KEY, touch) else {
        panic!("a line without the list's word opens nothing");
    };
    assert_eq!(problem_of(&error), IosInputProblem::AcibAnswerUnreadable);

    assert_eq!(launcher.verbs(), ["hid-probe", "hid-probe", "hid-probe"]);
    for arguments in launcher.arguments() {
        assert!(arguments.iter().all(|argument| !argument.contains(SALT)));
    }
}

/// A run's frame carries its geometry (`ledger` 12): an iOS handset's picture is its display,
/// whole and untransformed, of the shape it came in, its rotation the one that shape says, `r90`
/// for a landscape picture and `r0` for a portrait one (`picture_shape`), no safe area read.
#[test]
fn ios_run_t8_a_picture_is_its_display_and_its_shape_says_its_rotation() {
    use actingcommand_contract::{
        CaptureBackendName, CaptureExtent, CaptureFrameShape, CaptureFrameTransform,
        CaptureGeometrySource, CaptureRotation, CaptureRotationObservation, CaptureRotationSource,
    };
    let at = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    for ((width, height), shape, rotation) in [
        (
            LANDSCAPE,
            CaptureFrameShape::Landscape,
            CaptureRotation::R90,
        ),
        (PORTRAIT, CaptureFrameShape::Portrait, CaptureRotation::R0),
    ] {
        let extent = CaptureExtent::new(width, height).expect("an extent");
        let geometry = crate::acib_screen_geometry(extent, at);
        assert_eq!(geometry.backend, CaptureBackendName::AcibScreenCapture);
        assert_eq!(
            geometry.source,
            CaptureGeometrySource::AcibScreenshot { shape }
        );
        assert_eq!(geometry.logical_display_extent, extent);
        assert_eq!(
            geometry.rotation,
            CaptureRotationObservation::Observed {
                rotation,
                source: CaptureRotationSource::PictureShape,
            }
        );
        assert_eq!(
            geometry.frame_transform,
            Some(CaptureFrameTransform::Identity)
        );
        assert_eq!(geometry.safe_insets, None);
        assert_eq!(geometry.sampled_at, at);
        assert!(geometry.frame_matches_display(extent));
    }
}

/// Fix round 2 (the coordinator's rulings): one `acib release` follows a gesture whose press is not
/// known to have ended, under the key and with the release's own deadline. A release that fails
/// (`stream_stop_unanswered`) is kept beside the input's failure (`ios_stream_stop_failed`), which
/// stays `acib_answer_incomplete`, the press unsettled and nothing unconfirmed; a release whose
/// child cannot be ended makes the input's resources unconfirmed (`acib_not_ended` beside it). A
/// gesture's child whose state no look could read until its wait passed is ended then, once, as
/// `acib_state_unreadable`, and a release follows it too.
#[test]
fn ios_run_t9_a_release_follows_an_unsettled_press_and_an_unread_state_is_its_own_cause() {
    let witness = witness();

    let launcher = ScriptedLauncher::with(vec![
        turned("portrait"),
        Script::gone(),
        Script::answering(
            "{\"command\":\"release\",\"device\":3,\"cleared\":true,\"stream\":{\"start_sent\":true,\"stopped\":false},\"problem\":\"stream_stop_unanswered\"}",
            false,
        ),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    orientation_of(&launcher, &touch, PORTRAIT).expect("the gate's read");
    let error = input.tap(&witness, 10, 20).expect_err("the child is gone");
    assert_eq!(problem_of(&error), IosInputProblem::AcibAnswerIncomplete);
    assert_eq!(
        error
            .ios_input_release_failure()
            .map(|failure| failure.problem),
        Some(IosInputProblem::IosStreamStopFailed)
    );
    assert_ne!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    assert!(touch.press_unsettled(), "the release settles nothing");
    assert_eq!(launcher.verbs(), ["orientation", "tap", "release"]);
    let release = launcher.arguments().last().cloned().expect("the release");
    assert_eq!(value_of(&release, "--device-key"), Some(KEY));
    assert_eq!(
        value_of(&release, "--timeout-ms").and_then(|value| value.parse::<u64>().ok()),
        Some(acib_touch_deadline_ms(0))
    );
    assert!(release.iter().all(|argument| !argument.contains(SALT)));

    // The release's own child cannot be ended.
    let stuck = ScriptedLauncher::with(vec![
        turned("portrait"),
        Script::gone(),
        Script::hanging(false),
    ]);
    let stuck_touch = Arc::new(AcibTouchState::new());
    let mut stuck_input = backend(&stuck, &stuck_touch);
    orientation_of(&stuck, &stuck_touch, PORTRAIT).expect("the gate's read");
    let error = stuck_input
        .tap(&witness, 10, 20)
        .expect_err("the child is gone");
    assert_eq!(problem_of(&error), IosInputProblem::AcibAnswerIncomplete);
    assert_eq!(
        error
            .ios_input_release_failure()
            .map(|failure| failure.problem),
        Some(IosInputProblem::AcibNotEnded)
    );
    assert_eq!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    assert!(stuck_touch.press_unsettled());

    // A gesture's child whose state no look could read.
    let hold_ms = 1_000;
    let wait = Duration::from_millis(acib_touch_wait_ms(hold_ms));
    let unread = ScriptedLauncher::with(vec![turned("portrait"), Script::unreadable(), released()]);
    let unread_touch = Arc::new(AcibTouchState::new());
    let mut unread_input = backend(&unread, &unread_touch);
    orientation_of(&unread, &unread_touch, PORTRAIT).expect("the gate's read");
    let error = unread_input
        .long_tap(&witness, 10, 20, hold_ms)
        .expect_err("its state was never read");
    assert_eq!(problem_of(&error), IosInputProblem::AcibStateUnreadable);
    let ended_at = unread.ended_at();
    assert_eq!(ended_at.len(), 1, "ended once");
    assert!(
        ended_at[0] >= wait,
        "{ended_at:?} ended before the wait {wait:?}"
    );
    assert!(unread_touch.press_unsettled());
    assert_eq!(unread.verbs(), ["orientation", "long-tap", "release"]);
    assert_eq!(
        error.ios_input_release_failure(),
        None,
        "the release was done"
    );
}

/// Fix round 2: a path drag of the most points the Runtime takes (32) is one `acib drag` through all
/// of them, its corner hold at each of the 30 inner points and 0 at the last.
#[test]
fn ios_run_t10_a_path_drag_of_thirty_two_points_is_one_drag() {
    let launcher = ScriptedLauncher::with(vec![turned("landscape_right"), touched()]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let witness = witness();
    let path = prepare_path_drag(PathDragAction {
        points: (0..32)
            .map(|index| (10 + index * 20, 100))
            .collect::<Vec<(i32, i32)>>(),
        segment_duration_ms: vec![20; 31],
        corner_hold_ms: 10,
    })
    .expect("a path drag of 32 points");
    orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read");
    input
        .segmented_swipe_prepared(&witness, &path)
        .expect("one drag");
    let drag = launcher.arguments().last().cloned().expect("the drag");
    assert_eq!(drag[0], "drag");
    assert_eq!(
        value_of(&drag, "--points").map(|points| points.split(';').count()),
        Some(32)
    );
    let mut pauses = vec!["10"; 30];
    pauses.push("0");
    let pauses = pauses.join(",");
    assert_eq!(value_of(&drag, "--pauses-ms"), Some(pauses.as_str()));
    assert_eq!(launcher.verbs(), ["orientation", "drag"]);
    assert!(!touch.press_unsettled());
}

// ---- Workflow #437 GROUP-PROBE ----

/// Workflow #437 GROUP-PROBE (0.12.136; the coordinator's rulings of 12-05): a probe that built its
/// tunnel and named no problem but did not answer all its parts (status 1) fails the open with the
/// cause it had before, `ios_touch_service_failed` with no `acib` word, and carries the first of its
/// three parts that was not answered, in `acib`'s words: the stream's status with no answer; the
/// media support refused (`failed`, `device_refused`) before a list of surfaces with no answer; the
/// display service unreachable (`service_unreachable`, `connection_failed`, both its parts). A word
/// `acib` does not answer is not carried; a probe whose three parts were all answered fails or opens
/// exactly as before, with no part. Workflow #479 IOS-INPUT (the coordinator's ruling 3 of 12-05):
/// each such probe is asked three times, every ask answering the same line, and the open fails
/// with the last ask's cause and part.
#[test]
fn ios_run_t11_a_failed_probe_names_its_first_unanswered_part_in_acibs_words() {
    const ANSWERED: &str = "{\"outcome\":\"answered\"}";
    const UNREACHABLE: &str =
        "{\"outcome\":\"service_unreachable\",\"error_kind\":\"connection_failed\"}";
    const REFUSED: &str = "{\"outcome\":\"failed\",\"error_kind\":\"device_refused\"}";
    const LISTED: &str = "{\"outcome\":\"answered\",\"surfaces\":[{\"service_id\":257,\"usage_page\":13,\"usage\":4,\"product\":\"withheld\"}],\"touchscreen\":true}";
    let probe_line = |media: &str, stream: &str, surfaces: &str| {
        format!(
            "{{\"command\":\"hid_probe\",\"device\":3,\"wait_ms\":4000,\"media_support\":{media},\"stream_status\":{stream},\"hid_surfaces\":{surfaces}}}"
        )
    };
    let cases = [
        (
            probe_line(ANSWERED, "{\"outcome\":\"no_answer\"}", LISTED),
            Some("stream_status:no_answer"),
        ),
        (
            probe_line(REFUSED, REFUSED, "{\"outcome\":\"no_answer\"}"),
            Some("media_support:failed:device_refused"),
        ),
        (
            probe_line(UNREACHABLE, UNREACHABLE, LISTED),
            Some("media_support:service_unreachable:connection_failed"),
        ),
        (
            probe_line(ANSWERED, "{\"outcome\":\"neutral_unheard\"}", LISTED),
            None,
        ),
        (probe_line(ANSWERED, ANSWERED, LISTED), None),
    ];
    let launcher = ScriptedLauncher::with(
        cases
            .iter()
            .flat_map(|(line, _)| (0..3).map(move |_| Script::answering(line, false)))
            .chain([Script::answering(PROBE_LINE_OF_A_PHONE, true)])
            .collect(),
    );
    let touch = Arc::new(AcibTouchState::new());
    for (line, part) in &cases {
        let Err(error) = open_acib_touch(&source(&launcher), KEY, Arc::clone(&touch)) else {
            panic!("a probe that did not answer all its parts opens nothing: {line}");
        };
        let failure = error.ios_input_failure().expect("an iOS input failure");
        assert_eq!(
            IosInputFailure {
                acib_probe_part: None,
                ..failure
            },
            IosInputFailure::of(IosInputProblem::IosTouchServiceFailed),
            "the cause is the one it was: {line}"
        );
        assert_eq!(
            failure.acib_probe_part.map(|found| found.token()),
            part.map(str::to_owned),
            "{line}"
        );
    }
    open_acib_touch(&source(&launcher), KEY, touch).expect("a probe of all its parts opens");
    assert_eq!(launcher.verbs(), vec!["hid-probe"; 3 * cases.len() + 1]);
}

// ---- Workflow #479 G3 ----

/// Workflow #479 G3 (`contracts/device-binding.md`, "An iOS handset", "The application in front"):
/// the question about no frame asks `acib front --expect landscape` once; only `not_in_front` with
/// `orientation_differs` asks once more with `--expect portrait`, whose answer is the question's.
/// `in_front` of either shape, `suspended` and `unknown` are answered as they are, each asked under
/// the handset's key for the bundle; no answer leaves a reading, so a tap after one sends nothing
/// (`ios_front_unread`); a press not known to have ended asks nothing (`PressUnsettled`).
#[test]
fn g3_t1_the_application_in_front_is_asked_of_either_shape_and_leaves_no_reading() {
    let launcher = ScriptedLauncher::with(vec![
        in_front("landscape_left"),
        Script::answering(
            "{\"command\":\"front\",\"device\":3,\"front\":\"not_in_front\",\"mismatch\":\"orientation_differs\"}",
            true,
        ),
        in_front("portrait"),
        Script::answering(
            "{\"command\":\"front\",\"device\":3,\"front\":\"not_in_front\",\"mismatch\":\"suspended\"}",
            true,
        ),
        Script::answering(
            "{\"command\":\"front\",\"device\":3,\"front\":\"unknown\",\"problem\":\"state_not_heard\"}",
            false,
        ),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let ask = || observe_acib_application_front(&source(&launcher), KEY, BUNDLE, &touch);

    assert_eq!(
        ask().expect("in front, landscape"),
        IosFront::InFront(IosOrientation::LandscapeLeft)
    );
    let unread = input
        .tap(&witness(), 10, 20)
        .expect_err("no reading is left");
    assert_eq!(problem_of(&unread), IosInputProblem::IosFrontUnread);
    assert_eq!(
        ask().expect("in front, portrait"),
        IosFront::InFront(IosOrientation::Portrait)
    );
    assert!(touch.take_reading().is_none(), "no reading is left");
    assert_eq!(
        ask().expect("behind"),
        IosFront::NotInFront(IosFrontMismatch::IosSuspended)
    );
    assert_eq!(
        ask().expect("unknown"),
        IosFront::Unknown(IosFrontUnknown::of(IosFrontProblem::IosStateUnheard))
    );
    let arguments = launcher.arguments();
    for arguments in &arguments {
        assert_eq!(arguments[0], "front");
        assert_eq!(value_of(arguments, "--bundle"), Some(BUNDLE));
        assert_eq!(value_of(arguments, "--device-key"), Some(KEY));
    }
    assert_eq!(
        arguments
            .iter()
            .map(|arguments| value_of(arguments, "--expect"))
            .collect::<Vec<_>>(),
        [
            Some("landscape"),
            Some("landscape"),
            Some("portrait"),
            Some("landscape"),
            Some("landscape"),
        ]
    );

    touch.mark_unsettled();
    assert_eq!(ask().expect("nothing asked"), IosFront::PressUnsettled);
    assert_eq!(
        launcher.launches.load(Ordering::Acquire),
        arguments.len(),
        "no child after the unsettled press"
    );
}

// ---- Workflow #479 IOS-INPUT ----

/// Workflow #479 IOS-INPUT: a tap's answer `word` of a step before its press, the line naming no
/// gesture, as `acib` prints one whose steps before the press failed.
fn before_the_press(word: &str) -> String {
    format!(
        "{{\"command\":\"tap\",\"device\":3,\"stream\":{{\"start_sent\":true,\"audio_started\":false,\"video_started\":false,\"stopped\":true}},\"problem\":\"{word}\"}}"
    )
}

/// Workflow #479 IOS-INPUT: the clearing before the press not sent: its gesture named, nothing
/// pressed and no touch tried.
const CLEARING_NOT_SENT: &str = "{\"command\":\"tap\",\"device\":3,\"gesture\":{\"cleared\":false,\"clear_error_kind\":\"connection_failed\",\"pressed\":false,\"reports\":0},\"problem\":\"release_all_failed\",\"error_kind\":\"connection_failed\"}";
/// Pressed, and the lift not sent.
const LIFT_NOT_SENT: &str = "{\"command\":\"tap\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":1,\"ended\":\"completed\",\"released\":false},\"problem\":\"release_failed\"}";
/// The press tried and not sent, the lift sent after it: whether the press reached the phone is
/// not known, though the line counts no report sent.
const TOUCH_CUT: &str = "{\"command\":\"tap\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":false,\"reports\":0,\"ended\":\"send_failed\",\"send_error_kind\":\"connection_failed\",\"released\":true},\"problem\":\"touch_send_failed\",\"error_kind\":\"connection_failed\"}";
/// A whole gesture, pressed and lifted, then the stream's stop failed.
const STOP_AFTER_A_PRESS: &str = "{\"command\":\"tap\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":1,\"ended\":\"completed\",\"released\":true},\"stream\":{\"start_sent\":true,\"stopped\":false,\"stop_error_kind\":\"xpc_failed\"},\"problem\":\"stream_stop_failed\",\"error_kind\":\"xpc_failed\"}";
/// A word of a step before the press on a line that says the press was made.
const PRESSED_YET_NO_TIME_LEFT: &str = "{\"command\":\"tap\",\"device\":3,\"gesture\":{\"cleared\":true,\"pressed\":true,\"reports\":1,\"ended\":\"completed\",\"released\":true},\"problem\":\"no_time_left\"}";
/// A probe that built its tunnel and named no problem, the stream's status with no answer.
const PROBE_UNANSWERED: &str = "{\"command\":\"hid_probe\",\"device\":3,\"wait_ms\":4000,\"media_support\":{\"outcome\":\"answered\"},\"stream_status\":{\"outcome\":\"no_answer\"},\"hid_surfaces\":{\"outcome\":\"answered\",\"surfaces\":[],\"touchscreen\":true}}";

/// Workflow #479 IOS-INPUT, the coordinator's rulings 1 and 4 of 12-05: a tap whose first child
/// answered `stream_start_failed` (the screen's stream did not start, no gesture: nothing pressed)
/// is asked again by a second child of the same command, on the frame and the orientation its gate
/// read once, after a wait of 200 ms on the launcher's time; that child presses and the input is
/// done: one result, one press, the press settled, nothing ended or released. The failed ask is one
/// warning, `input_ios_retried` with `attempts` 2 and its cause and nothing else, naming no key, no
/// salt and nothing of the child's errors. A child the system could not start (`acib_not_started`)
/// pressed nothing either, and is asked again the same way. Fix round 1 (ruling 6): each ask again
/// follows one more read of the orientation, which answers the one read before.
#[test]
fn ios_input_t1_an_ask_that_pressed_nothing_is_asked_again_and_the_input_is_done() {
    let launcher = ScriptedLauncher::with(vec![
        turned("landscape_right"),
        Script::answering(&before_the_press("stream_start_failed"), false),
        turned("landscape_right"),
        touched(),
        turned("landscape_right"),
        Script::not_started(),
        turned("landscape_right"),
        touched(),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let (mut input, warnings) = warning_backend(&launcher, &touch);
    let witness = witness();

    orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read");
    input.tap(&witness, 10, 20).expect("the second ask presses");
    assert_eq!(
        launcher.verbs(),
        ["orientation", "tap", "orientation", "tap"]
    );
    let arguments = launcher.arguments();
    assert_eq!(
        arguments[1], arguments[3],
        "the same command, on the same reading"
    );
    assert_eq!(value_of(&arguments[3], "--frame"), Some("1334x750"));
    assert_eq!(
        value_of(&arguments[3], "--orientation"),
        Some("landscape_right")
    );
    assert_eq!(launcher.pauses(), [Duration::from_millis(200)]);
    assert!(!touch.press_unsettled());
    assert!(launcher.ended_at().is_empty(), "no child was ended");
    {
        let warnings = warnings.lock().expect("warnings");
        assert_eq!(warnings.len(), 1, "one line: {warnings:?}");
        let line = &warnings[0];
        assert!(line.is(IosInputCode::InputIosRetried), "{line:?}");
        assert_eq!(line.category(), Category::Warning);
        assert_eq!(line.value("attempts"), Some(&json!(2)));
        assert_eq!(
            line.value("ios_input_problem"),
            Some(&json!("ios_stream_start_failed"))
        );
        assert_eq!(line.values().len(), 2, "nothing else: {line:?}");
        let text = format!("{line} {line:?}");
        for withheld in [KEY, SALT, STDERR_MARKER] {
            assert!(!text.contains(withheld), "{text}");
        }
    }

    orientation_of(&launcher, &touch, LANDSCAPE).expect("the gate's read");
    input
        .tap(&witness, 10, 20)
        .expect("the child after the one not started presses");
    assert_eq!(
        launcher.verbs(),
        [
            "orientation",
            "tap",
            "orientation",
            "tap",
            "orientation",
            "tap",
            "orientation",
            "tap"
        ]
    );
    assert_eq!(
        launcher.pauses(),
        [Duration::from_millis(200), Duration::from_millis(200)]
    );
    let warnings = warnings.lock().expect("warnings");
    assert_eq!(warnings.len(), 2);
    assert_eq!(warnings[1].value("attempts"), Some(&json!(2)));
    assert_eq!(
        warnings[1].value("ios_input_problem"),
        Some(&json!("acib_not_started"))
    );
    assert!(!touch.press_unsettled());
}

/// Workflow #479 IOS-INPUT, the coordinator's rulings 1 and 4 of 12-05: three asks that each pressed
/// nothing end the input with the last ask's cause, as an input of one ask ends: `no_time_left` with
/// no gesture (the steps before the press took the time, its child ending at 3 s of its own time),
/// then the display service unreachable (`service_unreachable`, `acib`'s word kept), then the
/// clearing not sent (`release_all_failed`, a gesture not pressed): `ios_clearing_failed`, its text
/// as before, the press settled, nothing unconfirmed, no release; three children and no fourth, 200
/// and then 400 ms apart; two lines, `attempts` 2 and 3, each with the failed ask's cause and word.
/// Fix round 1 (ruling 6): each ask again follows one more read of the orientation that answers the
/// same.
#[test]
fn ios_input_t2_three_asks_that_pressed_nothing_end_with_the_last_asks_cause() {
    let launcher = ScriptedLauncher::with(vec![
        turned("portrait"),
        Script::ending_at(
            &before_the_press("no_time_left"),
            false,
            Duration::from_secs(3),
        ),
        turned("portrait"),
        Script::answering(&before_the_press("service_unreachable"), false),
        turned("portrait"),
        Script::answering(CLEARING_NOT_SENT, false),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let (mut input, warnings) = warning_backend(&launcher, &touch);
    orientation_of(&launcher, &touch, PORTRAIT).expect("the gate's read");
    let error = input
        .tap(&witness(), 10, 20)
        .expect_err("three asks that pressed nothing");
    assert_eq!(
        error.ios_input_failure(),
        Some(IosInputFailure::of(IosInputProblem::IosClearingFailed))
    );
    assert_eq!(error.message(), "acib tap failed: ios_clearing_failed");
    assert_ne!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    assert_eq!(error.ios_input_release_failure(), None);
    assert!(!touch.press_unsettled());
    assert_eq!(
        launcher.verbs(),
        [
            "orientation",
            "tap",
            "orientation",
            "tap",
            "orientation",
            "tap"
        ],
        "no fourth ask and no release"
    );
    assert_eq!(
        launcher.pauses(),
        [Duration::from_millis(200), Duration::from_millis(400)]
    );
    let lines = warnings
        .lock()
        .expect("warnings")
        .iter()
        .map(|line| {
            (
                line.value("attempts").cloned(),
                line.value("ios_input_problem").cloned(),
                line.value("acib_problem").cloned(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            (Some(json!(2)), Some(json!("ios_no_time_left")), None),
            (
                Some(json!(3)),
                Some(json!("ios_touch_service_failed")),
                Some(json!("service_unreachable"))
            ),
        ]
    );
}

/// Workflow #479 IOS-INPUT, the coordinator's ruling 2 of 12-05: an ask whose press is not known to
/// have ended, or was made, is never asked again, and ends exactly as it did: the lift not sent
/// (`release_failed`: unsettled, a release after it); the press tried and not sent, the lift sent
/// (`touch_send_failed`, though the line counts no report: settled); a child that is gone
/// (`acib_answer_incomplete`: unsettled, a release); a child past its wait (`acib_no_answer_in_time`:
/// unsettled, a release); the stream's stop failed after a whole gesture (`stream_stop_failed`:
/// pressed and lifted, settled; another ask would press again); and a word of a step before the
/// press on a line that says the press was made (`no_time_left`, `pressed` true): one gesture child
/// each, no wait, no line.
#[test]
fn ios_input_t3_an_ask_whose_press_is_not_known_or_was_made_is_never_asked_again() {
    let cases: [(Script, IosInputProblem, bool); 6] = [
        (
            Script::answering(LIFT_NOT_SENT, false),
            IosInputProblem::IosReleaseFailed,
            true,
        ),
        (
            Script::answering(TOUCH_CUT, false),
            IosInputProblem::IosGestureCut,
            false,
        ),
        (Script::gone(), IosInputProblem::AcibAnswerIncomplete, true),
        (
            Script::hanging(true),
            IosInputProblem::AcibNoAnswerInTime,
            true,
        ),
        (
            Script::answering(STOP_AFTER_A_PRESS, false),
            IosInputProblem::IosStreamStopFailed,
            false,
        ),
        (
            Script::answering(PRESSED_YET_NO_TIME_LEFT, false),
            IosInputProblem::IosNoTimeLeft,
            false,
        ),
    ];
    for (script, problem, unsettled) in cases {
        let mut scripts = vec![turned("portrait"), script];
        if unsettled {
            scripts.push(released());
        }
        let launcher = ScriptedLauncher::with(scripts);
        let touch = Arc::new(AcibTouchState::new());
        let (mut input, warnings) = warning_backend(&launcher, &touch);
        orientation_of(&launcher, &touch, PORTRAIT).expect("the gate's read");
        let error = input
            .tap(&witness(), 10, 20)
            .expect_err("one ask that failed");
        assert_eq!(problem_of(&error), problem);
        assert_eq!(touch.press_unsettled(), unsettled, "{problem:?}");
        let expected: &[&str] = if unsettled {
            &["orientation", "tap", "release"]
        } else {
            &["orientation", "tap"]
        };
        assert_eq!(launcher.verbs(), expected, "{problem:?}");
        assert_eq!(error.ios_input_release_failure(), None, "{problem:?}");
        assert!(launcher.pauses().is_empty(), "{problem:?}");
        assert!(warnings.lock().expect("warnings").is_empty(), "{problem:?}");
    }
}

/// Workflow #479 IOS-INPUT (the work order's check 3): an input asks no more once it has used more
/// than the wait of a gesture of no length (11 s), so that its asks again stay about within what an
/// input takes already: a tap whose first child answered `no_time_left` at 6.5 s of its own time
/// (the steps before the press past their 6 s, as on a phone) is asked once more, and that one's
/// same answer at 6.5 s (13.2 s in all) ends the input with its cause: two children, one wait, one
/// line. A long tap of 1.5 s whose first child answered `no_time_left` at 11.5 s, within its own
/// wait, is not asked again: one child, no wait, no line. Fix round 1 (rulings 6 and 7): the second
/// ask follows one more read of the orientation that answers the same; past 11 s it is not read again
/// either.
#[test]
fn ios_input_t4_an_input_that_used_more_than_eleven_seconds_asks_no_more() {
    let slow = |at: Duration| Script::ending_at(&before_the_press("no_time_left"), false, at);
    let launcher = ScriptedLauncher::with(vec![
        turned("portrait"),
        slow(Duration::from_millis(6_500)),
        turned("portrait"),
        slow(Duration::from_millis(6_500)),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let (mut input, warnings) = warning_backend(&launcher, &touch);
    orientation_of(&launcher, &touch, PORTRAIT).expect("the gate's read");
    let error = input
        .tap(&witness(), 10, 20)
        .expect_err("two slow asks that pressed nothing");
    assert_eq!(problem_of(&error), IosInputProblem::IosNoTimeLeft);
    assert_eq!(
        launcher.verbs(),
        ["orientation", "tap", "orientation", "tap"]
    );
    assert_eq!(launcher.pauses(), [Duration::from_millis(200)]);
    assert_eq!(warnings.lock().expect("warnings").len(), 1);
    assert!(!touch.press_unsettled());

    let hold_ms = 1_500;
    let late = Duration::from_millis(11_500);
    assert!(late < Duration::from_millis(acib_touch_wait_ms(hold_ms)));
    let launcher = ScriptedLauncher::with(vec![turned("portrait"), slow(late)]);
    let touch = Arc::new(AcibTouchState::new());
    let (mut input, warnings) = warning_backend(&launcher, &touch);
    orientation_of(&launcher, &touch, PORTRAIT).expect("the gate's read");
    let error = input
        .long_tap(&witness(), 10, 20, hold_ms)
        .expect_err("one ask past 11 s");
    assert_eq!(problem_of(&error), IosInputProblem::IosNoTimeLeft);
    assert_eq!(launcher.verbs(), ["orientation", "long-tap"]);
    assert!(launcher.pauses().is_empty());
    assert!(warnings.lock().expect("warnings").is_empty());
    assert!(!touch.press_unsettled());
}

/// Workflow #479 IOS-INPUT, the coordinator's ruling 3 of 12-05: the open's probe that built its
/// tunnel and found a service in it not answering (no problem, status 1, the stream's status with
/// no answer: `ios_touch_service_failed` with no `acib` word) is asked again after 200 ms; the next
/// probe finds the touchscreen and the backend opens as on a first probe, with one line, `attempts`
/// 2, the cause and its part. A probe `acib` refused (`tunnel_failed`, its word kept), one whose
/// list holds no touchscreen, and the unanswered probe once the open has used more than 3 s (its
/// child answering at 3.5 s of its own time) are not asked again: one child, no wait, no line, the
/// cause as before.
#[test]
fn ios_input_t5_a_probe_whose_service_did_not_answer_is_asked_again() {
    let launcher = ScriptedLauncher::with(vec![
        Script::answering(PROBE_UNANSWERED, false),
        Script::answering(PROBE_LINE_OF_A_PHONE, true),
    ]);
    let (source, warnings) = warning_source(&launcher);
    let opened = open_acib_touch(&source, KEY, Arc::new(AcibTouchState::new()))
        .expect("the second probe opens");
    let report = &opened.observation.report;
    assert_eq!(report.selected.as_deref(), Some(ACIB_TOUCH_BACKEND));
    assert_eq!(report.status, BackendObservationStatus::Passed);
    assert_eq!(report.input_check, BackendObservationStatus::Passed);
    assert_eq!(launcher.verbs(), ["hid-probe", "hid-probe"]);
    assert_eq!(launcher.pauses(), [Duration::from_millis(200)]);
    {
        let warnings = warnings.lock().expect("warnings");
        assert_eq!(warnings.len(), 1, "one line: {warnings:?}");
        let line = &warnings[0];
        assert!(line.is(IosInputCode::InputIosRetried), "{line:?}");
        assert_eq!(
            (
                line.value("attempts"),
                line.value("ios_input_problem"),
                line.value("acib_problem"),
                line.value("acib_probe_part"),
            ),
            (
                Some(&json!(2)),
                Some(&json!("ios_touch_service_failed")),
                None,
                Some(&json!("stream_status:no_answer")),
            ),
        );
    }

    let unlisted = "{\"command\":\"hid_probe\",\"device\":3,\"media_support\":{\"outcome\":\"answered\"},\"stream_status\":{\"outcome\":\"answered\"},\"hid_surfaces\":{\"outcome\":\"answered\",\"surfaces\":[],\"touchscreen\":false}}";
    let cases = [
        (
            Script::answering(
                "{\"command\":\"hid_probe\",\"device\":3,\"problem\":\"tunnel_failed\"}",
                false,
            ),
            IosInputFailure {
                acib_problem: Some(AcibProblem::TunnelFailed),
                ..IosInputFailure::of(IosInputProblem::IosTunnelFailed)
            },
        ),
        (
            Script::answering(unlisted, true),
            IosInputFailure::of(IosInputProblem::IosTouchscreenNotListed),
        ),
        (
            Script::ending_at(PROBE_UNANSWERED, false, Duration::from_millis(3_500)),
            IosInputFailure {
                acib_probe_part: Some(AcibProbePart {
                    part: "stream_status",
                    outcome: "no_answer",
                    error_kind: None,
                }),
                ..IosInputFailure::of(IosInputProblem::IosTouchServiceFailed)
            },
        ),
    ];
    for (script, failure) in cases {
        let launcher = ScriptedLauncher::with(vec![script]);
        let (source, warnings) = warning_source(&launcher);
        let Err(error) = open_acib_touch(&source, KEY, Arc::new(AcibTouchState::new())) else {
            panic!("{failure:?} opens nothing");
        };
        assert_eq!(error.ios_input_failure(), Some(failure));
        assert_eq!(launcher.verbs(), ["hid-probe"], "{failure:?}");
        assert!(launcher.pauses().is_empty(), "{failure:?}");
        assert!(warnings.lock().expect("warnings").is_empty(), "{failure:?}");
    }
}

// ---- Workflow #479 IOS-INPUT fix round 1 ----

/// Workflow #479 IOS-INPUT fix round 1: a tap's answer that the screen's stream did not start, no
/// gesture: nothing pressed.
fn stream_not_started() -> Script {
    Script::answering(&before_the_press("stream_start_failed"), false)
}

/// Workflow #479 IOS-INPUT fix round 1: one tap at (10, 20) through `launcher` after the gate's
/// read of a landscape frame: its result, the handset's touch state and the warnings given.
fn tap_after_the_gate(
    launcher: &Arc<ScriptedLauncher>,
) -> (DeviceResult<()>, Arc<AcibTouchState>, Warnings) {
    let touch = Arc::new(AcibTouchState::new());
    let (mut input, warnings) = warning_backend(launcher, &touch);
    orientation_of(launcher, &touch, LANDSCAPE).expect("the gate's read");
    let tapped = input.tap(&witness(), 10, 20);
    (tapped, touch, warnings)
}

/// Workflow #479 IOS-INPUT fix round 1: `tapped` ended with its first ask's failure,
/// `stream_start_failed`, as an input of one ask that failed so ends (its text, the press settled,
/// no release), after one wait and one read again of the orientation, with no second gesture child
/// and no line. The error, for what the case asserts beside it.
fn asked_no_more(
    launcher: &ScriptedLauncher,
    tapped: DeviceResult<()>,
    touch: &AcibTouchState,
    warnings: &Warnings,
    case: &str,
) -> DeviceError {
    let error = tapped.expect_err(case);
    assert_eq!(
        error.ios_input_failure(),
        Some(IosInputFailure::of(IosInputProblem::IosStreamStartFailed)),
        "{case}"
    );
    assert_eq!(
        error.message(),
        "acib tap failed: ios_stream_start_failed",
        "{case}"
    );
    assert_eq!(error.ios_input_release_failure(), None, "{case}");
    assert!(!touch.press_unsettled(), "{case}");
    assert_eq!(
        launcher.verbs(),
        ["orientation", "tap", "orientation"],
        "{case}"
    );
    assert_eq!(launcher.pauses(), [Duration::from_millis(200)], "{case}");
    assert!(warnings.lock().expect("warnings").is_empty(), "{case}");
    error
}

/// Workflow #479 IOS-INPUT fix round 1, the coordinator's rulings 6 and 7 of 12-05; the launcher
/// answers each verb from that verb's own answers. A tap whose first child answered
/// `stream_start_failed` (no gesture: nothing pressed) reads the orientation again after the 200 ms
/// wait and before its second ask: one `acib orientation` the same as the one before the input (the
/// key, `--via springboard`), which answers `landscape_right` as that one did; so the second ask, the
/// same command, presses and the input is done: two taps and one press, the press settled, nothing
/// ended, one line (`attempts` 2), and no reading left for another input. The read again's time is
/// the input's: a tap whose first ask failed at 3 s of its child's own time and whose read again
/// answered the same at 7.5 s of its own asks a second time, and that ask's failure at 1 s (11.7 s
/// in all, past 11 s) is the last: two taps, one read after the gate's, one line, that ask's cause.
#[test]
fn ios_input_t6_an_ask_again_follows_a_read_again_that_finds_the_same_orientation() {
    let launcher = ScriptedLauncher::by_verb(vec![
        (
            "orientation",
            vec![turned("landscape_right"), turned("landscape_right")],
        ),
        ("tap", vec![stream_not_started(), touched()]),
    ]);
    let (tapped, touch, warnings) = tap_after_the_gate(&launcher);
    tapped.expect("the second ask presses");
    assert_eq!(
        launcher.verbs(),
        ["orientation", "tap", "orientation", "tap"]
    );
    let arguments = launcher.arguments();
    assert_eq!(arguments[0], arguments[2], "the gate's read, asked again");
    assert_eq!(value_of(&arguments[2], "--via"), Some("springboard"));
    assert_eq!(value_of(&arguments[2], "--device-key"), Some(KEY));
    assert_eq!(
        arguments[1], arguments[3],
        "the same command, on the same reading"
    );
    assert_eq!(launcher.pauses(), [Duration::from_millis(200)]);
    assert!(!touch.press_unsettled());
    assert!(launcher.ended_at().is_empty(), "no child was ended");
    {
        let warnings = warnings.lock().expect("warnings");
        assert_eq!(warnings.len(), 1, "one line: {warnings:?}");
        assert_eq!(warnings[0].value("attempts"), Some(&json!(2)));
        assert_eq!(
            warnings[0].value("ios_input_problem"),
            Some(&json!("ios_stream_start_failed"))
        );
    }
    assert!(
        touch.take_reading().is_none(),
        "the read again leaves no reading"
    );

    let launcher = ScriptedLauncher::by_verb(vec![
        (
            "orientation",
            vec![
                turned("landscape_right"),
                Script {
                    ends: Some((Duration::from_millis(7_500), true)),
                    ..turned("landscape_right")
                },
            ],
        ),
        (
            "tap",
            vec![
                Script::ending_at(
                    &before_the_press("stream_start_failed"),
                    false,
                    Duration::from_secs(3),
                ),
                Script::ending_at(
                    &before_the_press("no_time_left"),
                    false,
                    Duration::from_secs(1),
                ),
            ],
        ),
    ]);
    let (tapped, touch, warnings) = tap_after_the_gate(&launcher);
    let error = tapped.expect_err("the second ask ends past 11 s");
    assert_eq!(problem_of(&error), IosInputProblem::IosNoTimeLeft);
    assert_eq!(
        launcher.verbs(),
        ["orientation", "tap", "orientation", "tap"]
    );
    assert_eq!(launcher.pauses(), [Duration::from_millis(200)]);
    assert_eq!(warnings.lock().expect("warnings").len(), 1);
    assert!(!touch.press_unsettled());
}

/// Workflow #479 IOS-INPUT fix round 1, the coordinator's rulings 6 and 9 of 12-05: a tap whose
/// first child answered `stream_start_failed` reads the orientation again before a second ask, and
/// that read answers the other shape (`portrait`: the phone went to its home screen) or the other
/// side (`landscape_left` where the read before was `landscape_right`): no second ask and no second
/// gesture child; the input ends with the first ask's failure as an input of one ask that failed so
/// ends, nothing unconfirmed, and no line.
#[test]
fn ios_input_t7_a_read_again_of_another_orientation_asks_no_more() {
    for (case, read_again) in [
        ("the other shape", turned("portrait")),
        ("the other side", turned("landscape_left")),
    ] {
        let launcher = ScriptedLauncher::by_verb(vec![
            ("orientation", vec![turned("landscape_right"), read_again]),
            ("tap", vec![stream_not_started()]),
        ]);
        let (tapped, touch, warnings) = tap_after_the_gate(&launcher);
        let error = asked_no_more(&launcher, tapped, &touch, &warnings, case);
        assert_ne!(
            error.resource_quiescence(),
            Some(DeviceResourceQuiescence::Unconfirmed),
            "{case}"
        );
        assert!(launcher.ended_at().is_empty(), "{case}");
    }
}

/// Workflow #479 IOS-INPUT fix round 1, the coordinator's ruling 6 of 12-05: a read again that
/// tells nothing asks no more either. It answers that the orientation could not be read
/// (`orientation_failed`), or its child ended with no answer (`acib_answer_incomplete`): the input
/// ends with the first ask's failure as in t7, nothing unconfirmed. Its child answers nothing and
/// cannot be ended past its 10 s wait (for the read before the input, an error whose resources are
/// unconfirmed, which fences the instance): the input ends with the same failure and those resources
/// unconfirmed beside it, not swallowed, so the host fences the instance as for its own read; the
/// press was settled, so no release follows.
#[test]
fn ios_input_t8_a_read_again_that_tells_nothing_asks_no_more_and_keeps_a_child_not_ended() {
    for (case, read_again, unconfirmed) in [
        ("not read", orientation_failed(), false),
        ("no answer", Script::gone(), false),
        ("not ended", Script::hanging(false), true),
    ] {
        let launcher = ScriptedLauncher::by_verb(vec![
            ("orientation", vec![turned("landscape_right"), read_again]),
            ("tap", vec![stream_not_started()]),
        ]);
        let (tapped, touch, warnings) = tap_after_the_gate(&launcher);
        let error = asked_no_more(&launcher, tapped, &touch, &warnings, case);
        assert_eq!(
            error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed),
            unconfirmed,
            "{case}"
        );
        let ended: &[Duration] = if unconfirmed {
            &[Duration::from_secs(10)]
        } else {
            &[]
        };
        assert_eq!(launcher.ended_at(), ended, "{case}");
    }
}

// ---- An iPhone's window (since 0.12.205; contracts/live-view.md, "An iPhone's window") ----

/// `acib devices`' line of one phone: its number, its connection and its key under the salt.
fn listed(device: u32, connection: &str, key: &str) -> String {
    format!("{{\"device\":{device},\"connection\":\"{connection}\",\"device_key\":\"{key}\"}}")
}

/// `acib devices`' answer of `phones`.
fn devices(phones: &[String]) -> String {
    format!(
        "{{\"command\":\"devices\",\"devices\":[{}]}}",
        phones.join(",")
    )
}

/// A phone is plugged in when its own key is listed over USB, and under that row's number: a phone
/// of the same key listed over the network as well changes nothing, one listed over the network
/// alone is not plugged in, and neither is one beside which another phone is. Its key twice over
/// USB, every word `acib` answers for the whole command, an answer that is none, a child that ended
/// without its answer or with another status, and one that had to be ended at its 5 s wait are each
/// no answer, with its cause. The command names no key of its own, asks nothing of a phone and
/// carries the salt in its environment alone. A child that cannot be ended is an error whose
/// resources are unconfirmed.
#[test]
fn ios_window_t1_a_phone_is_plugged_in_only_as_its_own_key_is_listed_over_usb() {
    const OTHER: &str = "sha256:479105a10000000000000000000000000000000000000000000000000000105b";
    let unread = |problem| IosCable::Unread(IosFrontUnknown::of(problem));
    let cases = [
        (
            Script::answering(
                &devices(&[listed(7, "network", KEY), listed(4, "usb", KEY)]),
                true,
            ),
            IosCable::Plugged(4),
        ),
        (
            Script::answering(
                &devices(&[listed(7, "network", KEY), listed(4, "usb", OTHER)]),
                true,
            ),
            IosCable::Unplugged,
        ),
        (Script::answering(&devices(&[]), true), IosCable::Unplugged),
        (
            Script::answering(
                &devices(&[listed(4, "usb", KEY), listed(5, "usb", KEY)]),
                true,
            ),
            unread(IosFrontProblem::IosDeviceServiceUnreachable),
        ),
        (
            Script::answering(
                "{\"command\":\"devices\",\"problem\":\"usbmuxd_unreachable\",\"error\":\"withheld\"}",
                false,
            ),
            IosCable::Unread(IosFrontUnknown {
                problem: IosFrontProblem::IosDeviceServiceUnreachable,
                acib_problem: Some(AcibProblem::UsbmuxdUnreachable),
            }),
        ),
        (
            Script::answering(
                "{\"command\":\"devices\",\"problem\":\"neutral_word\"}",
                false,
            ),
            unread(IosFrontProblem::AcibAnswerUnreadable),
        ),
        (
            Script::answering("{\"command\":\"devices\"}", true),
            unread(IosFrontProblem::AcibAnswerUnreadable),
        ),
        (
            Script::answering(&devices(&[listed(4, "usb", KEY)]), false),
            unread(IosFrontProblem::AcibAnswerIncomplete),
        ),
        (
            Script::gone(),
            unread(IosFrontProblem::AcibAnswerIncomplete),
        ),
        (
            Script::hanging(true),
            unread(IosFrontProblem::AcibNoAnswerInTime),
        ),
    ];
    for (index, (script, expected)) in cases.into_iter().enumerate() {
        let launcher = ScriptedLauncher::with(vec![script]);
        let cable = observe_acib_cable(&source(&launcher), KEY).expect("an answer");
        assert_eq!(cable, expected, "case {index}");
        assert_eq!(
            launcher.arguments(),
            [[
                "devices",
                "--key-salt-env",
                ACIB_KEY_SALT_VARIABLE,
                "--timeout-ms",
                "3000"
            ]],
            "case {index}"
        );
        assert_eq!(
            launcher.salts.lock().expect("salts").as_slice(),
            [SALT],
            "case {index}"
        );
        let ended: &[Duration] = if expected == unread(IosFrontProblem::AcibNoAnswerInTime) {
            &[Duration::from_secs(5)]
        } else {
            &[]
        };
        assert_eq!(launcher.ended_at(), ended, "case {index}");
    }

    let launcher = ScriptedLauncher::with(vec![Script::hanging(false)]);
    let running = observe_acib_cable(&source(&launcher), KEY).expect_err("a child still running");
    assert_eq!(
        running.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    assert_eq!(
        observe_acib_cable(&AcibCaptureSource::new(None, AcibKeySalt::new(SALT)), KEY)
            .expect("no acib"),
        unread(IosFrontProblem::AcibMissing)
    );
}

/// Whether a phone streams its screen is `acib hid-probe --usb-only`'s own word for it, and only
/// where the line's problem and its occupancy say the same: idle (also when the touch part of the
/// same line was not answered), occupied or unknown. Not listed over USB is not plugged in; a
/// refusal of the whole command is its cause; an ordinary probe's line, which tells no occupancy,
/// and two halves that disagree are no answer.
#[test]
fn ios_window_t2_a_screen_is_free_only_where_the_probe_says_so_twice() {
    let unread = |problem| IosScreenStream::Unread(IosFrontUnknown::of(problem));
    let line = |status: &str, rest: &str| {
        format!(
            "{{\"command\":\"hid_probe\",\"usb_only\":true,\"wait_ms\":4000,\"media_support\":{{\"outcome\":\"answered\"}},\"stream_status\":{{{status}}},{rest}}}"
        )
    };
    let touch = "\"hid_surfaces\":{\"outcome\":\"answered\",\"touchscreen\":true}";
    let problem = |word: &str| format!("{touch},\"problem\":\"{word}\"");
    let idle = "\"outcome\":\"answered\",\"occupancy\":\"idle\",\"sessions\":0";
    let occupied = "\"outcome\":\"answered\",\"occupancy\":\"occupied\",\"sessions\":2";
    let cases = [
        (line(idle, touch), true, IosScreenStream::Idle),
        (
            line(idle, "\"hid_surfaces\":{\"outcome\":\"no_answer\"}"),
            false,
            IosScreenStream::Idle,
        ),
        (
            line(occupied, &problem("stream_occupied")),
            false,
            IosScreenStream::Streamed,
        ),
        (
            line(
                "\"outcome\":\"no_answer\",\"occupancy\":\"unknown\"",
                &problem("stream_status_unknown"),
            ),
            false,
            IosScreenStream::Unknown,
        ),
        (
            "{\"command\":\"hid_probe\",\"problem\":\"usb_device_missing\"}".to_owned(),
            false,
            IosScreenStream::Unplugged,
        ),
        (
            "{\"command\":\"hid_probe\",\"problem\":\"usb_device_ambiguous\"}".to_owned(),
            false,
            unread(IosFrontProblem::IosDeviceServiceUnreachable),
        ),
        (
            "{\"command\":\"hid_probe\",\"problem\":\"tunnel_failed\"}".to_owned(),
            false,
            IosScreenStream::Unread(IosFrontUnknown {
                problem: IosFrontProblem::IosTunnelFailed,
                acib_problem: Some(AcibProblem::TunnelFailed),
            }),
        ),
        (
            line("\"outcome\":\"answered\"", touch),
            true,
            unread(IosFrontProblem::AcibAnswerUnreadable),
        ),
        (
            line(idle, &problem("stream_occupied")),
            false,
            unread(IosFrontProblem::AcibAnswerUnreadable),
        ),
        (
            line(occupied, touch),
            true,
            unread(IosFrontProblem::AcibAnswerUnreadable),
        ),
    ];
    for (answer, success, expected) in cases {
        let launcher = ScriptedLauncher::with(vec![Script::answering(&answer, success)]);
        assert_eq!(
            observe_acib_screen_stream(&source(&launcher), KEY).expect("an answer"),
            expected,
            "{answer}"
        );
        assert_eq!(
            launcher.arguments(),
            [[
                "hid-probe",
                "--device-key",
                KEY,
                "--key-salt-env",
                ACIB_KEY_SALT_VARIABLE,
                "--usb-only",
                "--timeout-ms",
                "8000"
            ]]
        );
    }
}

/// A window's check of its picture and its control: what each gesture asked it for, and whether it
/// lets one go.
struct WindowCheck {
    asked: Mutex<Vec<Option<Duration>>>,
    refuses: bool,
}

impl InputOperationCheck for WindowCheck {
    fn check(&self, _phase: InputCheckPhase) -> DeviceResult<Duration> {
        Err(DeviceError::fatal(
            "nothing of a running gesture on an iPhone is asked",
        ))
    }

    fn before_press(&self, planned: Option<Duration>) -> DeviceResult<()> {
        self.asked.lock().expect("asked").push(planned);
        if self.refuses {
            return Err(
                DeviceError::input_check_stopped(InputCheckStop::Lease, "neutral refusal")
                    .with_input_unsupported(),
            );
        }
        Ok(())
    }
}

fn window(refuses: bool) -> (Arc<WindowCheck>, InputExecutionContext) {
    let check = Arc::new(WindowCheck {
        asked: Mutex::default(),
        refuses,
    });
    let context = InputExecutionContext {
        geometry: None,
        check: Arc::clone(&check) as Arc<dyn InputOperationCheck>,
    };
    (check, context)
}

/// A window's gesture asks its check right before its child starts, for the time until the gesture
/// is lifted at the latest: 4 s and the press itself (a tap's 50 ms, a long tap's hold, a swipe's
/// duration). Refused there, no child is started, and the picture's one reading is spent. Let go, a
/// child that pressed nothing is not asked again: a window's picture buys one ask, and its failure
/// is the refusal of an input nothing was sent of, as the one with no reading is. Nothing of this
/// is asked of a gesture under no window.
#[test]
fn ios_window_t3_a_windows_gesture_is_judged_for_all_its_time_before_its_child_and_asks_once() {
    let witness = witness();
    let launcher = ScriptedLauncher::by_verb(vec![(
        "orientation",
        vec![
            turned("landscape_right"),
            turned("landscape_right"),
            turned("landscape_right"),
        ],
    )]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let (check, refusing) = window(true);
    for gesture in 0..3 {
        orientation_of(&launcher, &touch, LANDSCAPE).expect("the host's read");
        let refused = match gesture {
            0 => input.tap_in_frame(&witness, 10, 20, &refusing),
            1 => input.long_tap_in_frame(&witness, 10, 20, 1_500, &refusing),
            _ => input.swipe_in_frame(&witness, (10, 20), (30, 40), 300, &refusing),
        }
        .expect_err("the window's refusal");
        assert_eq!(refused.input_check_stop(), Some(InputCheckStop::Lease));
    }
    assert_eq!(
        check.asked.lock().expect("asked").as_slice(),
        [4_050, 5_500, 4_300].map(|ms| Some(Duration::from_millis(ms)))
    );
    assert_eq!(launcher.verbs(), ["orientation"; 3], "nothing was started");
    let spent = input
        .tap_in_frame(&witness, 10, 20, &refusing)
        .expect_err("no reading is left");
    assert_eq!(problem_of(&spent), IosInputProblem::IosFrontUnread);
    assert!(spent.input_unsupported());

    let launcher = ScriptedLauncher::by_verb(vec![
        (
            "orientation",
            vec![turned("landscape_right"), turned("landscape_right")],
        ),
        ("tap", vec![stream_not_started(), touched()]),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let (check, letting) = window(false);
    orientation_of(&launcher, &touch, LANDSCAPE).expect("the host's read");
    let failed = input
        .tap_in_frame(&witness, 10, 20, &letting)
        .expect_err("its one ask pressed nothing");
    assert_eq!(problem_of(&failed), IosInputProblem::IosStreamStartFailed);
    assert!(failed.input_unsupported());
    assert!(launcher.pauses().is_empty(), "no second ask");
    assert!(!touch.press_unsettled());
    orientation_of(&launcher, &touch, LANDSCAPE).expect("the host's next read");
    input
        .tap_in_frame(&witness, 10, 20, &letting)
        .expect("the next picture's gesture");
    assert_eq!(
        launcher.verbs(),
        ["orientation", "tap", "orientation", "tap"]
    );
    assert_eq!(check.asked.lock().expect("asked").len(), 2);
}

/// What a window asks of its phone goes over USB alone: the read of the orientation and the gesture
/// carry `--usb-only`, which neither does for any other input. Not listed over USB, or listed twice,
/// the orientation is not read and leaves no reading, and the gesture pressed nothing, each with its
/// cause. The gesture's command has three seconds before its press in place of six, and the Runtime
/// ends it 2 s past its own deadline and no sooner; one that gave no answer by then may have
/// pressed: it is no refusal of the window's, the press stays unsettled and a release follows.
#[test]
fn ios_window_t4_a_windows_read_and_gesture_go_over_usb_alone_within_their_own_time() {
    let over_usb = |launcher: &ScriptedLauncher| {
        launcher
            .arguments()
            .iter()
            .map(|arguments| arguments.iter().any(|flag| flag == "--usb-only"))
            .collect::<Vec<_>>()
    };
    let of_window = |launcher: &Arc<ScriptedLauncher>, touch: &AcibTouchState| {
        observe_acib_orientation(&source(launcher), KEY, LANDSCAPE, touch, true).expect("an answer")
    };
    let missing = |command: &str, word: &str| {
        Script::answering(
            &format!("{{\"command\":\"{command}\",\"problem\":\"{word}\"}}"),
            false,
        )
    };
    let witness = witness();
    for (word, unread, unpressed) in [
        (
            "usb_device_missing",
            IosFrontProblem::IosDeviceNotListed,
            IosInputProblem::IosDeviceNotListed,
        ),
        (
            "usb_device_ambiguous",
            IosFrontProblem::IosDeviceServiceUnreachable,
            IosInputProblem::IosDeviceServiceUnreachable,
        ),
    ] {
        let launcher = ScriptedLauncher::with(vec![
            missing("orientation", word),
            turned("landscape_right"),
            missing("tap", word),
        ]);
        let touch = Arc::new(AcibTouchState::new());
        let mut input = backend(&launcher, &touch);
        let (_check, letting) = window(false);
        assert_eq!(
            of_window(&launcher, &touch),
            IosFrameOrientation::Unread(IosFrontUnknown::of(unread)),
            "{word}"
        );
        assert!(touch.take_reading().is_none(), "{word}");
        of_window(&launcher, &touch);
        let failed = input
            .tap_in_frame(&witness, 10, 20, &letting)
            .expect_err("no phone over USB");
        assert_eq!(problem_of(&failed), unpressed, "{word}");
        assert!(failed.input_unsupported(), "{word}");
        assert!(!touch.press_unsettled(), "{word}");
        assert_eq!(launcher.verbs(), ["orientation", "orientation", "tap"]);
        assert_eq!(over_usb(&launcher), [true; 3], "{word}");
    }

    let launcher = ScriptedLauncher::with(vec![
        turned("landscape_right"),
        Script::hanging(true),
        released(),
    ]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    let (_check, letting) = window(false);
    of_window(&launcher, &touch);
    let unknown = input
        .tap_in_frame(&witness, 10, 20, &letting)
        .expect_err("no answer in time");
    assert_eq!(problem_of(&unknown), IosInputProblem::AcibNoAnswerInTime);
    assert!(!unknown.input_unsupported(), "it may have pressed");
    assert!(touch.press_unsettled());
    assert_eq!(launcher.verbs(), ["orientation", "tap", "release"]);
    let arguments = launcher.arguments();
    assert_eq!(value_of(&arguments[1], "--timeout-ms"), Some("6050"));
    assert_eq!(launcher.ended_at(), [Duration::from_millis(8_050)]);

    let launcher = ScriptedLauncher::with(vec![turned("landscape_right"), touched()]);
    let touch = Arc::new(AcibTouchState::new());
    let mut input = backend(&launcher, &touch);
    orientation_of(&launcher, &touch, LANDSCAPE).expect("the host's read");
    input.tap(&witness, 10, 20).expect("a run's tap");
    assert_eq!(over_usb(&launcher), [false; 2], "no other input asks so");
    let arguments = launcher.arguments();
    assert_eq!(value_of(&arguments[1], "--timeout-ms"), Some("9050"));
}
