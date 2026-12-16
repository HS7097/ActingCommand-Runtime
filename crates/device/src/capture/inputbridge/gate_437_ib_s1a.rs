// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 3 to 7, 9, 10, 19, 21 to 32
// and 36). adb is scripted as a child behind S0's launcher (`InputBridgeLauncher`); each scripted
// child keeps its own time, which only the Runtime's waits for a line and its pauses move on, and
// says each line at its time: a session's hello when its own time reaches it, each answer some
// time after the request it answers was written, its exit marker and its end when its input is
// closed or after a failing answer. So no clock is read and nothing sleeps; the bounds are the
// Runtime's own, but for no wait between two asks. The answers and the status answers are the
// phones' own bytes with their identifiers replaced (`samples`, the coordinator's rulings of
// 12-06, 31); the serial is a neutral fake and no phone is named anywhere here.

mod samples;

use super::answer::{
    InputBridgeAdbRootState, InputBridgeAdbRootStatus, InputBridgeAnswer, InputBridgeBound,
    InputBridgeCancelWord, InputBridgeDispatch, InputBridgeFailure, InputBridgeFailureWord,
    InputBridgePolicyState, InputBridgePolicyStatus, InputBridgeRequestId, InputBridgeTouchCheck,
    InputBridgeTouchState, InputBridgeTouchStatus, InputBridgeUnreadable,
    read_inputbridge_adb_root_check, read_inputbridge_bind_answer, read_inputbridge_policy_check,
    read_inputbridge_touch_answer, read_inputbridge_touch_check,
};
use super::check::{InputBridgeCheckProblem, InputBridgeReady, inputbridge_self_check};
use super::class::{
    InputBridgeStep, InputBridgeTouchClass, InputBridgeTouchFailure, InputBridgeTouchProblem,
};
use super::command::InputBridgeCommand;
use super::gesture::{
    InputBridgeAskedAgain, InputBridgeClosing, InputBridgeFrameSize, InputBridgeGesture,
    InputBridgeGestureEnd, inputbridge_gesture,
};
use super::run::{InputBridgeChildProblem, InputBridgeProblem};
use super::{
    InputBridgeBounds, InputBridgeInvocation, InputBridgeLauncher, InputBridgeLine,
    InputBridgeProcess, InputBridgeSource,
};
use crate::{
    DeviceError, DeviceResourceCloseOutcome, DeviceResourceClosePhase, DeviceResourceKind,
    DeviceResourceQuiescence, DeviceResult, DeviceSerial, DragWithPauseAndBrakeAction,
    PathDragAction, SegmentedSwipeAction, SegmentedSwipeEvent, prepare_drag_with_pause_and_brake,
    prepare_path_drag, prepare_segmented_swipe,
};
use std::collections::VecDeque;
use std::io::{self, Cursor, Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const SERIAL: &str = "TESTSERIAL4371";
const ALIAS: &str = "neutral.inputbridge.s1a";
const ADB: &str = "neutral-adb";
const PACKAGE: &str = "com.example.app";
/// What every scripted child writes on its standard error, which nothing may carry on.
const STDERR: &[u8] = b"NEUTRAL-STDERR-437-S1A";
/// The frame of the portrait phone the session samples come from, and the same turned.
const PORTRAIT: InputBridgeFrameSize = InputBridgeFrameSize {
    width: 1080,
    height: 2460,
};
const LANDSCAPE: InputBridgeFrameSize = InputBridgeFrameSize {
    width: 2460,
    height: 1080,
};

const fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// The phones' own times (the samples of the sessions): a hello about 0.7 s after the start, an
/// answer some ten milliseconds after its request, the end about 0.9 s after the input was closed
/// and some 40 ms after a failing answer.
const HELLO_AT: Duration = ms(699);
const ANSWER_AFTER: Duration = ms(12);
const CLOSE_AFTER: Duration = ms(887);
const FAILED_END_AFTER: Duration = ms(40);

/// The answer `sample` under the `id` of the request it answers.
fn answer(sample: &str, id: &str) -> String {
    sample.replace("@ID@", id)
}

/// A failing answer of the samples' shape: its `code` the word `word`, its `error` the text
/// `error`.
fn failing(word: &str, error: &str, id: &str) -> String {
    format!(
        "{{\"ok\":false,\"level\":\"ERROR\",\"code\":\"{word}\",\"error\":\"{error}\",\"id\":\"{id}\"}}\r\n"
    )
}

/// The line the shell ends a command of the set with.
fn marker(exit: i32) -> String {
    format!("ac_inputbridge_rc={exit}\n")
}

// ---- the scripted adb ----

/// What a scripted session does with one request.
#[derive(Clone)]
enum Reply {
    /// Answers `line` `after` the request.
    Line { after: Duration, line: String },
    /// Answers `line` `after` the request, then ends by itself `then` later, its exit marker
    /// `exit` first.
    LineThenEnd {
        after: Duration,
        line: String,
        then: Duration,
        exit: i32,
    },
    /// Answers nothing and ends by itself `after` the request, its exit marker `exit` first.
    End { after: Duration, exit: i32 },
    /// Answers nothing and goes on.
    Silent,
}

impl Reply {
    /// The sample `sample` answered under `id`.
    fn done(sample: &str, id: &str) -> Self {
        Self::Line {
            after: ANSWER_AFTER,
            line: answer(sample, id),
        }
    }

    /// A failing answer `line`, after which the module ends the session with exit 1.
    fn failed(line: String) -> Self {
        Self::LineThenEnd {
            after: ANSWER_AFTER,
            line,
            then: FAILED_END_AFTER,
            exit: 1,
        }
    }
}

/// How a scripted child begins.
enum Start {
    /// A session whose first line is `line` at `at` of its own time.
    Hello { at: Duration, line: String },
    /// A session that ends by itself at `at`, its exit marker `exit` its one line.
    End { at: Duration, exit: i32 },
    /// A session whose output ends at `at` with nothing on it.
    Gone { at: Duration },
    /// A session that says nothing.
    Silent,
    /// A child the system does not start.
    Refused,
    /// A one-shot child: its whole output, and whether it ends at once (else never by itself).
    Once { output: Vec<u8>, ends: bool },
}

struct Script {
    start: Start,
    replies: Vec<Reply>,
    /// When its input is closed: its end that long after, with that exit marker; `None`: never.
    on_close: Option<(Duration, i32)>,
    end_confirmed: bool,
    errors: Vec<u8>,
}

impl Script {
    fn starting(start: Start) -> Self {
        Self {
            start,
            replies: Vec::new(),
            on_close: Some((CLOSE_AFTER, 0)),
            end_confirmed: true,
            errors: STDERR.to_vec(),
        }
    }

    /// A session whose hello is the sample's, at the phones' time, answering `replies` in turn.
    fn session(replies: Vec<Reply>) -> Self {
        Self {
            replies,
            ..Self::starting(Start::Hello {
                at: HELLO_AT,
                line: samples::HELLO.to_owned(),
            })
        }
    }

    /// A one-shot child that printed `output` and ended.
    fn once(output: impl Into<Vec<u8>>) -> Self {
        Self::starting(Start::Once {
            output: output.into(),
            ends: true,
        })
    }

    fn unconfirmed(self) -> Self {
        Self {
            end_confirmed: false,
            ..self
        }
    }
}

/// A session of a gesture done: its bind, its down, `moves` moves and its up each answered done.
fn gesture_session(moves: usize) -> Script {
    let mut replies = vec![
        Reply::done(samples::BOUND, "r1"),
        Reply::done(samples::DOWN_DONE, "r2"),
    ];
    for number in 0..moves {
        replies.push(Reply::done(samples::MOVE_DONE, &format!("r{}", number + 3)));
    }
    replies.push(Reply::done(samples::UP_DONE, &format!("r{}", moves + 3)));
    Script::session(replies)
}

/// A scripted child's state, on its own time.
#[derive(Default)]
struct State {
    now: Duration,
    /// The lines it will say, each at its time, line feed and all.
    pending: VecDeque<(Duration, Vec<u8>)>,
    /// When it ends by itself, its output ended.
    ends_at: Option<Duration>,
    /// When the Runtime ended it, its end confirmed.
    ended_by_runtime: Option<Duration>,
    /// When the Runtime tried to end it and its end could not be confirmed.
    end_failed_at: Option<Duration>,
    replies: VecDeque<Reply>,
    on_close: Option<(Duration, i32)>,
    /// Each request line written, line feed and all, at its time.
    written: Vec<(Duration, String)>,
    partial: Vec<u8>,
    input_closed: bool,
}

impl State {
    fn ended(&self) -> bool {
        self.ended_by_runtime.is_some() || self.ends_at.is_some_and(|at| self.now >= at)
    }

    /// It ends by itself at `at`, its exit marker `exit` its last line.
    fn end_at(&mut self, at: Duration, exit: i32) {
        self.pending.push_back((at, marker(exit).into_bytes()));
        self.ends_at = Some(at);
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.ended() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.partial.extend_from_slice(bytes);
        while let Some(end) = self.partial.iter().position(|byte| *byte == b'\n') {
            let line = self.partial.drain(..=end).collect::<Vec<u8>>();
            let line = String::from_utf8(line).expect("a request is text");
            self.written.push((self.now, line));
            if self.ends_at.is_some() {
                // A session that is ending answers nothing more.
                continue;
            }
            match self.replies.pop_front().unwrap_or(Reply::Silent) {
                Reply::Line { after, line } => {
                    self.pending
                        .push_back((self.now + after, line.into_bytes()));
                }
                Reply::LineThenEnd {
                    after,
                    line,
                    then,
                    exit,
                } => {
                    let at = self.now + after;
                    self.pending.push_back((at, line.into_bytes()));
                    self.end_at(at + then, exit);
                }
                Reply::End { after, exit } => {
                    let at = self.now + after;
                    self.end_at(at, exit);
                }
                Reply::Silent => {}
            }
        }
        Ok(bytes.len())
    }

    fn close_input(&mut self) {
        if std::mem::replace(&mut self.input_closed, true) || self.ends_at.is_some() {
            return;
        }
        if let Some((after, exit)) = self.on_close {
            let at = self.now + after;
            self.end_at(at, exit);
        }
    }

    fn next_line(&mut self, span: Duration, limit: usize) -> InputBridgeLine {
        if self.ended_by_runtime.is_some() {
            return InputBridgeLine::Ended;
        }
        let horizon = self.now + span;
        let due = self.pending.front().is_some_and(|(at, _)| *at <= horizon);
        if due && let Some((at, mut line)) = self.pending.pop_front() {
            self.now = self.now.max(at);
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            if line.len() > limit {
                return InputBridgeLine::TooLong;
            }
            return InputBridgeLine::Line(line);
        }
        if self.pending.is_empty()
            && let Some(at) = self.ends_at
            && at <= horizon
        {
            self.now = self.now.max(at);
            return InputBridgeLine::Ended;
        }
        self.now = horizon;
        InputBridgeLine::Nothing
    }

    fn pause(&mut self, span: Duration) {
        if self.ended() {
            return;
        }
        let horizon = self.now + span;
        self.now = match self.ends_at {
            Some(at) if at > self.now && at <= horizon => at,
            _ => horizon,
        };
    }
}

type Shared = Arc<Mutex<State>>;

fn lock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().expect("a scripted child's state")
}

