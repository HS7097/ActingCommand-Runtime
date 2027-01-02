// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 3 to 7, 9, 10, 19, 21 to 32
// and 36). adb is scripted as a child behind S0's launcher (`InputBridgeLauncher`); each scripted
// child keeps its own time, which only the Runtime's waits for a line and its pauses move on, and
// says each line at its time: a session's hello when its own time reaches it, each answer some
// time after the request it answers was written, its exit marker and its end when its input is
// closed or after an answer whose connection is closing. So no clock is read and nothing sleeps;
// the bounds are the Runtime's own, but for no wait between two asks. The answers and the status
// answers are the phones' own bytes with their identifiers replaced (`samples`, the coordinator's
// rulings of 12-06, 31); the serial is a neutral fake and no phone is named anywhere here.
//
// Workflow #515 ACIPB-T1A: the session speaks the module's protocol version 2: its hello, its
// handshake's ping, its answers and its exits are those of the samples of version 2, each answer
// under the id of the request it answers; a scripted session's close ends it as the module does,
// with 2 after a refusal it answered and 0 otherwise. Workflow #515 FREE-TOUCH: the module's touch
// is free: a gesture's session asks its `capabilities` where it bound, no frame carries a
// binding's generation, and the answers are the samples as the free touch prints them.

mod samples;
// Workflow #515 ACIPB-T1A: the gate of the session of protocol version 2 (exec gate map row
// "#515 ACIPB-T1A"), on this gate's scripted adb.
mod gate_515_acipb_t1a;
// Workflow #515 ACIPB-WIRE: the gate of the touch and capture backends `acipb` (exec gate map row
// "#515 ACIPB-WIRE"), on this gate's scripted adb.
mod gate_515_acipb_wire;
// Workflow #515 FREE-TOUCH: the gate of the module's free touch (exec gate map row "#515
// FREE-TOUCH"), on this gate's scripted adb.
mod gate_515_free_touch;
// Workflow #515 ACIPB-KEEP: the gate of the touch's kept session (exec gate map row "#515
// ACIPB-KEEP"), on this gate's scripted adb.
mod gate_515_acipb_keep;
// Since 0.12.206: the gate of a gesture on a named screen, with no frame, and of the screen's read
// (exec gate map row "live view press by screen"), on the kept session.
mod gate_screen_press;
// Workflow #515 S2b: the gate of the phone's clock (exec gate map row "#515 S2b"), on this gate's
// scripted adb.
mod gate_515_s2b;
// Workflow #515 S2c: the gate of the stream of frames (exec gate map row "#515 S2c"), on a scripted
// adb and scripted threads of its own.
mod gate_515_s2c;