/// A scripted session's input: each line written is answered; dropping it closes it.
struct ScriptedInput(Shared);

impl Write for ScriptedInput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        lock(&self.0).write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for ScriptedInput {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.lock() {
            state.close_input();
        }
    }
}

struct Scripted {
    state: Shared,
    input: Option<ScriptedInput>,
    output: Option<Vec<u8>>,
    errors: Option<Vec<u8>>,
    end_confirmed: bool,
}

impl InputBridgeProcess for Scripted {
    fn input(&mut self) -> Option<Box<dyn Write + Send>> {
        self.input
            .take()
            .map(|input| Box::new(input) as Box<dyn Write + Send>)
    }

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

    fn next_line(&mut self, span: Duration, limit: usize) -> InputBridgeLine {
        lock(&self.state).next_line(span, limit)
    }

    fn ended(&mut self) -> io::Result<bool> {
        Ok(lock(&self.state).ended())
    }

    fn elapsed(&self) -> Duration {
        lock(&self.state).now
    }

    fn pause(&mut self, span: Duration) -> io::Result<()> {
        lock(&self.state).pause(span);
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        let mut state = lock(&self.state);
        if self.end_confirmed {
            state.ended_by_runtime = Some(state.now);
            return Ok(DeviceResourceCloseOutcome::confirmed(1));
        }
        state.end_failed_at = Some(state.now);
        Err(
            DeviceError::fatal("scripted adb child did not exit").with_resource_close_cause(
                DeviceResourceKind::ExternalChild,
                DeviceResourceClosePhase::Deadline,
                "inputbridge",
                None,
                None,
                DeviceResourceQuiescence::Unconfirmed,
                1,
            ),
        )
    }
}

/// What one launch saw: adb's arguments, the child's state, and whether every child launched
/// before it had ended.
struct Launched {
    arguments: Vec<String>,
    state: Shared,
    after_the_last_ended: bool,
}

#[derive(Default)]
struct ScriptedLauncher {
    scripts: Mutex<VecDeque<Script>>,
    launched: Mutex<Vec<Launched>>,
}

impl ScriptedLauncher {
    fn with(scripts: Vec<Script>) -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(scripts.into()),
            ..Self::default()
        })
    }

    fn launches(&self) -> usize {
        self.launched.lock().expect("launches").len()
    }

    fn state(&self, index: usize) -> Shared {
        Arc::clone(&self.launched.lock().expect("launches")[index].state)
    }

    /// The request lines the `index`-th child was written, each at its time.
    fn written(&self, index: usize) -> Vec<(Duration, String)> {
        lock(&self.state(index)).written.clone()
    }

    /// The request lines alone.
    fn lines(&self, index: usize) -> Vec<String> {
        self.written(index)
            .into_iter()
            .map(|(_, line)| line)
            .collect()
    }

    fn ended_by_runtime(&self, index: usize) -> Option<Duration> {
        lock(&self.state(index)).ended_by_runtime
    }

    fn arguments(&self, index: usize) -> Vec<String> {
        self.launched.lock().expect("launches")[index]
            .arguments
            .clone()
    }

    /// Whether each child started after every one before it had ended.
    fn each_after_the_last_ended(&self) -> bool {
        self.launched
            .lock()
            .expect("launches")
            .iter()
            .all(|launched| launched.after_the_last_ended)
    }
}

impl InputBridgeLauncher for ScriptedLauncher {
    fn launch(
        &self,
        invocation: &InputBridgeInvocation,
    ) -> io::Result<Box<dyn InputBridgeProcess>> {
        let script = self
            .scripts
            .lock()
            .expect("scripts")
            .pop_front()
            .expect("a script for every launch");
        let mut launched = self.launched.lock().expect("launches");
        let after_the_last_ended = launched.iter().all(|earlier| lock(&earlier.state).ended());
        let mut state = State {
            replies: script.replies.into(),
            on_close: script.on_close,
            ..State::default()
        };
        let mut output = None;
        let refused = matches!(script.start, Start::Refused);
        match script.start {
            Start::Hello { at, line } => state.pending.push_back((at, line.into_bytes())),
            Start::End { at, exit } => state.end_at(at, exit),
            Start::Gone { at } => state.ends_at = Some(at),
            Start::Silent => {}
            Start::Refused => state.ends_at = Some(Duration::ZERO),
            Start::Once {
                output: bytes,
                ends,
            } => {
                output = Some(bytes);
                state.ends_at = ends.then_some(Duration::ZERO);
            }
        }
        let state = Arc::new(Mutex::new(state));
        launched.push(Launched {
            arguments: invocation.arguments(),
            state: Arc::clone(&state),
            after_the_last_ended,
        });
        if refused {
            return Err(io::Error::other("neutral launch refusal"));
        }
        let input = invocation
            .command()
            .takes_requests()
            .then(|| ScriptedInput(Arc::clone(&state)));
        Ok(Box::new(Scripted {
            state,
            input,
            output,
            errors: Some(script.errors),
            end_confirmed: script.end_confirmed,
        }))
    }
}

fn serial() -> DeviceSerial {
    DeviceSerial::handset(SERIAL, ALIAS)
}

/// The Runtime's bounds, but no wait between two asks: the gate sleeps never.
fn bounds() -> InputBridgeBounds {
    InputBridgeBounds {
        ask_waits: [Duration::ZERO; 2],
        ..InputBridgeBounds::runtime()
    }
}

fn source(launcher: &Arc<ScriptedLauncher>) -> InputBridgeSource {
    InputBridgeSource::new(ADB, serial())
        .with_launcher(Arc::clone(launcher) as Arc<dyn InputBridgeLauncher>)
        .with_bounds(bounds())
}

/// The same, asking no gesture again (any ask has used more than nothing).
fn source_asking_once(launcher: &Arc<ScriptedLauncher>) -> InputBridgeSource {
    source(launcher).with_bounds(InputBridgeBounds {
        ask_again_within: Duration::ZERO,
        ..bounds()
    })
}

fn tap(x: i32, y: i32) -> InputBridgeGesture {
    InputBridgeGesture::Tap { at: (x, y) }
}

/// One gesture through `launcher`'s scripts, asking none again.
fn once(launcher: &Arc<ScriptedLauncher>, gesture: &InputBridgeGesture) -> InputBridgeGestureEnd {
    inputbridge_gesture(&source_asking_once(launcher), PACKAGE, PORTRAIT, gesture)
}

// ---- the lines the Runtime sends ----

fn bind_line(id: &str) -> String {
    format!("{{\"id\":\"{id}\",\"cmd\":\"bind\",\"package\":\"{PACKAGE}\"}}\n")
}

fn down_line(id: &str, (x, y): (i32, i32)) -> String {
    format!(
        "{{\"id\":\"{id}\",\"cmd\":\"down\",\"pointer\":0,\"points\":[{{\"id\":0,\"x\":{x},\"y\":{y},\"pressure\":1}}]}}\n"
    )
}

fn move_line(id: &str, (x, y): (i32, i32)) -> String {
    format!(
        "{{\"id\":\"{id}\",\"cmd\":\"move\",\"points\":[{{\"id\":0,\"x\":{x},\"y\":{y},\"pressure\":1}}]}}\n"
    )
}

fn up_line(id: &str, (x, y): (i32, i32)) -> String {
    format!(
        "{{\"id\":\"{id}\",\"cmd\":\"up\",\"pointer\":0,\"points\":[{{\"id\":0,\"x\":{x},\"y\":{y},\"pressure\":0}}]}}\n"
    )
}

/// The lines a gesture of `events` sends from its down, and when, on a session whose hello came at
/// `HELLO_AT` and which answers each request `ANSWER_AFTER` later: the down when the bind was
/// answered, each later request at its plan's time after the down's answer, or at once after the
/// answer before it when that time has passed; the up at the last point reached.
fn planned_lines(events: &[SegmentedSwipeEvent]) -> Vec<(Duration, String)> {
    let bound_at = HELLO_AT + ANSWER_AFTER;
    let pressed_at = bound_at + ANSWER_AFTER;
    let mut lines = Vec::new();
    let mut after = Duration::ZERO;
    let mut answered = pressed_at;
    let mut last = (0, 0);
    let mut number = 2;
    for event in events {
        let id = format!("r{number}");
        match event {
            SegmentedSwipeEvent::Down(point) => {
                lines.push((bound_at, down_line(&id, *point)));
                last = *point;
                number += 1;
            }
            SegmentedSwipeEvent::Move {
                point,
                delay_before_ms,
            } => {
                after += ms(*delay_before_ms);
                let at = (pressed_at + after).max(answered);
                lines.push((at, move_line(&id, *point)));
                answered = at + ANSWER_AFTER;
                last = *point;
                number += 1;
            }
            SegmentedSwipeEvent::Hold(hold_ms) => after += ms(*hold_ms),
            SegmentedSwipeEvent::Up => {
                let at = (pressed_at + after).max(answered);
                lines.push((at, up_line(&id, last)));
                number += 1;
            }
        }
    }
    lines
}

/// A failure at `step` with no failing answer read.
fn failure(
    step: InputBridgeStep,
    problem: InputBridgeTouchProblem,
    runner: Option<InputBridgeProblem>,
) -> InputBridgeTouchFailure {
    InputBridgeTouchFailure::at(step, problem, runner)
}

fn child(problem: InputBridgeChildProblem) -> Option<InputBridgeProblem> {
    Some(InputBridgeProblem::Child(problem))
}

// ---- the gate ----

/// The coordinator's rulings of 12-06, 4, 9, 27 and 28: a tap is one session: its hello read, then
/// the bind of the application, the down when the bind was answered, the up 50 ms after the down's
/// answer, each line as pinned here, contact 0 pressing with 1 and lifting with 0, then its input
/// closed and its exit 0 read; nothing else is sent (no status, no capabilities). A long tap holds
/// its press as long as it is given. Both are done, with nothing asked again, nothing met at the
/// close and nothing left unconfirmed, and no child is ended by the Runtime.
#[test]
fn ib_s1a_1_a_tap_and_a_long_tap_send_their_lines_at_their_times_and_are_done() {
    let launcher = ScriptedLauncher::with(vec![gesture_session(0), gesture_session(0)]);
    let source = source(&launcher);

    let end = inputbridge_gesture(&source, PACKAGE, PORTRAIT, &tap(540, 1150));
    assert_eq!(end.result, Ok(()));
    assert!(end.asked_again.is_empty());
    assert_eq!(end.closing, None);
    assert!(end.unconfirmed.is_none());
    assert_eq!(
        launcher.written(0),
        [
            (
                ms(699),
                concat!(r#"{"id":"r1","cmd":"bind","package":"com.example.app"}"#, "\n").to_owned()
            ),
            (
                ms(711),
                concat!(
                    r#"{"id":"r2","cmd":"down","pointer":0,"points":[{"id":0,"x":540,"y":1150,"pressure":1}]}"#,
                    "\n"
                )
                .to_owned()
            ),
            (
                ms(773),
                concat!(
                    r#"{"id":"r3","cmd":"up","pointer":0,"points":[{"id":0,"x":540,"y":1150,"pressure":0}]}"#,
                    "\n"
                )
                .to_owned()
            ),
        ]
    );
    let state = launcher.state(0);
    {
        let state = lock(&state);
        assert!(state.input_closed);
        assert_eq!(state.ended_by_runtime, None);
        assert_eq!(state.now, ms(785) + CLOSE_AFTER);
    }

    let end = inputbridge_gesture(
        &source,
        PACKAGE,
        PORTRAIT,
        &InputBridgeGesture::LongTap {
            at: (100, 200),
            hold_ms: 1_500,
        },
    );
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        launcher.written(1),
        [
            (ms(699), bind_line("r1")),
            (ms(711), down_line("r2", (100, 200))),
            (ms(723) + ms(1_500), up_line("r3", (100, 200))),
        ]
    );
    assert_eq!(launcher.launches(), 2);
    assert_eq!(launcher.ended_by_runtime(1), None);
}

/// The coordinator's rulings of 12-06, 3 and 28: a swipe is the existing plan of a plain swipe
/// and each drag its prepared plan, every move sent at its plan's time after the down's answer
/// (at once after the answer before it when that time has passed), the up at the last point;
/// nothing added to the path or the times. The samples' swipe, 300 to 800 in 80 ms, moves 100 px
/// every 16 ms.
#[test]
fn ib_s1a_2_a_swipe_and_the_three_drags_move_at_their_plans_times() {
    let vertical = prepare_segmented_swipe(SegmentedSwipeAction {
        points: [(900, 1000), (100, 1002), (100, 902)],
        horizontal_duration_ms: 200,
        corner_hold_ms: 150,
        brake_distance_px: 100,
        brake_duration_ms: 200,
        slope_in: 2,
        slope_out: 0,
    })
    .expect("a vertical brake");
    let paused = prepare_drag_with_pause_and_brake(DragWithPauseAndBrakeAction {
        points: [(1000, 360), (200, 360), (200, 260)],
        drag_duration_ms: 400,
        pause_ms: 150,
        brake_duration_ms: 200,
    })
    .expect("a pause and a brake");
    let path = prepare_path_drag(PathDragAction {
        points: vec![(100, 100), (400, 120), (150, 380), (420, 400)],
        segment_duration_ms: vec![300, 40, 250],
        corner_hold_ms: 120,
    })
    .expect("a path");
    let moves = |events: &[SegmentedSwipeEvent]| {
        events
            .iter()
            .filter(|event| matches!(event, SegmentedSwipeEvent::Move { .. }))
            .count()
    };
    let drags = [vertical, paused, path];
    let mut scripts = vec![gesture_session(5)];
    scripts.extend(
        drags
            .iter()
            .map(|plan| gesture_session(moves(plan.events()))),
    );
    let launcher = ScriptedLauncher::with(scripts);
    let source = source(&launcher);

    let swipe = InputBridgeGesture::Swipe {
        from: (300, 1150),
        to: (800, 1150),
        duration_ms: 80,
    };
    assert_eq!(
        inputbridge_gesture(&source, PACKAGE, PORTRAIT, &swipe).result,
        Ok(())
    );
    let written = launcher.written(0);
    assert_eq!(written[0], (ms(699), bind_line("r1")));
    assert_eq!(
        written[1..],
        [
            (ms(711), down_line("r2", (300, 1150))),
            (ms(739), move_line("r3", (400, 1150))),
            (ms(755), move_line("r4", (500, 1150))),
            (ms(771), move_line("r5", (600, 1150))),
            (ms(787), move_line("r6", (700, 1150))),
            (ms(803), move_line("r7", (800, 1150))),
            (ms(815), up_line("r8", (800, 1150))),
        ]
    );

    for (index, plan) in drags.iter().enumerate() {
        let end = inputbridge_gesture(
            &source,
            PACKAGE,
            PORTRAIT,
            &InputBridgeGesture::Drag(plan.clone()),
        );
        assert_eq!(end.result, Ok(()), "{:?}", plan.action());
        let written = launcher.written(index + 1);
        assert_eq!(written[0], (ms(699), bind_line("r1")));
        assert_eq!(
            written[1..],
            planned_lines(plan.events()),
            "{:?}",
            plan.action()
        );
        assert!(
            written[1..]
                .iter()
                .all(|(_, line)| line.contains("[{\"id\":0,"))
        );
    }
    assert_eq!(launcher.launches(), 4);
}