use super::answer::{
    InputBridgeAdbRootState, InputBridgeAdbRootStatus, InputBridgeAnswer, InputBridgeCapabilities,
    InputBridgeConnection, InputBridgeDispatch, InputBridgeDisposition, InputBridgeFailure,
    InputBridgeFailureWord, InputBridgePolicyState, InputBridgePolicyStatus, InputBridgeRequestId,
    InputBridgeTouchCheck, InputBridgeTouchState, InputBridgeTouchStatus, InputBridgeUnreadable,
    read_inputbridge_adb_root_check, read_inputbridge_capabilities_answer,
    read_inputbridge_policy_check, read_inputbridge_touch_answer, read_inputbridge_touch_check,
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
/// What every scripted child writes on its standard error, which nothing may carry on.
const STDERR: &[u8] = b"NEUTRAL-STDERR-437-S1A";
/// The frame of the screen the samples' `SCREEN` answers (Workflow #515 FREE-TOUCH; the bind's
/// before), and the same turned.
const FRAME: InputBridgeFrameSize = InputBridgeFrameSize {
    width: 2400,
    height: 1080,
    rotation: None,
};
const TURNED: InputBridgeFrameSize = InputBridgeFrameSize {
    width: 1080,
    height: 2400,
    rotation: None,
};

const fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// The phones' own times (the samples of the sessions): a hello about 0.7 s after the start, an
/// answer some ten milliseconds after its request, the end about 0.9 s after the input was closed
/// and some 40 ms after an answer whose connection is closing.
const HELLO_AT: Duration = ms(699);
const ANSWER_AFTER: Duration = ms(12);
const CLOSE_AFTER: Duration = ms(887);
const FAILED_END_AFTER: Duration = ms(40);
/// When the handshake's ping is answered, `HELLO_AT` and `ANSWER_AFTER`: the `capabilities` go
/// then (Workflow #515 FREE-TOUCH; the bind before).
const SHAKEN_AT: Duration = ms(711);
/// The exits a scripted session's close ends it with, as the module's: after a refusal it
/// answered, and otherwise.
const REFUSED_EXIT: i32 = 2;
const DONE_EXIT: i32 = 0;

/// The answer `sample` under the `id` `id` (another than its request's, where a test needs one).
fn answer(sample: &str, id: &str) -> String {
    sample.replace("@ID@", id)
}

/// The line the shell ends a command of the set with.
fn marker(exit: i32) -> String {
    format!("ac_inputbridge_rc={exit}\n")
}

/// The `id` of the request `line`.
fn request_id(line: &str) -> String {
    serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|request| {
            request
                .get("id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .expect("a request with an id")
}

// ---- the scripted adb ----

/// What a scripted session does with one request.
#[derive(Clone)]
enum Reply {
    /// Answers `line` `after` the request, `@ID@` in it the request's own `id`.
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
    /// Answers nothing and its output ends `after` the request, with no exit marker.
    Gone { after: Duration },
    /// Answers nothing and goes on.
    Silent,
}

impl Reply {
    /// The sample `sample` answered under the request's id.
    fn done(sample: &str) -> Self {
        Self::Line {
            after: ANSWER_AFTER,
            line: sample.to_owned(),
        }
    }

    /// A failing answer `line` whose connection is closing: the module ends the session with
    /// `exit`.
    fn closing(line: &str, exit: i32) -> Self {
        Self::LineThenEnd {
            after: ANSWER_AFTER,
            line: line.to_owned(),
            then: FAILED_END_AFTER,
            exit,
        }
    }
}

/// How a scripted child begins.
enum Start {
    /// A session whose first line is `line` at `at` of its own time.
    Hello { at: Duration, line: String },
    /// A session that says `lines`, each at its time, then ends by itself at `end.0`, its exit
    /// marker `end.1` its last line: whatever it is asked.
    Lines {
        lines: Vec<(Duration, String)>,
        end: (Duration, i32),
    },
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
    /// When its input is closed: its end that long after, with that exit marker (`None`: as the
    /// module's, 2 after a refusal it answered, else 0); `None`: never.
    on_close: Option<(Duration, Option<i32>)>,
    end_confirmed: bool,
    errors: Vec<u8>,
}

impl Script {
    fn starting(start: Start) -> Self {
        Self {
            start,
            replies: Vec::new(),
            on_close: Some((CLOSE_AFTER, None)),
            end_confirmed: true,
            errors: STDERR.to_vec(),
        }
    }

    /// A session whose hello is the sample's, at the phones' time, its handshake's ping answered
    /// done, then answering `replies` in turn.
    fn session(replies: Vec<Reply>) -> Self {
        let mut answered = vec![Reply::done(samples::PONG)];
        answered.extend(replies);
        Self {
            replies: answered,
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

    /// The same, its close ending it with `exit` whatever it answered.
    fn closing_with(self, exit: i32) -> Self {
        Self {
            on_close: Some((CLOSE_AFTER, Some(exit))),
            ..self
        }
    }
}

/// A session of a gesture done: its `capabilities` (Workflow #515 FREE-TOUCH: the frame's screen;
/// its bind before), its down, `moves` moves and its up each answered done.
fn gesture_session(moves: usize) -> Script {
    let mut replies = vec![
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_DONE),
    ];
    replies.extend((0..moves).map(|_| Reply::done(samples::MOVE_DONE)));
    replies.push(Reply::done(samples::UP_DONE));
    Script::session(replies)
}

/// A session whose handshake another writer holds: the sample's hello, then the module's BUSY
/// line 1 ms later and its end with exit 2 1 ms after that, whatever it is asked.
fn busy_session() -> Script {
    Script::starting(Start::Lines {
        lines: vec![
            (HELLO_AT, samples::HELLO.to_owned()),
            (HELLO_AT + ms(1), samples::BUSY.to_owned()),
        ],
        end: (HELLO_AT + ms(2), 2),
    })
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
    on_close: Option<(Duration, Option<i32>)>,
    /// Whether it answered a refusal that kept its connection alive.
    refused: bool,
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
            let id = request_id(&line);
            self.written.push((self.now, line));
            if self.ends_at.is_some() {
                // A session that is ending answers nothing more.
                continue;
            }
            match self.replies.pop_front().unwrap_or(Reply::Silent) {
                Reply::Line { after, line } => {
                    self.refused |= line.contains(r#""ok":false"#);
                    self.pending
                        .push_back((self.now + after, line.replace("@ID@", &id).into_bytes()));
                }
                Reply::LineThenEnd {
                    after,
                    line,
                    then,
                    exit,
                } => {
                    let at = self.now + after;
                    self.pending
                        .push_back((at, line.replace("@ID@", &id).into_bytes()));
                    self.end_at(at + then, exit);
                }
                Reply::End { after, exit } => {
                    let at = self.now + after;
                    self.end_at(at, exit);
                }
                Reply::Gone { after } => self.ends_at = Some(self.now + after),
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
            let exit = exit.unwrap_or(if self.refused {
                REFUSED_EXIT
            } else {
                DONE_EXIT
            });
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
            Start::Lines {
                lines,
                end: (at, exit),
            } => {
                for (line_at, line) in lines {
                    state.pending.push_back((line_at, line.into_bytes()));
                }
                state.end_at(at, exit);
            }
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

/// One gesture through `source` on `frame` (Workflow #515 FREE-TOUCH: binding nothing).
fn gesture_on(
    source: &InputBridgeSource,
    frame: InputBridgeFrameSize,
    gesture: &InputBridgeGesture,
) -> InputBridgeGestureEnd {
    inputbridge_gesture(source, frame, gesture)
}

/// One gesture through `launcher`'s scripts on the samples' frame, asking none again.
fn once(launcher: &Arc<ScriptedLauncher>, gesture: &InputBridgeGesture) -> InputBridgeGestureEnd {
    gesture_on(&source_asking_once(launcher), FRAME, gesture)
}

// ---- the lines the Runtime sends ----

fn ping_line(id: &str) -> String {
    format!("{{\"id\":\"{id}\",\"cmd\":\"ping\"}}\n")
}

/// Workflow #515 FREE-TOUCH: the `capabilities` line a gesture's session sends in a bind's place
/// (and the touch's open after its handshake).
fn capabilities_line(id: &str) -> String {
    format!("{{\"id\":\"{id}\",\"cmd\":\"capabilities\"}}\n")
}

/// A frame `cmd` of the gesture `gesture`: contact 0 at `(x, y)` with `pressure`, and its
/// `pointer` when `pointer` is true (a down or an up). Workflow #515 FREE-TOUCH: no binding's
/// generation.
fn frame_line(
    id: &str,
    cmd: &str,
    gesture: &str,
    pointer: bool,
    (x, y): (i32, i32),
    pressure: u8,
) -> String {
    let pointer = if pointer { "\"pointer\":0," } else { "" };
    format!(
        "{{\"id\":\"{id}\",\"cmd\":\"{cmd}\",\"gesture_id\":\"{gesture}\",{pointer}\"points\":[{{\"id\":0,\"x\":{x},\"y\":{y},\"pressure\":{pressure}}}]}}\n"
    )
}

/// The frames of a session's first gesture, g1.
fn down_line(id: &str, point: (i32, i32)) -> String {
    frame_line(id, "down", "g1", true, point, 1)
}

fn move_line(id: &str, point: (i32, i32)) -> String {
    frame_line(id, "move", "g1", false, point, 1)
}

fn up_line(id: &str, point: (i32, i32)) -> String {
    frame_line(id, "up", "g1", true, point, 0)
}

/// The frames a gesture of `events` sends from its down, and when, on a session whose handshake
/// was answered at `SHAKEN_AT` and which answers each request `ANSWER_AFTER` later: the down when
/// the `capabilities` were answered, each later frame at its plan's time after the down's answer,
/// or at once after the answer before it when that time has passed; the up at the last point
/// reached.
fn planned_lines(events: &[SegmentedSwipeEvent]) -> Vec<(Duration, String)> {
    let screened_at = SHAKEN_AT + ANSWER_AFTER;
    let pressed_at = screened_at + ANSWER_AFTER;
    let mut lines = Vec::new();
    let mut after = Duration::ZERO;
    let mut answered = pressed_at;
    let mut last = (0, 0);
    let mut number = 3;
    for event in events {
        let id = format!("r{number}");
        match event {
            SegmentedSwipeEvent::Down(point) => {
                lines.push((screened_at, down_line(&id, *point)));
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

/// A failing answer read whose connection stays alive: `word` (`None`: none of the module's) and
/// its disposition.
fn refused(
    word: Option<InputBridgeFailureWord>,
    disposition: InputBridgeDisposition,
) -> InputBridgeFailure {
    InputBridgeFailure {
        word,
        disposition,
        connection: InputBridgeConnection::KeepAlive,
    }
}

/// The same, its connection closing.
fn closed_by(
    word: Option<InputBridgeFailureWord>,
    disposition: InputBridgeDisposition,
) -> InputBridgeFailure {
    InputBridgeFailure {
        connection: InputBridgeConnection::Closing,
        ..refused(word, disposition)
    }
}

// ---- the gate ----

/// The coordinator's rulings of 12-06, 4, 9, 27 and 28: a tap is one session: its hello read, then
/// (Workflow #515 ACIPB-T1A) the handshake's ping, (Workflow #515 FREE-TOUCH) the session's
/// `capabilities` in the bind's place, the down when they were answered, the up 50 ms after the
/// down's answer, each line as pinned here (each id once, each frame of the gesture's g1 and no
/// binding's generation), contact 0 pressing with 1 and lifting with 0, then its input closed and
/// its exit 0 read; nothing else is sent (no hello, no status). A long tap holds its press as long
/// as it is given. Both are done, with nothing asked again, nothing met at the close and nothing
/// left unconfirmed, and no child is ended by the Runtime.
#[test]
fn ib_s1a_1_a_tap_and_a_long_tap_send_their_lines_at_their_times_and_are_done() {
    let launcher = ScriptedLauncher::with(vec![gesture_session(0), gesture_session(0)]);
    let source = source(&launcher);

    let end = gesture_on(&source, FRAME, &tap(1200, 540));
    assert_eq!(end.result, Ok(()));
    assert!(end.asked_again.is_empty());
    assert_eq!(end.closing, None);
    assert!(end.unconfirmed.is_none());
    assert_eq!(
        launcher.written(0),
        [
            (
                ms(699),
                concat!(r#"{"id":"r1","cmd":"ping"}"#, "\n").to_owned()
            ),
            (
                ms(711),
                concat!(r#"{"id":"r2","cmd":"capabilities"}"#, "\n").to_owned()
            ),
            (
                ms(723),
                concat!(
                    r#"{"id":"r3","cmd":"down","gesture_id":"g1","pointer":0,"points":[{"id":0,"x":1200,"y":540,"pressure":1}]}"#,
                    "\n"
                )
                .to_owned()
            ),
            (
                ms(785),
                concat!(
                    r#"{"id":"r4","cmd":"up","gesture_id":"g1","pointer":0,"points":[{"id":0,"x":1200,"y":540,"pressure":0}]}"#,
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
        assert_eq!(state.now, ms(797) + CLOSE_AFTER);
    }

    let end = gesture_on(
        &source,
        FRAME,
        &InputBridgeGesture::LongTap {
            at: (100, 200),
            hold_ms: 1_500,
        },
    );
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        launcher.written(1),
        [
            (ms(699), ping_line("r1")),
            (ms(711), capabilities_line("r2")),
            (ms(723), down_line("r3", (100, 200))),
            (ms(735) + ms(1_500), up_line("r4", (100, 200))),
        ]
    );
    assert_eq!(launcher.launches(), 2);
    assert_eq!(launcher.ended_by_runtime(1), None);
}

/// The coordinator's rulings of 12-06, 3 and 28: a swipe is the existing plan of a plain swipe
/// and each drag its prepared plan, every move sent at its plan's time after the down's answer
/// (at once after the answer before it when that time has passed), the up at the last point;
/// nothing added to the path or the times. The samples' swipe, 300 to 800 in 80 ms, moves 100 px
/// every 16 ms. Workflow #515 ACIPB-T1A: after the handshake's ping and the session's screen
/// (Workflow #515 FREE-TOUCH: its `capabilities`), every frame of one gesture under the same
/// gesture id.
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
        from: (300, 540),
        to: (800, 540),
        duration_ms: 80,
    };
    assert_eq!(gesture_on(&source, FRAME, &swipe).result, Ok(()));
    let written = launcher.written(0);
    assert_eq!(
        written[..2],
        [
            (ms(699), ping_line("r1")),
            (ms(711), capabilities_line("r2"))
        ]
    );
    assert_eq!(
        written[2..],
        [
            (ms(723), down_line("r3", (300, 540))),
            (ms(751), move_line("r4", (400, 540))),
            (ms(767), move_line("r5", (500, 540))),
            (ms(783), move_line("r6", (600, 540))),
            (ms(799), move_line("r7", (700, 540))),
            (ms(815), move_line("r8", (800, 540))),
            (ms(827), up_line("r9", (800, 540))),
        ]
    );

    for (index, plan) in drags.iter().enumerate() {
        let end = gesture_on(&source, FRAME, &InputBridgeGesture::Drag(plan.clone()));
        assert_eq!(end.result, Ok(()), "{:?}", plan.action());
        let written = launcher.written(index + 1);
        assert_eq!(
            written[..2],
            [
                (ms(699), ping_line("r1")),
                (ms(711), capabilities_line("r2"))
            ]
        );
        assert_eq!(
            written[2..],
            planned_lines(plan.events()),
            "{:?}",
            plan.action()
        );
        assert!(written[2..].iter().all(
            |(_, line)| line.contains("\"gesture_id\":\"g1\",") && line.contains("[{\"id\":0,")
        ));
    }
    assert_eq!(launcher.launches(), 4);
}

/// The coordinator's rulings of 12-06, 24 (before the down) and 30, and Workflow #515 ACIPB-T1A:
/// everything that ends an ask before its down request was written pressed nothing, each its own
/// cause, the runner's beside: no hello within 3 s (the child ended at 3 s); a child that ended by
/// itself with no hello, whatever its exit (1 among them: no longer read as another party holding
/// the session, which the handshake's BUSY tells; not ended by the Runtime), or whose output ended;
/// a hello of another protocol; a hello whose input is not available; adb not started; (Workflow
/// #515 FREE-TOUCH: the session's `capabilities` in the bind's place) the `capabilities` refused
/// with UNKNOWN_COMMAND, its connection kept alive (the session closed, its exit 2 read as the
/// refusal calls for: nothing met at the close, the child not ended by the Runtime); refused with
/// a word that closes the connection (the module's end and exit 3 read); answered with a word that
/// is none of the module's (an outcome not known, the session closed); no answer within 2 s; a
/// session ended in the answer's place. None sent a down.
#[test]
fn ib_s1a_3_every_end_before_the_down_pressed_nothing_each_its_own_cause() {
    let other_protocol = samples::HELLO.replace(r"inputbridge\/1", r"inputbridge\/2");
    let unavailable =
        samples::HELLO.replace("\"input_available\":true", "\"input_available\":false");
    let violation = samples::closing("PROTOCOL_VIOLATION");
    let unknown_word = samples::UNKNOWN_COMMAND.replace(
        "\"code\":\"UNKNOWN_COMMAND\"",
        "\"code\":\"NEUTRAL_UNKNOWN_CODE\"",
    );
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
        Script::session(vec![Reply::done(samples::UNKNOWN_COMMAND)]),
        Script::session(vec![Reply::closing(&violation, 3)]),
        Script::session(vec![Reply::done(&unknown_word)]),
        Script::session(vec![Reply::Silent]),
        Script::session(vec![Reply::End {
            after: ms(30),
            exit: 1,
        }]),
    ]);
    let before = InputBridgeStep::BeforeDown;
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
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
                InputBridgeTouchProblem::SessionEnded,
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
        (
            InputBridgeTouchFailure::answered(
                before,
                refused(Some(InputBridgeFailureWord::UnknownCommand), rejected),
            ),
            None,
            2,
        ),
        (
            InputBridgeTouchFailure::answered(
                before,
                closed_by(Some(InputBridgeFailureWord::ProtocolViolation), rejected),
            ),
            None,
            2,
        ),
        (
            InputBridgeTouchFailure::answered(before, refused(None, rejected)),
            None,
            2,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::NoAnswerInTime,
                child(InputBridgeChildProblem::NoAnswerInTime),
            ),
            Some(ms(2_711)),
            2,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::SessionEnded,
                child(InputBridgeChildProblem::AnswerIncomplete),
            ),
            None,
            2,
        ),
    ];
    for (index, (expected, ended_by_runtime, sent)) in cases.into_iter().enumerate() {
        let end = once(&launcher, &tap(1200, 540));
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
        if sent == 2 {
            assert_eq!(
                lines,
                [ping_line("r1"), capabilities_line("r2")],
                "case {index}"
            );
        }
    }
    assert_eq!(launcher.launches(), 12);
}

/// The coordinator's rulings of 12-06, 24 (the down), and Workflow #515 ACIPB-T1A: the down is
/// classed by its answer's disposition, never a prefix of its text: REJECTED_NOT_EXECUTED pressed
/// nothing (REJECTED_L3, a first frame outside the screen; Workflow #515 FREE-TOUCH:
/// LAYOUT_OR_DEVICE_CHANGED, the layout changed); CANCELLED_CLEANED pressed and lifted (its word
/// kept); a word that is none of the module's, even with CANCELLED_CLEANED, and UNKNOWN (the
/// module's client lost its transport: exit 4) are not known, as are an answer of another id, no
/// answer within 2 s (the child ended) and a session ended in the answer's place. A failing answer
/// is read with the end its connection calls for: nothing met at the close. No word the Runtime
/// does not know is carried.
#[test]
fn ib_s1a_4_the_down_is_classed_by_its_answers_disposition() {
    let down = |reply: Reply| Script::session(vec![Reply::done(samples::SCREEN), reply]);
    let unknown_cancelled = samples::MOVE_LAYOUT_CHANGED.replace(
        "\"code\":\"LAYOUT_OR_DEVICE_CHANGED\"",
        "\"code\":\"NEUTRAL_UNKNOWN_CODE\"",
    );
    let launcher = ScriptedLauncher::with(vec![
        down(Reply::done(samples::DOWN_REJECTED_L3)),
        down(Reply::done(samples::DOWN_LAYOUT_CHANGED)),
        down(Reply::done(samples::MOVE_LAYOUT_CHANGED)),
        down(Reply::done(&unknown_cancelled)),
        down(Reply::closing(
            &samples::closing("TRANSPORT_UNKNOWN_OUTCOME"),
            4,
        )),
        down(Reply::Line {
            after: ANSWER_AFTER,
            line: answer(samples::DOWN_DONE, "r9"),
        }),
        down(Reply::Silent),
        down(Reply::End {
            after: ms(30),
            exit: 1,
        }),
    ]);
    let step = InputBridgeStep::Down;
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    let cleaned = InputBridgeDisposition::CancelledCleaned;
    let answered = |failure| InputBridgeTouchFailure::answered(step, failure);
    let cases = [
        (
            answered(refused(Some(InputBridgeFailureWord::RejectedL3), rejected)),
            InputBridgeTouchClass::PressedNothing,
            InputBridgeTouchProblem::TouchRejected,
            None,
        ),
        (
            answered(refused(
                Some(InputBridgeFailureWord::LayoutOrDeviceChanged),
                rejected,
            )),
            InputBridgeTouchClass::PressedNothing,
            InputBridgeTouchProblem::LayoutChanged,
            None,
        ),
        (
            answered(refused(
                Some(InputBridgeFailureWord::LayoutOrDeviceChanged),
                cleaned,
            )),
            InputBridgeTouchClass::Lifted,
            InputBridgeTouchProblem::GestureCancelled,
            None,
        ),
        (
            answered(refused(None, cleaned)),
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::OutcomeUnknown,
            None,
        ),
        (
            answered(closed_by(
                Some(InputBridgeFailureWord::TransportUnknownOutcome),
                InputBridgeDisposition::Unknown,
            )),
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::OutcomeUnknown,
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
            Some(ms(735)),
        ),
        (
            failure(
                step,
                InputBridgeTouchProblem::NoAnswerInTime,
                child(InputBridgeChildProblem::NoAnswerInTime),
            ),
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::NoAnswerInTime,
            Some(ms(2_723)),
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
        let end = once(&launcher, &tap(1200, 540));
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
            [
                ping_line("r1"),
                capabilities_line("r2"),
                down_line("r3", (1200, 540))
            ],
            "case {index}"
        );
        assert!(!format!("{end:?}").contains("NEUTRAL_UNKNOWN_CODE"));
    }
}

/// The coordinator's rulings of 12-06, 24 (after the down) and 32, and Workflow #515 ACIPB-T1A:
/// after the down only a frame CANCELLED_CLEANED is known to have lifted: (Workflow #515
/// FREE-TOUCH) a move whose screen's layout changed during the gesture, and a move outside the
/// screen during the gesture (REJECTED_L3, cancelled and cleaned); a move refused and not executed
/// (the module's own refusal of a gesture whose earlier frame failed, a layout changed) is not
/// known, as are an up past its wait, an up of another id, an up that leaves a contact down and a
/// session that ended during a long tap's hold (the up not written). Nothing after the failing
/// frame is sent.
#[test]
fn ib_s1a_5_after_the_down_only_a_cancellation_cleaned_is_known_to_have_lifted() {
    let swipe = InputBridgeGesture::Swipe {
        from: (300, 540),
        to: (800, 540),
        duration_ms: 80,
    };
    let moved = |third: Reply| {
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_DONE),
            Reply::done(samples::MOVE_DONE),
            Reply::done(samples::MOVE_DONE),
            third,
        ])
    };
    let launcher = ScriptedLauncher::with(vec![
        moved(Reply::done(samples::MOVE_LAYOUT_CHANGED)),
        moved(Reply::done(&samples::move_rejected_l3())),
        moved(Reply::done(samples::LOCAL_PRIOR_GESTURE_ABORTED)),
        moved(Reply::done(samples::DOWN_LAYOUT_CHANGED)),
    ]);
    let step = InputBridgeStep::AfterDown;
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    let cleaned = InputBridgeDisposition::CancelledCleaned;
    for (index, (failed, class, problem)) in [
        (
            refused(Some(InputBridgeFailureWord::LayoutOrDeviceChanged), cleaned),
            InputBridgeTouchClass::Lifted,
            InputBridgeTouchProblem::GestureCancelled,
        ),
        (
            refused(Some(InputBridgeFailureWord::RejectedL3), cleaned),
            InputBridgeTouchClass::Lifted,
            InputBridgeTouchProblem::GestureCancelled,
        ),
        (
            refused(
                Some(InputBridgeFailureWord::LocalPriorGestureAborted),
                rejected,
            ),
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::TouchRejected,
        ),
        (
            refused(
                Some(InputBridgeFailureWord::LayoutOrDeviceChanged),
                rejected,
            ),
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::LayoutChanged,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let end = once(&launcher, &swipe);
        let expected = InputBridgeTouchFailure::answered(step, failed);
        assert_eq!(end.result, Err(expected), "case {index}");
        assert_eq!((expected.class, expected.problem), (class, problem));
        assert_eq!(end.closing, None, "case {index}");
        assert_eq!(launcher.ended_by_runtime(index), None);
        assert_eq!(
            launcher.lines(index),
            [
                ping_line("r1"),
                capabilities_line("r2"),
                down_line("r3", (300, 540)),
                move_line("r4", (400, 540)),
                move_line("r5", (500, 540)),
                move_line("r6", (600, 540)),
            ],
            "case {index}"
        );
    }

    let tapped = |up: Reply| {
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_DONE),
            up,
        ])
    };
    let still_down =
        samples::UP_DONE.replace("\"active_pointer_count\":0", "\"active_pointer_count\":1");
    let launcher = ScriptedLauncher::with(vec![
        tapped(Reply::Silent),
        tapped(Reply::Line {
            after: ANSWER_AFTER,
            line: answer(samples::UP_DONE, "r7"),
        }),
        tapped(Reply::done(&still_down)),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::LineThenEnd {
                after: ANSWER_AFTER,
                line: samples::DOWN_DONE.to_owned(),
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
            Some(ms(2_785)),
            4,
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
            Some(ms(797)),
            4,
            None,
        ),
        (
            failure(step, InputBridgeTouchProblem::StillPressed, None),
            None,
            4,
            None,
        ),
        (
            failure(
                step,
                InputBridgeTouchProblem::SessionEnded,
                child(InputBridgeChildProblem::RequestNotWritten),
            ),
            Some(ms(1_035)),
            3,
            Some(1_500),
        ),
    ];
    for (index, (expected, ended_by_runtime, sent, held)) in cases.into_iter().enumerate() {
        let gesture = match held {
            Some(hold_ms) => InputBridgeGesture::LongTap {
                at: (1200, 540),
                hold_ms,
            },
            None => tap(1200, 540),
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

/// The coordinator's rulings of 12-06, 25, narrowed by Workflow #515 ACIPB-T1A's fix (the
/// coordinator's work order of 12-16 on its review: without a new frame nothing is pressed again):
/// only an ask whose session's transport failed before its screen was read (Workflow #515
/// FREE-TOUCH: its `capabilities`, in the bind's place), no answer of the module read, is asked
/// again, by a new session that reads it again, each started after the last ended: `capabilities`
/// whose answer did not come within 2 s (the child ended), then a session that ended in that
/// answer's place, then the third done is done, with two records (asks 2 and 3, each the failed
/// ask's cause); three answered under another id (unreadable) end with the third's failure and no
/// fourth ask. Never asked again, one session each: the `capabilities` refused (UNKNOWN_COMMAND,
/// kept alive); a down refused, not executed (LAYOUT_OR_DEVICE_CHANGED as its sample gives it, the
/// layout changed; DISPLAY_NOT_INTERACTIVE in its place, since Workflow #515 ACIPB-KEEP a sleeping
/// phone's input not available), its one down sent once; and a hello whose input is not available
/// (the phone sleeps: the layer above holds it, and the Runtime wakes no phone).
#[test]
fn ib_s1a_6_only_a_transport_failure_before_the_screen_is_read_is_asked_again_up_to_three() {
    let before = InputBridgeStep::BeforeDown;
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    let other_id = || {
        Script::session(vec![Reply::Line {
            after: ANSWER_AFTER,
            line: answer(samples::SCREEN, "r9"),
        }])
    };
    let layout_changed_as = |word: InputBridgeFailureWord| {
        samples::DOWN_LAYOUT_CHANGED.replace(
            "\"code\":\"LAYOUT_OR_DEVICE_CHANGED\"",
            &format!("\"code\":\"{}\"", word.spelling()),
        )
    };
    let refusals = [
        (
            samples::DOWN_LAYOUT_CHANGED.to_owned(),
            InputBridgeFailureWord::LayoutOrDeviceChanged,
            InputBridgeTouchProblem::LayoutChanged,
        ),
        (
            layout_changed_as(InputBridgeFailureWord::DisplayNotInteractive),
            InputBridgeFailureWord::DisplayNotInteractive,
            InputBridgeTouchProblem::InputUnavailable,
        ),
    ];
    let mut scripts = vec![
        Script::session(vec![Reply::Silent]),
        Script::session(vec![Reply::End {
            after: ms(30),
            exit: 1,
        }]),
        gesture_session(0),
        other_id(),
        other_id(),
        other_id(),
        Script::session(vec![Reply::done(samples::UNKNOWN_COMMAND)]),
    ];
    scripts.extend(refusals.iter().map(|(line, _, _)| {
        Script::session(vec![Reply::done(samples::SCREEN), Reply::done(line)])
    }));
    scripts.push(Script::starting(Start::Hello {
        at: HELLO_AT,
        line: samples::HELLO.replace("\"input_available\":true", "\"input_available\":false"),
    }));
    let launcher = ScriptedLauncher::with(scripts);
    let source = source(&launcher);

    let no_answer = failure(
        before,
        InputBridgeTouchProblem::NoAnswerInTime,
        child(InputBridgeChildProblem::NoAnswerInTime),
    );
    let ended = failure(
        before,
        InputBridgeTouchProblem::SessionEnded,
        child(InputBridgeChildProblem::AnswerIncomplete),
    );
    let end = gesture_on(&source, FRAME, &tap(1200, 540));
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        end.asked_again,
        [
            InputBridgeAskedAgain {
                attempts: 2,
                failure: no_answer,
            },
            InputBridgeAskedAgain {
                attempts: 3,
                failure: ended,
            },
        ]
    );
    for index in 0..2 {
        assert_eq!(
            launcher.lines(index),
            [ping_line("r1"), capabilities_line("r2")]
        );
    }
    assert_eq!(launcher.ended_by_runtime(0), Some(ms(2_711)));
    assert_eq!(launcher.ended_by_runtime(1), None);
    assert_eq!(
        launcher.lines(2),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            down_line("r3", (1200, 540)),
            up_line("r4", (1200, 540)),
        ]
    );

    let end = gesture_on(&source, FRAME, &tap(1200, 540));
    assert_eq!(
        end.result,
        Err(failure(
            before,
            InputBridgeTouchProblem::AnswerUnreadable,
            Some(InputBridgeProblem::Unreadable(
                InputBridgeUnreadable::IdMismatch
            )),
        ))
    );
    assert_eq!(end.asked_again.len(), 2);
    assert_eq!(launcher.launches(), 6, "no fourth ask");

    let end = gesture_on(&source, FRAME, &tap(1200, 540));
    let expected = InputBridgeTouchFailure::answered(
        before,
        refused(Some(InputBridgeFailureWord::UnknownCommand), rejected),
    );
    assert_eq!(end.result, Err(expected));
    assert_eq!(
        expected.problem,
        InputBridgeTouchProblem::CapabilitiesRefused
    );
    assert!(end.asked_again.is_empty());
    assert_eq!(
        launcher.launches(),
        7,
        "capabilities refused are not asked again"
    );
    assert_eq!(
        launcher.lines(6),
        [ping_line("r1"), capabilities_line("r2")]
    );

    for (index, (_, word, problem)) in refusals.into_iter().enumerate() {
        let end = gesture_on(&source, FRAME, &tap(1200, 540));
        let expected =
            InputBridgeTouchFailure::answered(InputBridgeStep::Down, refused(Some(word), rejected));
        assert_eq!(end.result, Err(expected), "{word:?}");
        assert_eq!(
            (expected.class, expected.problem),
            (InputBridgeTouchClass::PressedNothing, problem),
            "{word:?}"
        );
        assert!(end.asked_again.is_empty(), "{word:?}");
        assert_eq!(launcher.launches(), 8 + index, "{word:?}: one session");
        assert_eq!(
            launcher.lines(7 + index),
            [
                ping_line("r1"),
                capabilities_line("r2"),
                down_line("r3", (1200, 540))
            ],
            "{word:?}: its one down sent once"
        );
    }

    let end = gesture_on(&source, FRAME, &tap(1200, 540));
    assert_eq!(
        end.result,
        Err(failure(
            before,
            InputBridgeTouchProblem::InputUnavailable,
            Some(InputBridgeProblem::InputUnavailable),
        ))
    );
    assert!(end.asked_again.is_empty());
    assert_eq!(
        launcher.launches(),
        10,
        "a sleeping phone is not asked again"
    );
    assert!(launcher.each_after_the_last_ended());
}

/// The coordinator's rulings of 12-06, 25 and 30, and Workflow #515 ACIPB-T1A: not asked again: no
/// hello in time, a child that ended by itself with no hello, a hello that cannot be read, a hello
/// whose input is not available, REJECTED_L3 at the session's `capabilities` (Workflow #515
/// FREE-TOUCH: in the bind's place) or the down, the `capabilities` refused with a word that closes
/// the connection, a frame of another size, a point outside the frame (no session at all), a down
/// cancelled, an up past its wait, and `capabilities` past their wait whose child's end could not
/// be confirmed. A gesture that has used more than its bound (10 s: the hello's, the handshake's,
/// the `capabilities`' and the close's waits) when an ask fails asks no more: two asks whose hello
/// came at 2.5 s, whose ping was answered 1.9 s later and whose `capabilities` were not, use 6.4 s
/// each, so the second (12.8 s in all) is the last.
#[test]
fn ib_s1a_7_some_asks_are_never_asked_again_and_none_past_the_gestures_time() {
    let screened_then = |second: Reply| Script::session(vec![Reply::done(samples::SCREEN), second]);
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
        Script::starting(Start::Hello {
            at: HELLO_AT,
            line: samples::HELLO.replace("\"input_available\":true", "\"input_available\":false"),
        }),
        Script::session(vec![Reply::done(samples::DOWN_REJECTED_L3)]),
        Script::session(vec![Reply::closing(
            &samples::closing("PROTOCOL_VIOLATION"),
            3,
        )]),
        screened_then(Reply::done(samples::DOWN_REJECTED_L3)),
        Script::session(vec![Reply::done(samples::SCREEN)]),
        screened_then(Reply::done(samples::MOVE_LAYOUT_CHANGED)),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_DONE),
            Reply::Silent,
        ]),
        Script::session(vec![Reply::Silent]).unconfirmed(),
    ]);
    let phone = source(&launcher);
    let mut launches = 0;
    for (index, frame) in [
        FRAME, FRAME, FRAME, FRAME, FRAME, FRAME, FRAME, TURNED, FRAME, FRAME, FRAME,
    ]
    .into_iter()
    .enumerate()
    {
        let end = inputbridge_gesture(&phone, frame, &tap(540, 1000));
        assert!(end.result.is_err(), "case {index}");
        assert!(end.asked_again.is_empty(), "case {index}");
        launches += 1;
        assert_eq!(launcher.launches(), launches, "case {index}");
    }
    // The last: `capabilities` past their wait whose child could not be ended.
    let state = launcher.state(10);
    assert_eq!(lock(&state).end_failed_at, Some(ms(2_711)));

    // A point outside the frame: no session.
    for at in [(2400, 100), (100, 1080), (-1, 5), (5, -1)] {
        let end = gesture_on(&phone, FRAME, &tap(at.0, at.1));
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
        replies: vec![
            Reply::Line {
                after: ms(1_900),
                line: samples::PONG.to_owned(),
            },
            Reply::Silent,
        ],
        ..Script::starting(Start::Hello {
            at: ms(2_500),
            line: samples::HELLO.to_owned(),
        })
    };
    let launcher = ScriptedLauncher::with(vec![slow(), slow(), slow()]);
    let runtime = InputBridgeBounds::runtime();
    assert_eq!(runtime.ask_waits, [ms(200), ms(400)]);
    assert_eq!(runtime.ask_again_within, ms(10_000));
    let end = gesture_on(&source(&launcher), FRAME, &tap(1200, 540));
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
    assert_eq!(launcher.ended_by_runtime(0), Some(ms(6_400)));
}