/// The coordinator's rulings of 12-06, 24 (before the down) and 30: everything that ends an ask
/// before its down request was written pressed nothing, each its own cause, the runner's beside:
/// no hello within 3 s (the child ended at 3 s); a child that ended by itself with exit 1 and no
/// hello (another party holds the session; not ended by the Runtime), with exit 0, or whose output
/// ended; a hello of another protocol; a hello whose input is not available; adb not started; a
/// bind refused with REQUEST_FAILED (the samples' failing answer, the module's end and exit 1
/// read as that one answer: nothing met at the close, the child not ended by the Runtime) or with
/// CANCELLED and TOUCH_MAPPER_DORMANT; a bind answered with an unknown word; no bind answer within
/// 2 s; a session ended in the bind's place. None sent a down.
#[test]
fn ib_s1a_3_an_ask_that_failed_before_its_down_pressed_nothing() {
    let other_protocol = samples::HELLO.replace(r"inputbridge\/1", r"inputbridge\/2");
    let unavailable =
        samples::HELLO.replace("\"input_available\":true", "\"input_available\":false");
    let launcher = ScriptedLauncher::with(vec![
        Script::starting(Start::Silent),
        Script {
            errors: b"java.io.IOException: Try again\n".to_vec(),
            ..Script::starting(Start::End {
                at: ms(400),
                exit: 1,
            })
        },
        Script::starting(Start::End {
            at: ms(400),
            exit: 0,
        }),
        Script::starting(Start::Gone { at: ms(400) }),
        Script::starting(Start::Hello {
            at: HELLO_AT,
            line: other_protocol,
        }),
        Script::starting(Start::Hello {
            at: HELLO_AT,
            line: unavailable,
        }),
        Script::starting(Start::Refused),
        Script::session(vec![Reply::failed(answer(
            samples::BIND_REQUEST_FAILED,
            "r1",
        ))]),
        Script::session(vec![Reply::failed(failing(
            "CANCELLED",
            "L1_CANCELLED: TOUCH_MAPPER_DORMANT",
            "r1",
        ))]),
        Script::session(vec![Reply::failed(failing(
            "QUARANTINED_L4",
            "NEUTRAL-QUARANTINE-TEXT",
            "r1",
        ))]),
        Script::session(vec![Reply::Silent]),
        Script::session(vec![Reply::End {
            after: ms(30),
            exit: 1,
        }]),
    ]);
    let before = InputBridgeStep::BeforeDown;
    let refused_bind = |cancelled_by: Option<InputBridgeCancelWord>| {
        InputBridgeTouchFailure::answered(
            before,
            InputBridgeFailure {
                word: if cancelled_by.is_some() {
                    InputBridgeFailureWord::Cancelled
                } else {
                    InputBridgeFailureWord::RequestFailed
                },
                cancelled_by,
            },
        )
    };
    let cases = [
        (
            failure(
                before,
                InputBridgeTouchProblem::NoHelloInTime,
                child(InputBridgeChildProblem::NoAnswerInTime),
            ),
            Some(ms(3_000)),
            0,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::TouchOwnerBusy,
                Some(InputBridgeProblem::EndedWithoutHello { exit: 1 }),
            ),
            None,
            0,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::SessionEnded,
                Some(InputBridgeProblem::EndedWithoutHello { exit: 0 }),
            ),
            None,
            0,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::SessionEnded,
                child(InputBridgeChildProblem::AnswerIncomplete),
            ),
            Some(ms(400)),
            0,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::HelloUnreadable,
                Some(InputBridgeProblem::Unreadable(
                    InputBridgeUnreadable::ProtocolUnknown,
                )),
            ),
            Some(HELLO_AT),
            0,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::InputUnavailable,
                Some(InputBridgeProblem::InputUnavailable),
            ),
            Some(HELLO_AT),
            0,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::NotStarted,
                child(InputBridgeChildProblem::NotStarted),
            ),
            None,
            0,
        ),
        (refused_bind(None), None, 1),
        (
            refused_bind(Some(InputBridgeCancelWord::TouchMapperDormant)),
            None,
            1,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::AnswerUnreadable,
                Some(InputBridgeProblem::Unreadable(
                    InputBridgeUnreadable::WordUnknown { member: "code" },
                )),
            ),
            Some(ms(711)),
            1,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::NoAnswerInTime,
                child(InputBridgeChildProblem::NoAnswerInTime),
            ),
            Some(ms(2_699)),
            1,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::SessionEnded,
                child(InputBridgeChildProblem::AnswerIncomplete),
            ),
            None,
            1,
        ),
    ];
    for (index, (expected, ended_by_runtime, sent)) in cases.into_iter().enumerate() {
        let end = once(&launcher, &tap(540, 1150));
        assert_eq!(end.result, Err(expected), "case {index}");
        assert_eq!(expected.class, InputBridgeTouchClass::PressedNothing);
        assert!(end.asked_again.is_empty(), "case {index}");
        assert_eq!(end.closing, None, "case {index}");
        assert!(end.unconfirmed.is_none(), "case {index}");
        assert_eq!(
            launcher.ended_by_runtime(index),
            ended_by_runtime,
            "case {index}"
        );
        let lines = launcher.lines(index);
        assert_eq!(lines.len(), sent, "case {index}: {lines:?}");
        if sent == 1 {
            assert_eq!(lines[0], bind_line("r1"));
        }
    }
    assert_eq!(launcher.launches(), 12);
}

/// The coordinator's rulings of 12-06, 24 (the down): REJECTED_L3 (the samples' answer to a down at
/// x equal to the width) pressed nothing; CANCELLED pressed and lifted, its word kept when known
/// and only CANCELLED when not; REQUEST_FAILED, an unknown word, an answer of another id, no answer
/// within 2 s (the child ended) and a session ended in the answer's place are not known. A failing
/// answer is read with the module's end after it: nothing met at the close.
#[test]
fn ib_s1a_4_the_down_is_classed_by_its_answer() {
    let down = |line: String| {
        Script::session(vec![Reply::done(samples::BOUND, "r1"), Reply::failed(line)])
    };
    let launcher = ScriptedLauncher::with(vec![
        down(answer(samples::DOWN_REJECTED, "r2")),
        down(failing("CANCELLED", "L1_CANCELLED: FOCUS_CHANGED", "r2")),
        down(failing("CANCELLED", "L1_CANCELLED: NEUTRAL_NEW_WORD", "r2")),
        down(failing("CANCELLED", "FOCUS_CHANGED", "r2")),
        down(failing("REQUEST_FAILED", "NEUTRAL-TEXT", "r2")),
        Script::session(vec![
            Reply::done(samples::BOUND, "r1"),
            Reply::done(samples::DOWN_DONE, "r9"),
        ]),
        Script::session(vec![Reply::done(samples::BOUND, "r1"), Reply::Silent]),
        Script::session(vec![
            Reply::done(samples::BOUND, "r1"),
            Reply::End {
                after: ms(30),
                exit: 1,
            },
        ]),
    ]);
    let step = InputBridgeStep::Down;
    let answered = |word, cancelled_by| {
        InputBridgeTouchFailure::answered(step, InputBridgeFailure { word, cancelled_by })
    };
    let cases = [
        (
            answered(InputBridgeFailureWord::RejectedL3, None),
            InputBridgeTouchClass::PressedNothing,
            InputBridgeTouchProblem::TouchRejected,
            None,
        ),
        (
            answered(
                InputBridgeFailureWord::Cancelled,
                Some(InputBridgeCancelWord::FocusChanged),
            ),
            InputBridgeTouchClass::Lifted,
            InputBridgeTouchProblem::GestureCancelled,
            None,
        ),
        (
            answered(InputBridgeFailureWord::Cancelled, None),
            InputBridgeTouchClass::Lifted,
            InputBridgeTouchProblem::GestureCancelled,
            None,
        ),
        (
            answered(InputBridgeFailureWord::Cancelled, None),
            InputBridgeTouchClass::Lifted,
            InputBridgeTouchProblem::GestureCancelled,
            None,
        ),
        (
            answered(InputBridgeFailureWord::RequestFailed, None),
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::RequestFailed,
            None,
        ),
        (
            failure(
                step,
                InputBridgeTouchProblem::AnswerUnreadable,
                Some(InputBridgeProblem::Unreadable(
                    InputBridgeUnreadable::IdMismatch,
                )),
            ),
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::AnswerUnreadable,
            Some(ms(723)),
        ),
        (
            failure(
                step,
                InputBridgeTouchProblem::NoAnswerInTime,
                child(InputBridgeChildProblem::NoAnswerInTime),
            ),
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::NoAnswerInTime,
            Some(ms(2_711)),
        ),
        (
            failure(
                step,
                InputBridgeTouchProblem::SessionEnded,
                child(InputBridgeChildProblem::AnswerIncomplete),
            ),
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::SessionEnded,
            None,
        ),
    ];
    for (index, (expected, class, problem, ended_by_runtime)) in cases.into_iter().enumerate() {
        let end = once(&launcher, &tap(540, 1150));
        assert_eq!(end.result, Err(expected), "case {index}");
        assert_eq!((expected.class, expected.problem), (class, problem));
        assert_eq!(end.closing, None, "case {index}");
        assert_eq!(
            launcher.ended_by_runtime(index),
            ended_by_runtime,
            "case {index}"
        );
        assert_eq!(
            launcher.lines(index),
            [bind_line("r1"), down_line("r2", (540, 1150))],
            "case {index}"
        );
    }
    // An unknown word at the down: not known, the word not carried.
    let launcher = ScriptedLauncher::with(vec![down(failing(
        "NEUTRAL_UNKNOWN_CODE",
        "NEUTRAL-TEXT",
        "r2",
    ))]);
    let end = once(&launcher, &tap(540, 1150));
    assert_eq!(
        end.result,
        Err(failure(
            step,
            InputBridgeTouchProblem::AnswerUnreadable,
            Some(InputBridgeProblem::Unreadable(
                InputBridgeUnreadable::WordUnknown { member: "code" }
            )),
        ))
    );
    assert!(!format!("{end:?}").contains("NEUTRAL_UNKNOWN_CODE"));
}

/// The coordinator's rulings of 12-06, 24 (after the down) and 32: a move answered CANCELLED (the
/// samples' drag whose application lost its focus at its third move) pressed and lifted; a move
/// answered REJECTED_L3 or REQUEST_FAILED, an up past its wait, an up of another id, an up that
/// leaves a contact down and a session that ended during a long tap's hold (the up not written)
/// are not known. Nothing after the failing request is sent.
#[test]
fn ib_s1a_5_after_the_down_only_a_cancellation_is_known_to_have_lifted() {
    let swipe = InputBridgeGesture::Swipe {
        from: (300, 1150),
        to: (800, 1150),
        duration_ms: 80,
    };
    let moved = |third: Reply| {
        Script::session(vec![
            Reply::done(samples::BOUND, "r1"),
            Reply::done(samples::DOWN_DONE, "r2"),
            Reply::done(samples::MOVE_DONE, "r3"),
            Reply::done(samples::MOVE_DONE, "r4"),
            third,
        ])
    };
    let launcher = ScriptedLauncher::with(vec![
        moved(Reply::failed(answer(samples::MOVE_CANCELLED, "r5"))),
        moved(Reply::failed(failing("REJECTED_L3", "NEUTRAL-TEXT", "r5"))),
        moved(Reply::failed(failing(
            "REQUEST_FAILED",
            "NEUTRAL-TEXT",
            "r5",
        ))),
    ]);
    let step = InputBridgeStep::AfterDown;
    for (index, (word, cancelled_by, class, problem)) in [
        (
            InputBridgeFailureWord::Cancelled,
            Some(InputBridgeCancelWord::FocusChanged),
            InputBridgeTouchClass::Lifted,
            InputBridgeTouchProblem::GestureCancelled,
        ),
        (
            InputBridgeFailureWord::RejectedL3,
            None,
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::TouchRejected,
        ),
        (
            InputBridgeFailureWord::RequestFailed,
            None,
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::RequestFailed,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let end = once(&launcher, &swipe);
        let expected =
            InputBridgeTouchFailure::answered(step, InputBridgeFailure { word, cancelled_by });
        assert_eq!(end.result, Err(expected));
        assert_eq!((expected.class, expected.problem), (class, problem));
        assert_eq!(end.closing, None);
        assert_eq!(launcher.ended_by_runtime(index), None);
        assert_eq!(
            launcher.lines(index),
            [
                bind_line("r1"),
                down_line("r2", (300, 1150)),
                move_line("r3", (400, 1150)),
                move_line("r4", (500, 1150)),
                move_line("r5", (600, 1150)),
            ]
        );
    }

    let tapped = |up: Reply| {
        Script::session(vec![
            Reply::done(samples::BOUND, "r1"),
            Reply::done(samples::DOWN_DONE, "r2"),
            up,
        ])
    };
    let still_down = answer(samples::UP_DONE, "r3")
        .replace("\"active_pointer_count\":0", "\"active_pointer_count\":1");
    let launcher = ScriptedLauncher::with(vec![
        tapped(Reply::Silent),
        tapped(Reply::done(samples::UP_DONE, "r7")),
        tapped(Reply::Line {
            after: ANSWER_AFTER,
            line: still_down,
        }),
        Script::session(vec![
            Reply::done(samples::BOUND, "r1"),
            Reply::LineThenEnd {
                after: ANSWER_AFTER,
                line: answer(samples::DOWN_DONE, "r2"),
                then: ms(300),
                exit: 1,
            },
        ]),
    ]);
    let cases = [
        (
            failure(
                step,
                InputBridgeTouchProblem::NoAnswerInTime,
                child(InputBridgeChildProblem::NoAnswerInTime),
            ),
            Some(ms(2_773)),
            3,
            None,
        ),
        (
            failure(
                step,
                InputBridgeTouchProblem::AnswerUnreadable,
                Some(InputBridgeProblem::Unreadable(
                    InputBridgeUnreadable::IdMismatch,
                )),
            ),
            Some(ms(785)),
            3,
            None,
        ),
        (
            failure(step, InputBridgeTouchProblem::StillPressed, None),
            None,
            3,
            None,
        ),
        (
            failure(
                step,
                InputBridgeTouchProblem::SessionEnded,
                child(InputBridgeChildProblem::RequestNotWritten),
            ),
            Some(ms(1_023)),
            2,
            Some(1_500),
        ),
    ];
    for (index, (expected, ended_by_runtime, sent, held)) in cases.into_iter().enumerate() {
        let gesture = match held {
            Some(hold_ms) => InputBridgeGesture::LongTap {
                at: (540, 1150),
                hold_ms,
            },
            None => tap(540, 1150),
        };
        let end = once(&launcher, &gesture);
        assert_eq!(end.result, Err(expected), "case {index}");
        assert_eq!(expected.class, InputBridgeTouchClass::Unknown);
        assert_eq!(end.closing, None, "case {index}");
        assert_eq!(
            launcher.ended_by_runtime(index),
            ended_by_runtime,
            "case {index}"
        );
        assert_eq!(launcher.lines(index).len(), sent, "case {index}");
    }
}

/// The coordinator's rulings of 12-06, 25: an ask known to have pressed nothing after a hello the
/// Runtime read is asked again by a new session that binds again, each started after the last
/// ended; two binds refused and the third done is done, with two records (asks 2 and 3, each the
/// failed ask's cause); three refused end with the third's failure and no fourth ask; a hello whose
/// input was not available then a tap done is done after one record.
#[test]
fn ib_s1a_6_an_ask_that_pressed_nothing_after_a_hello_is_asked_again_up_to_three() {
    let refused = || {
        Script::session(vec![Reply::failed(answer(
            samples::BIND_REQUEST_FAILED,
            "r1",
        ))])
    };
    let unavailable = Script::starting(Start::Hello {
        at: HELLO_AT,
        line: samples::HELLO.replace("\"input_available\":true", "\"input_available\":false"),
    });
    let launcher = ScriptedLauncher::with(vec![
        refused(),
        refused(),
        gesture_session(0),
        refused(),
        refused(),
        refused(),
        unavailable,
        gesture_session(0),
    ]);
    let source = source(&launcher);
    let bind_refused = InputBridgeTouchFailure::answered(
        InputBridgeStep::BeforeDown,
        InputBridgeFailure {
            word: InputBridgeFailureWord::RequestFailed,
            cancelled_by: None,
        },
    );

    let end = inputbridge_gesture(&source, PACKAGE, PORTRAIT, &tap(540, 1150));
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        end.asked_again,
        [
            InputBridgeAskedAgain {
                attempts: 2,
                failure: bind_refused,
            },
            InputBridgeAskedAgain {
                attempts: 3,
                failure: bind_refused,
            },
        ]
    );
    for index in 0..2 {
        assert_eq!(launcher.lines(index), [bind_line("r1")]);
        assert_eq!(launcher.ended_by_runtime(index), None);
    }
    assert_eq!(
        launcher.lines(2),
        [
            bind_line("r1"),
            down_line("r2", (540, 1150)),
            up_line("r3", (540, 1150)),
        ]
    );

    let end = inputbridge_gesture(&source, PACKAGE, PORTRAIT, &tap(540, 1150));
    assert_eq!(end.result, Err(bind_refused));
    assert_eq!(end.asked_again.len(), 2);
    assert_eq!(launcher.launches(), 6, "no fourth ask");

    let end = inputbridge_gesture(&source, PACKAGE, PORTRAIT, &tap(540, 1150));
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        end.asked_again,
        [InputBridgeAskedAgain {
            attempts: 2,
            failure: failure(
                InputBridgeStep::BeforeDown,
                InputBridgeTouchProblem::InputUnavailable,
                Some(InputBridgeProblem::InputUnavailable),
            ),
        }]
    );
    assert_eq!(launcher.launches(), 8);
    assert!(launcher.each_after_the_last_ended());
}