/// The coordinator's rulings of 12-06, 24 and 26: the waits are 3 s for a hello, 2 s for an
/// answer and 3 s for the end after the input is closed. A close past its wait after an up done
/// leaves the gesture done, the child ended at 3 s after the close, its cause kept apart; a child
/// whose end cannot be confirmed leaves the gesture done with its resources unconfirmed, and a
/// hello past its wait whose child cannot be ended pressed nothing, its resources unconfirmed;
/// another exit than 0 after a close of a session that refused nothing is kept apart and changes
/// nothing.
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
        gesture_session(0).closing_with(3),
    ]);
    let source = source(&launcher);

    let end = gesture_on(&source, FRAME, &tap(1200, 540));
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        end.closing,
        Some(InputBridgeClosing::Refused(InputBridgeProblem::Child(
            InputBridgeChildProblem::NoAnswerInTime
        )))
    );
    assert!(end.unconfirmed.is_none());
    assert_eq!(launcher.ended_by_runtime(0), Some(ms(797) + ms(3_000)));

    let end = gesture_on(&source, FRAME, &tap(1200, 540));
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

    let end = gesture_on(&source, FRAME, &tap(1200, 540));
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

    let end = gesture_on(&source, FRAME, &tap(1200, 540));
    assert_eq!(end.result, Ok(()));
    assert_eq!(
        end.closing,
        Some(InputBridgeClosing::ExitUnexpected { exit: 3 })
    );
    assert_eq!(launcher.launches(), 4);
}