/// The coordinator's rulings of 12-06, 25 and 30: not asked again: no hello in time, a child that
/// ended by itself with no hello, a hello that cannot be read, REJECTED_L3 at the bind or the down,
/// a frame of another size, a point outside the frame (no session at all), a down cancelled, an up
/// past its wait, and a bind past its wait whose child's end could not be confirmed. A gesture that
/// has used more than its bound when an ask fails asks no more: two binds past their wait after a
/// hello at 2.5 s each use 4.5 s, so the second ask (9 s in all) is the last.
#[test]
fn ib_s1a_7_some_asks_are_never_asked_again_and_none_past_the_gestures_time() {
    let bound_then =
        |second: Reply| Script::session(vec![Reply::done(samples::BOUND, "r1"), second]);
    let launcher = ScriptedLauncher::with(vec![
        Script::starting(Start::Silent),
        Script::starting(Start::End {
            at: ms(400),
            exit: 1,
        }),
        Script::starting(Start::Hello {
            at: HELLO_AT,
            line: samples::HELLO.replace(r"inputbridge\/1", r"inputbridge\/2"),
        }),
        Script::session(vec![Reply::failed(failing(
            "REJECTED_L3",
            "NEUTRAL-TEXT",
            "r1",
        ))]),
        bound_then(Reply::failed(answer(samples::DOWN_REJECTED, "r2"))),
        Script::session(vec![Reply::done(samples::BOUND, "r1")]),
        bound_then(Reply::failed(failing(
            "CANCELLED",
            "L1_CANCELLED: FOCUS_CHANGED",
            "r2",
        ))),
        Script::session(vec![
            Reply::done(samples::BOUND, "r1"),
            Reply::done(samples::DOWN_DONE, "r2"),
            Reply::Silent,
        ]),
        Script::session(vec![Reply::Silent]).unconfirmed(),
    ]);
    let phone = source(&launcher);
    let mut launches = 0;
    for (index, frame) in [
        PORTRAIT, PORTRAIT, PORTRAIT, PORTRAIT, PORTRAIT, LANDSCAPE, PORTRAIT, PORTRAIT, PORTRAIT,
    ]
    .into_iter()
    .enumerate()
    {
        let end = inputbridge_gesture(&phone, PACKAGE, frame, &tap(540, 1000));
        assert!(end.result.is_err(), "case {index}");
        assert!(end.asked_again.is_empty(), "case {index}");
        launches += 1;
        assert_eq!(launcher.launches(), launches, "case {index}");
    }
    // The last: a bind past its wait whose child could not be ended.
    let state = launcher.state(8);
    assert_eq!(lock(&state).end_failed_at, Some(ms(2_699)));

    // A point outside the frame: no session.
    for at in [(1080, 100), (100, 2460), (-1, 5), (5, -1)] {
        let end = inputbridge_gesture(&phone, PACKAGE, PORTRAIT, &tap(at.0, at.1));
        assert_eq!(
            end.result,
            Err(failure(
                InputBridgeStep::BeforeDown,
                InputBridgeTouchProblem::PointOutside,
                None,
            ))
        );
    }
    assert_eq!(launcher.launches(), launches);

    // Past the gesture's time.
    let slow = || Script {
        replies: vec![Reply::Silent],
        ..Script::starting(Start::Hello {
            at: ms(2_500),
            line: samples::HELLO.to_owned(),
        })
    };
    let launcher = ScriptedLauncher::with(vec![slow(), slow(), slow()]);
    let runtime = InputBridgeBounds::runtime();
    assert_eq!(runtime.ask_waits, [ms(200), ms(400)]);
    assert_eq!(runtime.ask_again_within, ms(8_000));
    let end = inputbridge_gesture(&source(&launcher), PACKAGE, PORTRAIT, &tap(540, 1150));
    let past_wait = failure(
        InputBridgeStep::BeforeDown,
        InputBridgeTouchProblem::NoAnswerInTime,
        child(InputBridgeChildProblem::NoAnswerInTime),
    );
    assert_eq!(end.result, Err(past_wait));
    assert_eq!(
        end.asked_again,
        [InputBridgeAskedAgain {
            attempts: 2,
            failure: past_wait,
        }]
    );
    assert_eq!(launcher.launches(), 2);
    assert_eq!(launcher.ended_by_runtime(0), Some(ms(4_500)));
}

/// The coordinator's rulings of 12-06, 24 and 26: the waits are 3 s for a hello, 2 s for an
/// answer and 3 s for the end after the input is closed. A close past its wait after an up done
/// leaves the gesture done, the child ended at 3 s after the close, its cause kept apart; a child
/// whose end cannot be confirmed leaves the gesture done with its resources unconfirmed, and a
/// hello past its wait whose child cannot be ended pressed nothing, its resources unconfirmed;
/// another exit than 0 after a close is kept apart and changes nothing.
#[test]
fn ib_s1a_8_each_wait_is_bounded_and_the_close_changes_no_result() {
    let runtime = InputBridgeBounds::runtime();
    assert_eq!(
        (runtime.hello_wait, runtime.answer_wait, runtime.close_wait),
        (ms(3_000), ms(2_000), ms(3_000))
    );
    let never_closing = || Script {
        on_close: None,
        ..gesture_session(0)
    };
    let launcher = ScriptedLauncher::with(vec![
        never_closing(),
        never_closing().unconfirmed(),
        Script::starting(Start::Silent).unconfirmed(),
        Script {
            on_close: Some((CLOSE_AFTER, 3)),
            ..gesture_session(0)
        },
    ]);
    let source = source(&launcher);

    let end = inputbridge_gesture(&source, PACKAGE, PORTRAIT, &tap(540, 1150));
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        end.closing,
        Some(InputBridgeClosing::Refused(InputBridgeProblem::Child(
            InputBridgeChildProblem::NoAnswerInTime
        )))
    );
    assert!(end.unconfirmed.is_none());
    assert_eq!(launcher.ended_by_runtime(0), Some(ms(785) + ms(3_000)));

    let end = inputbridge_gesture(&source, PACKAGE, PORTRAIT, &tap(540, 1150));
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        end.closing,
        Some(InputBridgeClosing::Refused(InputBridgeProblem::Child(
            InputBridgeChildProblem::NotEnded
        )))
    );
    assert_eq!(
        end.unconfirmed
            .expect("the child's end unconfirmed")
            .resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );

    let end = inputbridge_gesture(&source, PACKAGE, PORTRAIT, &tap(540, 1150));
    assert_eq!(
        end.result,
        Err(failure(
            InputBridgeStep::BeforeDown,
            InputBridgeTouchProblem::NotEnded,
            child(InputBridgeChildProblem::NotEnded),
        ))
    );
    assert!(end.asked_again.is_empty());
    assert!(end.unconfirmed.is_some());
    assert_eq!(lock(&launcher.state(2)).end_failed_at, Some(ms(3_000)));

    let end = inputbridge_gesture(&source, PACKAGE, PORTRAIT, &tap(540, 1150));
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        end.closing,
        Some(InputBridgeClosing::ExitUnexpected { exit: 3 })
    );
    assert_eq!(launcher.launches(), 4);
}

/// The coordinator's rulings of 12-06, 5 and 27: a bind answers the bound screen's size and its
/// rotation, 0 to 3; another rotation, or none, is unreadable; a bound screen of another size than
/// the frame's sends no down (`FrameStale`, the session closed, not ended); a point outside the
/// frame starts no session, the last pixel inside it does.
#[test]
fn ib_s1a_9_the_bound_screen_is_the_frames_and_every_point_lies_in_it() {
    let id = InputBridgeRequestId::numbered(1);
    let bound = answer(samples::BOUND, "r1");
    assert_eq!(
        read_inputbridge_bind_answer(bound.as_bytes(), &id, PACKAGE),
        Ok(InputBridgeAnswer::Done(InputBridgeBound {
            width: 1080,
            height: 2460,
            rotation: 0,
        }))
    );
    for (rotation, read) in [
        (
            "\"rotation\":1",
            Ok(InputBridgeAnswer::Done(InputBridgeBound {
                width: 1080,
                height: 2460,
                rotation: 1,
            })),
        ),
        (
            "\"rotation\":3",
            Ok(InputBridgeAnswer::Done(InputBridgeBound {
                width: 1080,
                height: 2460,
                rotation: 3,
            })),
        ),
        (
            "\"rotation\":4",
            Err(InputBridgeUnreadable::MemberInvalid { member: "rotation" }),
        ),
        (
            "\"rotation\":-1",
            Err(InputBridgeUnreadable::MemberInvalid { member: "rotation" }),
        ),
        (
            "\"turned\":0",
            Err(InputBridgeUnreadable::MemberMissing { member: "rotation" }),
        ),
    ] {
        let line = bound.replace("\"rotation\":0", rotation);
        assert_eq!(
            read_inputbridge_bind_answer(line.as_bytes(), &id, PACKAGE),
            read,
            "{rotation}"
        );
    }
    assert_eq!(
        read_inputbridge_bind_answer(bound.as_bytes(), &id, "com.example.other"),
        Err(InputBridgeUnreadable::PackageMismatch)
    );

    let launcher = ScriptedLauncher::with(vec![
        Script::session(vec![Reply::done(samples::BOUND, "r1")]),
        gesture_session(0),
    ]);
    let source = source(&launcher);
    let end = inputbridge_gesture(&source, PACKAGE, LANDSCAPE, &tap(540, 1000));
    assert_eq!(
        end.result,
        Err(failure(
            InputBridgeStep::BeforeDown,
            InputBridgeTouchProblem::FrameStale,
            None,
        ))
    );
    assert_eq!(end.closing, None);
    assert_eq!(launcher.lines(0), [bind_line("r1")]);
    assert_eq!(launcher.ended_by_runtime(0), None);

    for gesture in [
        tap(1080, 0),
        tap(0, 2460),
        InputBridgeGesture::Swipe {
            from: (100, 100),
            to: (100, 2460),
            duration_ms: 100,
        },
        InputBridgeGesture::LongTap {
            at: (-1, 0),
            hold_ms: 500,
        },
    ] {
        assert_eq!(
            inputbridge_gesture(&source, PACKAGE, PORTRAIT, &gesture).result,
            Err(failure(
                InputBridgeStep::BeforeDown,
                InputBridgeTouchProblem::PointOutside,
                None,
            )),
            "{gesture:?}"
        );
    }
    assert_eq!(launcher.launches(), 1);
    assert_eq!(
        inputbridge_gesture(&source, PACKAGE, PORTRAIT, &tap(1079, 2459)).result,
        Ok(())
    );
    assert_eq!(launcher.launches(), 2);
}

/// The coordinator's rulings of 12-06, 10 and 23: a failing answer is read by its `code` alone:
/// the three words, each the samples' or of their shape; CANCELLED keeps the word after
/// `L1_CANCELLED: ` only when it is a known one; another word, no `code` or one that is no text,
/// and an answer of another `id` are unreadable.
#[test]
fn ib_s1a_10_a_failing_answer_is_read_by_its_known_words_alone() {
    let id = InputBridgeRequestId::numbered(2);
    let read = |line: &str| read_inputbridge_touch_answer(line.as_bytes(), &id);
    let failed = |word, cancelled_by| {
        Ok::<_, InputBridgeUnreadable>(InputBridgeAnswer::<InputBridgeDispatch>::Failed(
            InputBridgeFailure { word, cancelled_by },
        ))
    };
    assert_eq!(
        read(&answer(samples::DOWN_REJECTED, "r2")),
        failed(InputBridgeFailureWord::RejectedL3, None)
    );
    assert_eq!(
        read(&answer(samples::MOVE_CANCELLED, "r2")),
        failed(
            InputBridgeFailureWord::Cancelled,
            Some(InputBridgeCancelWord::FocusChanged)
        )
    );
    assert_eq!(
        read(&answer(samples::DOWN_DONE, "r2")),
        Ok(InputBridgeAnswer::Done(InputBridgeDispatch {
            active_pointer_count: 1
        }))
    );
    assert_eq!(
        read_inputbridge_bind_answer(
            answer(samples::BIND_REQUEST_FAILED, "r2").as_bytes(),
            &id,
            PACKAGE
        ),
        Ok(InputBridgeAnswer::Failed(InputBridgeFailure {
            word: InputBridgeFailureWord::RequestFailed,
            cancelled_by: None,
        }))
    );
    for (error, cancelled_by) in [
        (
            "L1_CANCELLED: LAYOUT_CHANGED",
            Some(InputBridgeCancelWord::LayoutChanged),
        ),
        (
            "L1_CANCELLED: TOUCH_MAPPER_DORMANT",
            Some(InputBridgeCancelWord::TouchMapperDormant),
        ),
        ("L1_CANCELLED: NEUTRAL_NEW_WORD", None),
        ("L1_CANCELLED: focus_changed", None),
        ("FOCUS_CHANGED", None),
        ("", None),
    ] {
        assert_eq!(
            read(&failing("CANCELLED", error, "r2")),
            failed(InputBridgeFailureWord::Cancelled, cancelled_by),
            "{error}"
        );
    }
    assert_eq!(
        read(r#"{"ok":false,"level":"ERROR","code":"CANCELLED","id":"r2"}"#),
        failed(InputBridgeFailureWord::Cancelled, None)
    );
    for (line, unreadable) in [
        (
            failing("QUARANTINED_L4", "NEUTRAL-TEXT", "r2"),
            InputBridgeUnreadable::WordUnknown { member: "code" },
        ),
        (
            failing("rejected_l3", "NEUTRAL-TEXT", "r2"),
            InputBridgeUnreadable::WordUnknown { member: "code" },
        ),
        (
            r#"{"ok":false,"level":"ERROR","error":"NEUTRAL-TEXT","id":"r2"}"#.to_owned(),
            InputBridgeUnreadable::FailureShapeUnknown,
        ),
        (
            r#"{"ok":false,"level":"ERROR","code":2,"error":"NEUTRAL-TEXT","id":"r2"}"#.to_owned(),
            InputBridgeUnreadable::FailureShapeUnknown,
        ),
        (
            failing("REJECTED_L3", "NEUTRAL-TEXT", "r1"),
            InputBridgeUnreadable::IdMismatch,
        ),
        (
            r#"{"ok":false,"level":"ERROR","code":"REJECTED_L3","error":"NEUTRAL-TEXT"}"#
                .to_owned(),
            InputBridgeUnreadable::MemberMissing { member: "id" },
        ),
    ] {
        assert_eq!(read(&line), Err(unreadable), "{line}");
    }
    assert_eq!(
        InputBridgeFailureWord::ALL.map(InputBridgeFailureWord::spelling),
        ["REQUEST_FAILED", "REJECTED_L3", "CANCELLED"]
    );
}

/// The coordinator's rulings of 12-06, 10 and 23: no text of a failing answer (its `error`, its
/// `level`), no unknown word and no standard error of a child is in any result: not in a gesture's
/// end with its asks again, not in a reader's answer, not in a self-check's.
#[test]
fn ib_s1a_11_no_text_of_the_device_reaches_any_results_debug() {
    let texts = [
        "IllegalStateException",
        "focused window",
        "AdmissionFailure",
        "outside the supported range",
        "L1_CANCELLED",
        "L3_REJECTED",
        "ERROR",
        "NEUTRAL-ERROR-TEXT",
        "NEUTRAL_UNKNOWN_CODE",
        "NEUTRAL-STDERR-437-S1A",
        "Try again",
    ];
    let refused = || {
        Script::session(vec![Reply::failed(answer(
            samples::BIND_REQUEST_FAILED,
            "r1",
        ))])
    };
    let launcher = ScriptedLauncher::with(vec![
        refused(),
        refused(),
        refused(),
        Script::session(vec![
            Reply::done(samples::BOUND, "r1"),
            Reply::failed(answer(samples::DOWN_REJECTED, "r2")),
        ]),
        Script::session(vec![
            Reply::done(samples::BOUND, "r1"),
            Reply::done(samples::DOWN_DONE, "r2"),
            Reply::failed(answer(samples::MOVE_CANCELLED, "r3")),
        ]),
        Script::session(vec![Reply::failed(failing(
            "NEUTRAL_UNKNOWN_CODE",
            "NEUTRAL-ERROR-TEXT",
            "r1",
        ))]),
        Script {
            errors: b"java.io.IOException: Try again\n".to_vec(),
            ..Script::starting(Start::End {
                at: ms(400),
                exit: 1,
            })
        },
        Script::once(format!(
            "{}{}",
            samples::HANDSETS[0][0]
                .replace("\"state\":\"ACTIVE\"", "\"state\":\"FAILED_QUARANTINED\""),
            marker(0)
        )),
    ]);
    let source = source(&launcher);
    let swipe = InputBridgeGesture::Swipe {
        from: (300, 1150),
        to: (800, 1150),
        duration_ms: 80,
    };
    // Three binds refused (two asks again), a down refused, a move cancelled, and a bind answered
    // with an unknown word asked again of a child that ended with its standard error.
    let mut seen = Vec::new();
    for gesture in [tap(540, 1150), tap(540, 1150), swipe, tap(540, 1150)] {
        let end = inputbridge_gesture(&source, PACKAGE, PORTRAIT, &gesture);
        assert!(end.result.is_err());
        seen.push(format!("{end:?}"));
    }
    seen.push(format!("{:?}", inputbridge_self_check(&source)));
    let id = InputBridgeRequestId::numbered(1);
    for sample in [
        samples::BIND_REQUEST_FAILED,
        samples::DOWN_REJECTED,
        samples::MOVE_CANCELLED,
    ] {
        let line = answer(sample, "r1");
        seen.push(format!(
            "{:?}",
            read_inputbridge_touch_answer(line.as_bytes(), &id)
        ));
        seen.push(format!(
            "{:?}",
            read_inputbridge_bind_answer(line.as_bytes(), &id, PACKAGE)
        ));
    }
    for text in texts {
        for debug in &seen {
            assert!(!debug.contains(text), "{text} in {debug}");
        }
    }
    assert_eq!(launcher.launches(), 8);
}

/// The coordinator's rulings of 12-06, 29: the open's self-check runs the policy's, the controlled
/// root's and the touch channel's status in that order, each one adb shell command of the set; the
/// six phones' answers, their identifiers replaced, each one line ending with CRLF, all pass, the
/// readings kept (`bound` true, `suspended` false); `bound` false and `suspended` true hold nothing
/// back.
#[test]
fn ib_s1a_12_the_six_phones_status_answers_pass_the_self_check() {
    let mut scripts = Vec::new();
    for answers in samples::HANDSETS {
        for status in answers {
            assert!(status.ends_with("}\r\n"), "one CRLF-ended line");
            assert_eq!(status.matches('\n').count(), 1);
            scripts.push(Script::once(format!("{status}{}", marker(0))));
        }
    }
    let touch = samples::HANDSETS[5][2]
        .replace("\"bound\":true", "\"bound\":false")
        .replace("\"suspended\":false", "\"suspended\":true");
    scripts.extend([
        Script::once(format!("{}{}", samples::HANDSETS[5][0], marker(0))),
        Script::once(format!("{}{}", samples::HANDSETS[5][1], marker(0))),
        Script::once(format!("{touch}{}", marker(0))),
    ]);
    let launcher = ScriptedLauncher::with(scripts);
    let source = source(&launcher);
    let ready = |bound, suspended| InputBridgeReady {
        policy: Some(InputBridgePolicyStatus {
            state: InputBridgePolicyState::Active,
        }),
        adb_root: Some(InputBridgeAdbRootStatus {
            status: InputBridgeAdbRootState::Off,
            enabled: false,
            unscoped_shell_root_granted: false,
        }),
        touch: Some(InputBridgeTouchCheck {
            status: InputBridgeTouchStatus {
                status: InputBridgeTouchState::Ok,
                l4_quarantined: false,
                display_calibrated: true,
            },
            broker_quarantined: false,
            bound: Some(bound),
            suspended: Some(suspended),
        }),
        notes: Vec::new(),
    };
    for handset in 0..samples::HANDSETS.len() {
        assert_eq!(
            inputbridge_self_check(&source).expect("ready"),
            ready(true, false),
            "handset {}",
            handset + 1
        );
    }
    assert_eq!(
        inputbridge_self_check(&source).expect("ready"),
        ready(false, true)
    );
    let serial = serial();
    for index in 0..launcher.launches() {
        let command = [
            InputBridgeCommand::PolicyStatus,
            InputBridgeCommand::AdbRootStatus,
            InputBridgeCommand::TouchStatus,
        ][index % 3];
        assert_eq!(launcher.arguments(index), command.adb_arguments(&serial));
    }
    assert_eq!(launcher.launches(), 21);
}

/// Workflow #515 ACIPB-T4 (the owner's ruling: whether this backend is used is its handshake's
/// alone), over S1a's checks: the touch channel quarantined by the kernel or the broker each still
/// fail with their own cause, after all three commands; every other check of S1a lets the phone
/// pass, runs all three commands and is noted in its own word: the policy OFF; the controlled root
/// ACTIVE, enabled, or with an unscoped root granted (one word, `RootNotOff`); the display not
/// calibrated; another `schema` of each answer, or none (read all the same); another touch status
/// word, an answer of a command that exited 1, and a child that never ends (ended past its wait,
/// its end confirmed).
#[test]
fn ib_s1a_13_a_quarantine_has_its_own_cause_and_every_other_check_is_noted() {
    use super::check::InputBridgeCheckNote as Note;
    let [policy, root, touch] = samples::HANDSETS[0];
    let output = |status: String| Script::once(format!("{status}{}", marker(0)));
    let three = |policy: String, root: String, touch: String| {
        vec![output(policy), output(root), output(touch)]
    };
    let as_sampled = |touch: String| three(policy.to_owned(), root.to_owned(), touch);
    let refused = [
        (
            as_sampled(touch.replace("\"l4_quarantined\":false", "\"l4_quarantined\":true")),
            InputBridgeCheckProblem::TouchQuarantined,
        ),
        (
            as_sampled(touch.replace(
                "\"broker_quarantined\":false",
                "\"broker_quarantined\":true",
            )),
            InputBridgeCheckProblem::BrokerQuarantined,
        ),
    ];
    for (index, (scripts, problem)) in refused.into_iter().enumerate() {
        let launcher = ScriptedLauncher::with(scripts);
        let refused = inputbridge_self_check(&source(&launcher)).expect_err("not ready");
        assert_eq!(refused.problem, problem, "case {index}");
        assert!(refused.notes.is_empty(), "case {index}");
        assert!(refused.unconfirmed.is_none(), "case {index}");
        assert_eq!(launcher.launches(), 3, "case {index}");
    }

    let unreadable = |command, cause| Note::Unanswered {
        command,
        problem: InputBridgeProblem::Unreadable(cause),
    };
    let noted = [
        (
            three(
                policy.replace("\"state\":\"ACTIVE\"", "\"state\":\"OFF\""),
                root.to_owned(),
                touch.to_owned(),
            ),
            Note::PolicyNotActive,
        ),
        (
            three(
                policy.to_owned(),
                root.replace("\"status\":\"OFF\"", "\"status\":\"ACTIVE\""),
                touch.to_owned(),
            ),
            Note::RootNotOff,
        ),
        (
            three(
                policy.to_owned(),
                root.replace("\"enabled\":false", "\"enabled\":true"),
                touch.to_owned(),
            ),
            Note::RootNotOff,
        ),
        (
            three(
                policy.to_owned(),
                root.replace(
                    "\"unscoped_shell_root_granted\":false",
                    "\"unscoped_shell_root_granted\":true",
                ),
                touch.to_owned(),
            ),
            Note::RootNotOff,
        ),
        (
            as_sampled(touch.replace(
                "\"display_calibrated\":true",
                "\"display_calibrated\":false",
            )),
            Note::DisplayNotCalibrated,
        ),
        (
            three(
                policy.replace(
                    r"example-ordinary-policy-status\/2",
                    r"example-ordinary-policy-status\/3",
                ),
                root.to_owned(),
                touch.to_owned(),
            ),
            Note::SchemaOther {
                command: InputBridgeCommand::PolicyStatus,
            },
        ),
        (
            three(
                policy.to_owned(),
                root.replace(
                    "inputbridge-adb-root-status/1",
                    "inputbridge-adb-root-status/2",
                ),
                touch.to_owned(),
            ),
            Note::SchemaOther {
                command: InputBridgeCommand::AdbRootStatus,
            },
        ),
        (
            as_sampled(touch.replace("inputbridge-touch-status/2", "inputbridge-touch-status/3")),
            Note::SchemaOther {
                command: InputBridgeCommand::TouchStatus,
            },
        ),
        (
            as_sampled(touch.replace("\"schema\":", "\"scheme\":")),
            Note::SchemaOther {
                command: InputBridgeCommand::TouchStatus,
            },
        ),
        (
            as_sampled(touch.replace("\"status\":\"OK\"", "\"status\":\"QUARANTINED_L4\"")),
            unreadable(
                InputBridgeCommand::TouchStatus,
                InputBridgeUnreadable::WordUnknown { member: "status" },
            ),
        ),
        (
            vec![
                Script::once(format!("{policy}{}", marker(1))),
                output(root.to_owned()),
                output(touch.to_owned()),
            ],
            unreadable(
                InputBridgeCommand::PolicyStatus,
                InputBridgeUnreadable::ExitNotZero { exit: 1 },
            ),
        ),
        (
            vec![
                Script::starting(Start::Once {
                    output: Vec::new(),
                    ends: false,
                }),
                output(root.to_owned()),
                output(touch.to_owned()),
            ],
            Note::Unanswered {
                command: InputBridgeCommand::PolicyStatus,
                problem: InputBridgeProblem::Child(InputBridgeChildProblem::NoAnswerInTime),
            },
        ),
    ];
    for (index, (scripts, note)) in noted.into_iter().enumerate() {
        let launcher = ScriptedLauncher::with(scripts);
        let ready = inputbridge_self_check(&source(&launcher)).expect("ready");
        assert_eq!(ready.notes, [note], "case {index}");
        assert_eq!(launcher.launches(), 3, "case {index}");
    }
}

/// The coordinator's ruling on PR 2094: the policy's `schema` is known by its ending,
/// `ordinary-policy-status/2`, its prefix the device module's own and never read: with any prefix,
/// or none, it is known, and a whole self-check passes with one, nothing noted; the controlled
/// root's and the touch channel's are known whole. Workflow #515 ACIPB-T4: another (another
/// version, another name before the version, a prefix before a whole one, none) is said to be
/// another, and the answer is read all the same.
#[test]
fn ib_s1a_14_a_schema_is_known_by_the_policys_ending_or_whole_and_another_is_read_all_the_same() {
    let [policy, root, touch] = samples::HANDSETS[0];
    let sampled = r#""schema":"example-ordinary-policy-status\/2""#;
    assert!(policy.contains(sampled));
    let with = |schema: &str| {
        format!(
            "{}{}",
            policy.replace(sampled, &format!(r#""schema":"{schema}""#)),
            marker(0)
        )
    };
    let active = Ok::<_, InputBridgeUnreadable>(InputBridgePolicyStatus {
        state: InputBridgePolicyState::Active,
    });
    for (schema, known) in [
        (r"example-ordinary-policy-status\/2", true),
        (r"neutral-ordinary-policy-status\/2", true),
        ("x1-ordinary-policy-status/2", true),
        ("ordinary-policy-status/2", true),
        (r"example-ordinary-policy-status\/3", false),
        (r"example-ordinary-policy-status\/20", false),
        ("example-ordinary-policy-status/2.0", false),
        (r"example-special-policy-status\/2", false),
        (r"example-ordinary-policy-state\/2", false),
        ("example-ordinary-policy-status", false),
        ("", false),
    ] {
        let read = read_inputbridge_policy_check(with(schema).as_bytes()).expect("read");
        assert_eq!(
            (read.schema_known, read.reading),
            (known, active),
            "{schema}"
        );
    }

    let output = |status: String| format!("{status}{}", marker(0));
    for (answer, known) in [
        (root.to_owned(), true),
        (
            root.replace(
                "\"inputbridge-adb-root-status/1\"",
                "\"example-inputbridge-adb-root-status/1\"",
            ),
            false,
        ),
    ] {
        let read = read_inputbridge_adb_root_check(output(answer).as_bytes()).expect("read");
        assert_eq!(read.schema_known, known);
        assert_eq!(
            read.reading.map(|root| root.status),
            Ok(InputBridgeAdbRootState::Off)
        );
    }
    for (answer, known) in [
        (touch.to_owned(), true),
        (
            touch.replace(
                "\"inputbridge-touch-status/2\"",
                "\"example-inputbridge-touch-status/2\"",
            ),
            false,
        ),
    ] {
        let read = read_inputbridge_touch_check(output(answer).as_bytes()).expect("read");
        assert_eq!(read.schema_known, known);
        assert_eq!(
            read.reading.map(|touch| touch.status.status),
            Ok(InputBridgeTouchState::Ok)
        );
    }

    let launcher = ScriptedLauncher::with(vec![
        Script::once(with(r"neutral-ordinary-policy-status\/2")),
        Script::once(output(root.to_owned())),
        Script::once(output(touch.to_owned())),
    ]);
    let ready = inputbridge_self_check(&source(&launcher)).expect("ready");
    assert_eq!(
        ready.policy.map(|policy| policy.state),
        Some(InputBridgePolicyState::Active)
    );
    assert!(ready.notes.is_empty());
    assert_eq!(launcher.launches(), 3);
}