/// The coordinator's rulings of 12-06, 5 and 27, and Workflow #515 FREE-TOUCH (the session's
/// `capabilities` in the bind's place): the `capabilities` answer the screen's size, its rotation,
/// 0 to 3, and the most contacts, nothing of a package or a user; another rotation, or none, and a
/// width 0 are unreadable; a screen of another size than the frame's sends no down (`FrameStale`,
/// the session closed, not ended); a point outside the frame starts no session, the last pixel
/// inside it does.
#[test]
fn ib_s1a_9_the_sessions_screen_is_the_frames_and_every_point_lies_in_it() {
    let id = InputBridgeRequestId::numbered(2);
    let screen = answer(samples::SCREEN, "r2");
    let sampled = InputBridgeCapabilities {
        width: 2400,
        height: 1080,
        rotation: 1,
        max_pointers: 10,
        display_id: Some(0),
    };
    assert_eq!(
        read_inputbridge_capabilities_answer(screen.as_bytes(), &id),
        Ok(InputBridgeAnswer::Done(sampled))
    );
    for (rotation, read) in [
        (
            "\"rotation\":0",
            Ok(InputBridgeAnswer::Done(InputBridgeCapabilities {
                rotation: 0,
                ..sampled
            })),
        ),
        (
            "\"rotation\":3",
            Ok(InputBridgeAnswer::Done(InputBridgeCapabilities {
                rotation: 3,
                ..sampled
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
            "\"turned\":1",
            Err(InputBridgeUnreadable::MemberMissing { member: "rotation" }),
        ),
    ] {
        let line = screen.replace("\"rotation\":1", rotation);
        assert_eq!(
            read_inputbridge_capabilities_answer(line.as_bytes(), &id),
            read,
            "{rotation}"
        );
    }
    assert_eq!(
        read_inputbridge_capabilities_answer(
            screen.replace("\"width\":2400", "\"width\":0").as_bytes(),
            &id
        ),
        Err(InputBridgeUnreadable::MemberInvalid { member: "width" })
    );

    let launcher = ScriptedLauncher::with(vec![
        Script::session(vec![Reply::done(samples::SCREEN)]),
        gesture_session(0),
    ]);
    let source = source(&launcher);
    let end = gesture_on(&source, TURNED, &tap(540, 1000));
    assert_eq!(
        end.result,
        Err(failure(
            InputBridgeStep::BeforeDown,
            InputBridgeTouchProblem::FrameStale,
            None,
        ))
    );
    assert_eq!(end.closing, None);
    assert_eq!(
        launcher.lines(0),
        [ping_line("r1"), capabilities_line("r2")]
    );
    assert_eq!(launcher.ended_by_runtime(0), None);

    for gesture in [
        tap(2400, 0),
        tap(0, 1080),
        InputBridgeGesture::Swipe {
            from: (100, 100),
            to: (100, 1080),
            duration_ms: 100,
        },
        InputBridgeGesture::LongTap {
            at: (-1, 0),
            hold_ms: 500,
        },
    ] {
        assert_eq!(
            gesture_on(&source, FRAME, &gesture).result,
            Err(failure(
                InputBridgeStep::BeforeDown,
                InputBridgeTouchProblem::PointOutside,
                None,
            )),
            "{gesture:?}"
        );
    }
    assert_eq!(launcher.launches(), 1);
    assert_eq!(gesture_on(&source, FRAME, &tap(2399, 1079)).result, Ok(()));
    assert_eq!(launcher.launches(), 2);
}

/// The coordinator's rulings of 12-06, 10 and 23, and Workflow #515 ACIPB-T1A: a failing answer is
/// read by its `code`, its disposition and its connection alone (Workflow #515 FREE-TOUCH: its
/// thirteen members carry no binding's generation): each sample's words; a cancellation is its
/// disposition's (CANCELLED_CLEANED), whatever its `code` and whatever its text says (a prefix
/// L1_CANCELLED in it changes nothing); each of the module's seventeen words read as itself, any
/// other `code` as none (an old word among them, the three a binding gave too); an answer without
/// a `code` or with one that is no text, of another `id` or none, of another disposition or
/// connection word, or whose `ok` disagrees with its disposition, is unreadable.
#[test]
fn ib_s1a_10_a_failing_answer_is_read_by_its_code_its_disposition_and_its_connection() {
    let id = InputBridgeRequestId::numbered(3);
    let under = |line: &str| answer(line, "r3");
    let read = |line: &str| read_inputbridge_touch_answer(line.as_bytes(), &id);
    let failed = |failure| {
        Ok::<_, InputBridgeUnreadable>(InputBridgeAnswer::<InputBridgeDispatch>::Failed(failure))
    };
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    let cleaned = InputBridgeDisposition::CancelledCleaned;
    for (sample, words) in [
        (
            samples::DOWN_REJECTED_L3.to_owned(),
            refused(Some(InputBridgeFailureWord::RejectedL3), rejected),
        ),
        (
            samples::move_rejected_l3(),
            refused(Some(InputBridgeFailureWord::RejectedL3), cleaned),
        ),
        (
            samples::DOWN_LAYOUT_CHANGED.to_owned(),
            refused(
                Some(InputBridgeFailureWord::LayoutOrDeviceChanged),
                rejected,
            ),
        ),
        (
            samples::MOVE_LAYOUT_CHANGED.to_owned(),
            refused(Some(InputBridgeFailureWord::LayoutOrDeviceChanged), cleaned),
        ),
        (
            samples::LOCAL_PRIOR_GESTURE_ABORTED.to_owned(),
            refused(
                Some(InputBridgeFailureWord::LocalPriorGestureAborted),
                rejected,
            ),
        ),
        (
            samples::UNKNOWN_COMMAND.to_owned(),
            refused(Some(InputBridgeFailureWord::UnknownCommand), rejected),
        ),
        (
            samples::closing("TRANSPORT_UNKNOWN_OUTCOME"),
            closed_by(
                Some(InputBridgeFailureWord::TransportUnknownOutcome),
                InputBridgeDisposition::Unknown,
            ),
        ),
    ] {
        assert_eq!(read(&under(&sample)), failed(words), "{sample}");
    }
    assert_eq!(
        read(&under(samples::DOWN_DONE)),
        Ok(InputBridgeAnswer::Done(InputBridgeDispatch {
            active_pointer_count: 1
        }))
    );
    assert_eq!(
        read_inputbridge_capabilities_answer(under(samples::UNKNOWN_COMMAND).as_bytes(), &id),
        Ok(InputBridgeAnswer::Failed(refused(
            Some(InputBridgeFailureWord::UnknownCommand),
            rejected
        )))
    );

    let cancelled = samples::MOVE_LAYOUT_CHANGED.replace(
        "\"code\":\"LAYOUT_OR_DEVICE_CHANGED\"",
        "\"code\":\"CANCELLED\"",
    );
    let prefixed = cancelled.replace(
        "\"error\":\"LAYOUT_OR_DEVICE_CHANGED\"",
        "\"error\":\"L1_CANCELLED: LAYOUT_OR_DEVICE_CHANGED\"",
    );
    let cancelled_words = refused(Some(InputBridgeFailureWord::Cancelled), cleaned);
    assert_eq!(read(&under(&cancelled)), failed(cancelled_words));
    assert_eq!(read(&under(&prefixed)), failed(cancelled_words));
    assert_eq!(
        read(&under(&prefixed.replace(
            "\"CANCELLED_CLEANED\"",
            "\"REJECTED_NOT_EXECUTED\""
        ))),
        failed(refused(Some(InputBridgeFailureWord::Cancelled), rejected))
    );

    let with_code = |code: &str| {
        under(
            &samples::DOWN_REJECTED_L3
                .replace("\"code\":\"REJECTED_L3\"", &format!("\"code\":\"{code}\"")),
        )
    };
    for word in InputBridgeFailureWord::ALL {
        assert_eq!(
            read(&with_code(word.spelling())),
            failed(refused(Some(word), rejected)),
            "{word:?}"
        );
        assert_eq!(InputBridgeFailureWord::of(word.spelling()), Some(word));
    }
    assert_eq!(
        InputBridgeFailureWord::ALL.map(InputBridgeFailureWord::spelling),
        [
            "BUSY",
            "BUSY_USE_RO_SOCKET",
            "UNKNOWN_COMMAND",
            "REJECTED_L3",
            "LAYOUT_OR_DEVICE_CHANGED",
            "DISPLAY_NOT_INTERACTIVE",
            "CANCELLED",
            "POLICY_GENERATION_CHANGED",
            "LOCAL_PRIOR_GESTURE_ABORTED",
            "DUPLICATE_REQUEST_ID",
            "PROTOCOL_VIOLATION",
            "READONLY_ENDPOINT_FORBIDS_MUTATION",
            "REQUEST_LIMIT_EXCEEDED",
            "DISPATCH_FAILED",
            "CLEANUP_FAILED",
            "SESSION_RETIRED",
            "TRANSPORT_UNKNOWN_OUTCOME",
        ]
    );
    for code in [
        "NEUTRAL_UNKNOWN_CODE",
        "rejected_l3",
        "REQUEST_FAILED",
        "FOCUS_UNAVAILABLE",
        "FOCUS_CHANGED",
        "STALE_BINDING_GENERATION",
        "OK",
        "",
    ] {
        assert_eq!(
            read(&with_code(code)),
            failed(refused(None, rejected)),
            "{code}"
        );
    }

    let sample = samples::DOWN_REJECTED_L3;
    for (line, unreadable) in [
        (
            under(&sample.replace("\"code\":\"REJECTED_L3\",", "")),
            InputBridgeUnreadable::MemberMissing { member: "code" },
        ),
        (
            under(&sample.replace("\"code\":\"REJECTED_L3\"", "\"code\":2")),
            InputBridgeUnreadable::MemberInvalid { member: "code" },
        ),
        (answer(sample, "r2"), InputBridgeUnreadable::IdMismatch),
        (
            sample.replace("\"id\":\"@ID@\",", ""),
            InputBridgeUnreadable::MemberMissing { member: "id" },
        ),
        (
            under(&sample.replace("\"REJECTED_NOT_EXECUTED\"", "\"REJECTED\"")),
            InputBridgeUnreadable::WordUnknown {
                member: "request_disposition",
            },
        ),
        (
            under(&sample.replace("\"KEEP_ALIVE\"", "\"KEEP\"")),
            InputBridgeUnreadable::WordUnknown {
                member: "connection_state",
            },
        ),
        (
            under(&sample.replace("\"ok\":false", "\"ok\":true")),
            InputBridgeUnreadable::MemberInvalid { member: "ok" },
        ),
        (
            under(&samples::DOWN_DONE.replace("\"ok\":true", "\"ok\":false")),
            InputBridgeUnreadable::MemberInvalid { member: "ok" },
        ),
        (
            under(&samples::DOWN_DONE.replace("\"code\":\"OK\"", "\"code\":\"CANCELLED\"")),
            InputBridgeUnreadable::WordUnknown { member: "code" },
        ),
    ] {
        assert_eq!(read(&line), Err(unreadable), "{line}");
    }
}

/// The coordinator's rulings of 12-06, 10 and 23: no text of a failing answer (its `error` and,
/// Workflow #515 ACIPB-T1A, its `first_error`), no word the Runtime does not know and no standard
/// error of a child is in any result: not in a gesture's end with its asks again, not in a
/// reader's answer, not in a self-check's.
#[test]
fn ib_s1a_11_no_text_of_the_device_reaches_any_results_debug() {
    let texts = [
        "Target package",
        "focused window",
        "permanently retired",
        "IllegalArgumentException",
        "out of range",
        "does not match active",
        "aborted locally",
        "Single writer slot",
        "L1_CANCELLED",
        "NEUTRAL-ERROR-TEXT",
        "NEUTRAL_UNKNOWN_CODE",
        "NEUTRAL-STDERR-437-S1A",
        "Try again",
        "neutral_touch",
        "Unknown command",
        "Display layout changed",
    ];
    let unknown_word = samples::UNKNOWN_COMMAND
        .replace(
            "\"code\":\"UNKNOWN_COMMAND\"",
            "\"code\":\"NEUTRAL_UNKNOWN_CODE\"",
        )
        .replace("Unknown command", "NEUTRAL-ERROR-TEXT");
    let launcher = ScriptedLauncher::with(vec![
        Script::session(vec![Reply::End {
            after: ms(30),
            exit: 1,
        }]),
        Script::session(vec![Reply::done(samples::UNKNOWN_COMMAND)]),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_REJECTED_L3),
        ]),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_DONE),
            Reply::done(samples::MOVE_LAYOUT_CHANGED),
        ]),
        Script::session(vec![Reply::done(&unknown_word)]),
        Script {
            errors: b"java.io.IOException: Try again\n".to_vec(),
            ..Script::starting(Start::End {
                at: ms(400),
                exit: 1,
            })
        },
        busy_session(),
        Script::once(format!(
            "{}{}",
            samples::HANDSETS[0][0]
                .replace("\"state\":\"ACTIVE\"", "\"state\":\"FAILED_QUARANTINED\""),
            marker(0)
        )),
    ]);
    let source = source(&launcher);
    let swipe = InputBridgeGesture::Swipe {
        from: (300, 540),
        to: (800, 540),
        duration_ms: 80,
    };
    // A session ended in the `capabilities`' place (Workflow #515 FREE-TOUCH; the bind's before),
    // then the `capabilities` refused (one ask again: Workflow #515 ACIPB-T1A's fix asks again
    // only the session's transport), a down refused, a move cancelled, the `capabilities` answered
    // with a word not known, a child that ended with its standard error, and a busy handshake.
    let mut seen = Vec::new();
    for gesture in [
        tap(1200, 540),
        tap(1200, 540),
        swipe,
        tap(1200, 540),
        tap(1200, 540),
        tap(1200, 540),
    ] {
        let end = gesture_on(&source, FRAME, &gesture);
        assert!(end.result.is_err());
        seen.push(format!("{end:?}"));
    }
    seen.push(format!("{:?}", inputbridge_self_check(&source)));
    let id = InputBridgeRequestId::numbered(1);
    for sample in [
        samples::UNKNOWN_COMMAND.to_owned(),
        samples::DOWN_LAYOUT_CHANGED.to_owned(),
        samples::MOVE_LAYOUT_CHANGED.to_owned(),
        samples::LOCAL_PRIOR_GESTURE_ABORTED.to_owned(),
        samples::DOWN_REJECTED_L3.to_owned(),
        samples::SCREEN.to_owned(),
        unknown_word,
    ] {
        let line = answer(&sample, "r1");
        seen.push(format!(
            "{:?}",
            read_inputbridge_touch_answer(line.as_bytes(), &id)
        ));
        seen.push(format!(
            "{:?}",
            read_inputbridge_capabilities_answer(line.as_bytes(), &id)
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
