// SPDX-License-Identifier: AGPL-3.0-only

//! The runner of the closed set (the coordinator's rulings of 12-06, 2, 4 and 11), after the iOS
//! handset's `acib` runner: a one-shot command ([`InputBridgeSource::run_once`]) and the JSONL
//! session ([`InputBridgeSource::open_session`], [`InputBridgeSession`]). Every way a child gave
//! no answer the Runtime reads is one cause ([`InputBridgeProblem`]); a child the Runtime ends
//! whose end cannot be confirmed is [`InputBridgeChildProblem::NotEnded`], with the resources left
//! unconfirmed beside it.
//!
//! Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 24, 26 and 30): a session's
//! first line that is its exit marker is a child that ended by itself before any hello
//! ([`InputBridgeProblem::EndedWithoutHello`]: another party holds the phone's one session when
//! its exit is not 0), and one in the place of an answer a session that ended before it
//! ([`InputBridgeChildProblem::AnswerIncomplete`]), its end read as a close reads one. A gesture's
//! requests (Workflow #515 FREE-TOUCH: its `capabilities` and its touches,
//! [`InputBridgeSession::capabilities`], [`InputBridgeSession::touch`]) read a failing answer as
//! an answer: the session is handed back
//! running, and its close reads the end the module gives it, never as a child that died. Its waits
//! between two requests are on the child's own clock ([`InputBridgeSession::hold_until`]), and
//! every way it is given up says how long its child ran ([`InputBridgeRefused::elapsed`]).
//!
//! Workflow #515 ACIPB-T1A (protocol version 2): the session's hello must list version 2
//! ([`InputBridgeProblem::VersionUnsupported`] else, nothing sent), and the Runtime sends no hello
//! of its own: the module's client makes the writer's handshake. The handshake
//! ([`InputBridgeSession::handshake`]) is a `ping` under the session's first `id`: its own answer
//! done is the handshake done; a refused handshake comes as the module's line under `__v2_init__`
//! (`BUSY` when another writer holds the seat), read as that refusal and never as an answer of
//! another `id` ([`InputBridgeProblem::HandshakeRefused`]), the session's end read after it. Every
//! request has an `id` of its own within its session; each gesture a `gesture_id` of its own
//! ([`InputBridgeSession::next_gesture`]). A refusal whose connection stays alive leaves the session
//! usable; one whose connection is closing ends it ([`InputBridgeSession::closing`]). The exit its
//! close reads is the one its answers call for ([`InputBridgeSession::expected_exit`]): 0 when
//! every request was done, 2 after a refusal that kept the connection alive, and after a closing
//! answer 2 for `BUSY`, 4 for an outcome its transport lost and 3 for any other word.
//!
//! ACIPB-T1A's fix (the coordinator's work order of 12-16 on its review): a session that ends
//! after its hello and before the handshake's answer keeps the exit its marker gives
//! ([`InputBridgeProblem::HandshakeEnded`]); once an answer said the connection is closing, no
//! request is written to the session any more: its end is read instead.
//!
//! Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 11 and 12): a
//! session may be kept between two gestures. It notes when its last answer came, on its child's own
//! clock, and says whether it may take another gesture ([`InputBridgeSession::reusable`]); writing
//! nothing, it never sends a `ping`. A session dropped while its child may still run has its input
//! closed and its child ended (its `Drop`); one whose end was read, or whose child the Runtime
//! ended, is left as it is.
//!
//! Workflow #515 S2b: the phone's own time that a done answer carries goes, with the host's time
//! read before the request was written, to the source's clock ([`super::clock`]). An answer
//! without one is as good, and nothing of the session depends on it.

use super::answer::{
    InputBridgeAnswer, InputBridgeCapabilities, InputBridgeConnection, InputBridgeDispatch,
    InputBridgeFailure, InputBridgeGestureId, InputBridgeHello, InputBridgeRequest,
    InputBridgeRequestId, InputBridgeTouch, InputBridgeUnreadable,
    read_inputbridge_capabilities_answer, read_inputbridge_handshake_answer,
    read_inputbridge_hello, read_inputbridge_phone_time, read_inputbridge_touch_answer,
    split_inputbridge_exit,
};
use super::class::InputBridgeSessionExit;
use super::clock::InputBridgePhoneClock;
use super::command::{InputBridgeCommand, InputBridgeWay};
use super::frame::INPUTBRIDGE_FRAME_HEADER_BYTES;
use super::gesture::INPUTBRIDGE_IDLE_MARGIN_MS;
use super::{
    INPUTBRIDGE_BACKEND, INPUTBRIDGE_END_WAIT, InputBridgeBounds, InputBridgeInvocation,
    InputBridgeLauncher, InputBridgeLine, InputBridgeProcess, InputBridgeSource,
};
use crate::{DeviceError, DeviceResourceClosePhase, DeviceResourceKind, DeviceResourceQuiescence};
use std::fmt;
use std::io::{self, Read, Write};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// What the Runtime itself saw of an adb child that gave no answer it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeChildProblem {
    /// The system could not start adb.
    NotStarted,
    /// The child started but the readers of its streams did not.
    ReadersNotStarted,
    /// Its output could not be read, or was given as no pipe.
    AnswerUnreadable,
    /// Its standard error could not be read to its end, or was given as no pipe.
    ErrorsUnreadable,
    /// Its output, or a line of it, is over its cap.
    AnswerTooLong,
    /// Whether it ended could not be read; it was ended.
    StateUnreadable,
    /// Its wait passed before it ended or answered; it was ended.
    NoAnswerInTime,
    /// It ended, or its output did, before its answer was whole.
    AnswerIncomplete,
    /// The session's input was given as no pipe, or a request could not be written to it.
    RequestNotWritten,
    /// It was asked to end and its end could not be confirmed.
    NotEnded,
}

/// Why a command of the set gave nothing the Runtime reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeProblem {
    /// What the Runtime saw of the child.
    Child(InputBridgeChildProblem),
    /// An answer that cannot be read as the guide describes it.
    Unreadable(InputBridgeUnreadable),
    /// The session's hello says that input is not available.
    InputUnavailable,
    /// Workflow #437 InputBridge S1a: the session's child ended by itself before any hello, its
    /// exit marker its first line, with this exit status (the coordinator's rulings of 12-06, 30).
    EndedWithoutHello { exit: i32 },
    /// Workflow #515 ACIPB-T1A: the session's hello does not list protocol version 2: no handshake
    /// was tried, nothing was sent.
    VersionUnsupported,
    /// ACIPB-T1A: the handshake was refused, its words beside: the module's own line under
    /// `__v2_init__` (`BUSY` among them), or a failing answer to the handshake's `ping`.
    HandshakeRefused { failure: InputBridgeFailure },
    /// ACIPB-T1A's fix: the session's child ended by itself after its hello and before the
    /// handshake's answer, its exit marker in the answer's place, with this exit status (2 as the
    /// module ends while another writer holds the seat, with or without a `BUSY` line).
    HandshakeEnded { exit: i32 },
}

/// A command of the set that gave nothing the Runtime reads: its one cause, and the end of the
/// child or of a stream that could not be confirmed (`None` when everything ended; boxed, so the
/// error stays small).
#[derive(Debug)]
pub struct InputBridgeRefused {
    pub problem: InputBridgeProblem,
    pub unconfirmed: Option<Box<DeviceError>>,
    /// Workflow #437 InputBridge S1a: the child's own time when it was given up (zero when none
    /// was started): what a gesture's ask spent.
    pub elapsed: Duration,
}

impl InputBridgeRefused {
    const fn of(problem: InputBridgeProblem) -> Self {
        Self {
            problem,
            unconfirmed: None,
            elapsed: Duration::ZERO,
        }
    }

    const fn child(problem: InputBridgeChildProblem) -> Self {
        Self::of(InputBridgeProblem::Child(problem))
    }

    /// The same, its child given up at `elapsed` of its own time.
    fn after(self, elapsed: Duration) -> Self {
        Self { elapsed, ..self }
    }
}

/// What a one-shot child left: its standard output whole, and its standard error apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBridgeOutput {
    /// Its standard output, whole.
    pub output: Vec<u8>,
    /// Its standard error, up to the bounds' cap.
    pub errors: Vec<u8>,
    /// Whether more standard error was read, and dropped, than was kept.
    pub errors_cut: bool,
}

/// How a session ended once its input was closed: its command's own exit status, read from its
/// marker, and its standard error apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBridgeSessionEnd {
    pub exit: i32,
    pub errors: Vec<u8>,
    pub errors_cut: bool,
}

/// Which of a child's two streams a reader's end is of.
#[derive(Debug, Clone, Copy)]
enum Stream {
    Output,
    Errors,
}

/// What a reader does past its cap: the output refuses, the errors keep their first bytes and
/// read the rest unkept, so that the pipe never fills.
#[derive(Debug, Clone, Copy)]
enum Overflow {
    Refuse,
    Cut,
}

/// What a reader read to its stream's end.
enum StreamRead {
    /// The bytes kept, and whether more were read and dropped.
    Ended { kept: Vec<u8>, cut: bool },
    /// More than the cap, which the stream refuses.
    TooLong,
    /// The read failed.
    Failed,
}

/// Reads `stream` to its end, keeping at most `limit` bytes.
fn read_kept(mut stream: Box<dyn Read + Send>, limit: usize, overflow: Overflow) -> StreamRead {
    let mut kept = Vec::new();
    let mut cut = false;
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return StreamRead::Ended { kept, cut },
            Ok(count) => {
                let room = limit.saturating_sub(kept.len());
                if count > room {
                    match overflow {
                        Overflow::Refuse => return StreamRead::TooLong,
                        Overflow::Cut => cut = true,
                    }
                }
                kept.extend_from_slice(&buffer[..count.min(room)]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return StreamRead::Failed,
        }
    }
}

/// The readers of a child's streams, each on a thread of its own, so that no pipe can fill; their
/// ends arrive on one channel. A session's output is read by lines instead
/// ([`InputBridgeProcess::next_line`]), so its readers read its errors alone.
struct Readers {
    ends: mpsc::Receiver<(Stream, StreamRead)>,
    reads_output: bool,
    output: Option<StreamRead>,
    errors: Option<StreamRead>,
}

impl Readers {
    fn start(
        output: Option<Box<dyn Read + Send>>,
        output_limit: usize,
        errors: Box<dyn Read + Send>,
        errors_limit: usize,
    ) -> io::Result<Self> {
        let (sender, ends) = mpsc::channel();
        let reads_output = output.is_some();
        let streams = output
            .map(|stream| (stream, Stream::Output, output_limit, Overflow::Refuse))
            .into_iter()
            .chain([(errors, Stream::Errors, errors_limit, Overflow::Cut)]);
        for (stream, which, limit, overflow) in streams {
            let sender = sender.clone();
            // A reader is not joined: it ends with its stream, and its end is what it sends. One
            // whose end nobody waits for any more has nobody to tell it to.
            let _reader = thread::Builder::new()
                .name("actingcommand-inputbridge-reader".to_owned())
                .spawn(move || {
                    let read = read_kept(stream, limit, overflow);
                    sender.send((which, read)).ok();
                })?;
        }
        Ok(Self {
            ends,
            reads_output,
            output: None,
            errors: None,
        })
    }

    fn note(&mut self, (which, read): (Stream, StreamRead)) {
        match which {
            Stream::Output => self.output = Some(read),
            Stream::Errors => self.errors = Some(read),
        }
    }

    /// Takes every end that arrived.
    fn poll(&mut self) {
        while let Ok(end) = self.ends.try_recv() {
            self.note(end);
        }
    }

    fn all_ended(&self) -> bool {
        self.errors.is_some() && (!self.reads_output || self.output.is_some())
    }

    /// Waits up to `span` for the ends still to come; whether every stream ended.
    fn settle(&mut self, span: Duration) -> bool {
        let deadline = Instant::now() + span;
        while !self.all_ended() {
            match self
                .ends
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(end) => self.note(end),
                Err(_) => return false,
            }
        }
        true
    }

    /// The cause a stream gives on its own.
    fn stream_problem(&self) -> Option<InputBridgeChildProblem> {
        match (&self.output, &self.errors) {
            (Some(StreamRead::TooLong), _) => Some(InputBridgeChildProblem::AnswerTooLong),
            (Some(StreamRead::Failed), _) => Some(InputBridgeChildProblem::AnswerUnreadable),
            (_, Some(StreamRead::Failed | StreamRead::TooLong)) => {
                Some(InputBridgeChildProblem::ErrorsUnreadable)
            }
            _ => None,
        }
    }

    /// The errors kept, and whether some were dropped, once they ended.
    fn take_errors(&mut self) -> Option<(Vec<u8>, bool)> {
        match self.errors.take() {
            Some(StreamRead::Ended { kept, cut }) => Some((kept, cut)),
            _ => None,
        }
    }
}

/// Workflow #437 InputBridge S1a: whether a session's `line` is its exit marker alone: the shell
/// says its command ended.
fn is_exit_marker(line: &[u8]) -> bool {
    split_inputbridge_exit(line).is_ok_and(|(before, _)| before.trim_ascii().is_empty())
}

/// The resource error of streams that did not end after their child did, or was ended.
pub(super) fn unconfirmed_readers() -> DeviceError {
    DeviceError::fatal("inputbridge output reader remains open at close deadline")
        .with_resource_close_cause(
            DeviceResourceKind::PipeReader,
            DeviceResourceClosePhase::WorkerJoin,
            INPUTBRIDGE_BACKEND,
            None,
            None,
            DeviceResourceQuiescence::Unconfirmed,
            1,
        )
}

/// Whether a session's output reaches its end within the end wait, its lines read and dropped.
fn lines_end(process: &mut dyn InputBridgeProcess, limit: usize) -> bool {
    let until = process.elapsed().saturating_add(INPUTBRIDGE_END_WAIT);
    loop {
        let left = until.saturating_sub(process.elapsed());
        if left.is_zero() {
            return false;
        }
        match process.next_line(left, limit) {
            InputBridgeLine::Line(_) | InputBridgeLine::Nothing => {}
            // Each of these ends the reading of the output (or there was none).
            InputBridgeLine::Ended
            | InputBridgeLine::TooLong
            | InputBridgeLine::Unreadable
            | InputBridgeLine::ReaderNotStarted => return true,
        }
    }
}

/// Ends `process` with `problem` as the cause, then waits for its streams: `readers`, and its
/// output's lines when `lines` names their limit (a session). [`InputBridgeChildProblem::NotEnded`]
/// when its end cannot be confirmed (the cleanup error carries the unconfirmed resource); streams
/// that do not end after it are an unconfirmed reader beside the cause.
fn end_child(
    process: &mut dyn InputBridgeProcess,
    readers: Option<&mut Readers>,
    lines: Option<usize>,
    problem: InputBridgeProblem,
) -> InputBridgeRefused {
    let mut refused = InputBridgeRefused::of(problem);
    if let Err(cleanup) = process.end()
        && cleanup.resource_quiescence() != Some(DeviceResourceQuiescence::Confirmed)
    {
        refused.problem = InputBridgeProblem::Child(InputBridgeChildProblem::NotEnded);
        refused.unconfirmed = Some(Box::new(cleanup));
        return refused.after(process.elapsed());
    }
    let readers_ended = readers.is_none_or(|readers| readers.settle(INPUTBRIDGE_END_WAIT));
    let lines_ended = lines.is_none_or(|limit| lines_end(process, limit));
    if !(readers_ended && lines_ended) {
        refused.unconfirmed = Some(Box::new(unconfirmed_readers()));
    }
    refused.after(process.elapsed())
}

impl InputBridgeSource {
    /// Runs one command of the set to its end: a status command within the bounds' status wait,
    /// its output up to the status cap; the frame within the frame wait, its output up to a
    /// header and the picture cap. Its standard input is from nowhere (a child given a pipe has it
    /// closed at once); its output is kept whole and its errors apart, each on a reader of its
    /// own; it is looked at every `poll`, and past its wait it is ended and its end confirmed.
    pub fn run_once(
        &self,
        command: InputBridgeCommand,
    ) -> Result<InputBridgeOutput, InputBridgeRefused> {
        let (wait, output_limit) = match command.way() {
            InputBridgeWay::Shell => (self.bounds.status_wait, self.bounds.status_limit),
            InputBridgeWay::ExecOut => (
                self.bounds.frame_wait,
                INPUTBRIDGE_FRAME_HEADER_BYTES.saturating_add(self.bounds.picture_limit),
            ),
        };
        run_one_shot(
            &*self.launcher,
            &self.invocation(command),
            &self.bounds,
            wait,
            output_limit,
        )
    }

    /// Starts the session and reads its hello within the bounds' hello wait: a hello of the
    /// protocol `inputbridge/1` whose input is available. Anything else ends the child; nothing
    /// was asked of it. Workflow #437 InputBridge S1a: a first line that is the exit marker alone
    /// is a child that ended by itself before any hello; its end is read as a close reads one
    /// ([`InputBridgeProblem::EndedWithoutHello`] with its exit status, or what that read met).
    /// Workflow #515 ACIPB-T1A: a hello that does not list protocol version 2 ends the child too
    /// ([`InputBridgeProblem::VersionUnsupported`]). Nothing is written: the handshake is
    /// [`InputBridgeSession::handshake`]'s.
    pub fn open_session(
        &self,
    ) -> Result<(InputBridgeSession, InputBridgeHello), InputBridgeRefused> {
        let invocation = self.invocation(InputBridgeCommand::Session);
        let mut process = self
            .launcher
            .launch(&invocation)
            .map_err(|_| InputBridgeRefused::child(InputBridgeChildProblem::NotStarted))?;
        let limit = self.bounds.line_limit;
        let Some(input) = process.input() else {
            return Err(end_child(
                &mut *process,
                None,
                Some(limit),
                InputBridgeProblem::Child(InputBridgeChildProblem::RequestNotWritten),
            ));
        };
        let Some(errors) = process.errors() else {
            return Err(end_child(
                &mut *process,
                None,
                Some(limit),
                InputBridgeProblem::Child(InputBridgeChildProblem::ErrorsUnreadable),
            ));
        };
        let Ok(readers) = Readers::start(None, 0, errors, self.bounds.errors_limit) else {
            return Err(end_child(
                &mut *process,
                None,
                Some(limit),
                InputBridgeProblem::Child(InputBridgeChildProblem::ReadersNotStarted),
            ));
        };
        let mut session = InputBridgeSession {
            process,
            input: Some(input),
            readers,
            bounds: self.bounds,
            clock: Arc::clone(&self.clock),
            asked: 0,
            gestures: 0,
            refused: false,
            ending: None,
            idle_timeout: Duration::ZERO,
            answered_at: Duration::ZERO,
            ended: false,
        };
        let line = match session.line_within(self.bounds.hello_wait) {
            Ok(line) => line,
            Err(problem) => return Err(session.refuse(InputBridgeProblem::Child(problem))),
        };
        if is_exit_marker(&line) {
            let mut rest = line;
            rest.push(b'\n');
            return Err(match session.tail(rest) {
                Ok((end, elapsed)) => {
                    InputBridgeRefused::of(InputBridgeProblem::EndedWithoutHello { exit: end.exit })
                        .after(elapsed)
                }
                Err(refused) => refused,
            });
        }
        let hello = match read_inputbridge_hello(&line) {
            Ok(hello) => hello,
            Err(unreadable) => {
                return Err(session.refuse(InputBridgeProblem::Unreadable(unreadable)));
            }
        };
        if !hello.supports_v2 {
            return Err(session.refuse(InputBridgeProblem::VersionUnsupported));
        }
        if !hello.input_available {
            return Err(session.refuse(InputBridgeProblem::InputUnavailable));
        }
        session.idle_timeout = Duration::from_millis(hello.idle_timeout_ms);
        Ok((session, hello))
    }
}

/// One-shot `invocation` through `launcher`, within `wait`, its output kept up to `output_limit`.
fn run_one_shot(
    launcher: &dyn InputBridgeLauncher,
    invocation: &InputBridgeInvocation,
    bounds: &InputBridgeBounds,
    wait: Duration,
    output_limit: usize,
) -> Result<InputBridgeOutput, InputBridgeRefused> {
    let mut process = launcher
        .launch(invocation)
        .map_err(|_| InputBridgeRefused::child(InputBridgeChildProblem::NotStarted))?;
    // A one-shot child is asked nothing: a pipe it was given for its input is closed at once.
    drop(process.input());
    let (Some(output), Some(errors)) = (process.output(), process.errors()) else {
        return Err(end_child(
            &mut *process,
            None,
            None,
            InputBridgeProblem::Child(InputBridgeChildProblem::AnswerUnreadable),
        ));
    };
    let Ok(mut readers) = Readers::start(Some(output), output_limit, errors, bounds.errors_limit)
    else {
        return Err(end_child(
            &mut *process,
            None,
            None,
            InputBridgeProblem::Child(InputBridgeChildProblem::ReadersNotStarted),
        ));
    };
    loop {
        readers.poll();
        if let Some(problem) = readers.stream_problem() {
            return Err(end_child(
                &mut *process,
                Some(&mut readers),
                None,
                InputBridgeProblem::Child(problem),
            ));
        }
        let seen = match process.ended() {
            Ok(true) => break,
            Ok(false) if process.elapsed() >= wait => InputBridgeChildProblem::NoAnswerInTime,
            Ok(false) => match process.pause(bounds.poll) {
                Ok(()) => continue,
                Err(_) => InputBridgeChildProblem::StateUnreadable,
            },
            Err(_) => InputBridgeChildProblem::StateUnreadable,
        };
        return Err(end_child(
            &mut *process,
            Some(&mut readers),
            None,
            InputBridgeProblem::Child(seen),
        ));
    }
    let elapsed = process.elapsed();
    if !readers.settle(INPUTBRIDGE_END_WAIT) {
        // The child ended, but a stream of it did not: its answer is cut short where it stands.
        let mut refused = InputBridgeRefused::child(InputBridgeChildProblem::AnswerIncomplete);
        refused.unconfirmed = Some(Box::new(unconfirmed_readers()));
        return Err(refused.after(elapsed));
    }
    if let Some(problem) = readers.stream_problem() {
        return Err(InputBridgeRefused::child(problem).after(elapsed));
    }
    let output = match readers.output.take() {
        Some(StreamRead::Ended { kept, .. }) => kept,
        _ => {
            return Err(
                InputBridgeRefused::child(InputBridgeChildProblem::AnswerUnreadable).after(elapsed),
            );
        }
    };
    let Some((errors, errors_cut)) = readers.take_errors() else {
        return Err(
            InputBridgeRefused::child(InputBridgeChildProblem::ErrorsUnreadable).after(elapsed),
        );
    };
    Ok(InputBridgeOutput {
        output,
        errors,
        errors_cut,
    })
}

/// A JSONL session of the module (the coordinator's rulings of 12-06, 4): its hello read, then one
/// request line and one answer line at a time, each request under an `id` of its own;
/// [`Self::close`] closes its input and reads its exit. A request whose answer cannot be read ends
/// the session and its child, so a session is used again only after an answer it read.
/// Workflow #515 ACIPB-T1A: its handshake first ([`Self::handshake`]); then the session's
/// `capabilities` and the frames of each gesture, each a step of its own (Workflow #515
/// FREE-TOUCH: no bind, no unbind).
pub struct InputBridgeSession {
    process: Box<dyn InputBridgeProcess>,
    input: Option<Box<dyn Write + Send>>,
    readers: Readers,
    bounds: InputBridgeBounds,
    /// Workflow #515 S2b: where the phone's own time of its done answers goes.
    clock: Arc<InputBridgePhoneClock>,
    asked: u64,
    /// ACIPB-T1A: the gestures begun ([`Self::next_gesture`]).
    gestures: u64,
    /// ACIPB-T1A: whether a refusal that kept the connection alive was answered.
    refused: bool,
    /// ACIPB-T1A: the exit an answer whose connection is closing calls for, once one came.
    ending: Option<InputBridgeSessionExit>,
    /// Workflow #515 ACIPB-WIRE: how long the module lets the session stay idle, its hello's
    /// `idle_timeout_ms`.
    idle_timeout: Duration,
    /// Workflow #515 ACIPB-KEEP: when the session's last answer was read, on its child's own
    /// clock.
    answered_at: Duration,
    /// Workflow #515 ACIPB-KEEP: whether the child's end was read, or the Runtime ended it: its
    /// `Drop` then leaves it as it is.
    ended: bool,
}

impl fmt::Debug for InputBridgeSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InputBridgeSession")
            .field("asked", &self.asked)
            .field("gestures", &self.gestures)
            .field("refused", &self.refused)
            .field("ending", &self.ending)
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}

impl InputBridgeSession {
    /// Workflow #515 ACIPB-T1A: the handshake, after the hello: a `ping` under the session's first
    /// `id`, its answer read within the bounds' answer wait; the ping's own answer done is the
    /// handshake done. A line under `__v2_init__` is the module's own handshake refused (`BUSY`
    /// when another writer holds the seat), never an answer of another `id`; so is a failing
    /// answer to the ping. A refused handshake closes the session's input and reads its end:
    /// [`InputBridgeProblem::HandshakeRefused`], with what of the end could not be confirmed. A
    /// ping that could not be written still reads the line the module left before it ended (a
    /// refused handshake ends the child before it reads its input); any other end ends the child,
    /// its cause given. ACIPB-T1A's fix: an exit marker in the answer's place is a session that
    /// ended at the handshake, its exit kept ([`InputBridgeProblem::HandshakeEnded`]).
    pub fn handshake(mut self) -> Result<Self, InputBridgeRefused> {
        let asked_at = self.clock.now();
        let (id, written) = self.send(&InputBridgeRequest::Ping);
        let not_written = InputBridgeProblem::Child(InputBridgeChildProblem::RequestNotWritten);
        let answer = match self.line_within(self.bounds.answer_wait) {
            Ok(answer) => answer,
            Err(_) if !written => return Err(self.refuse(not_written)),
            Err(problem) => return Err(self.refuse(InputBridgeProblem::Child(problem))),
        };
        self.answered_at = self.process.elapsed();
        if is_exit_marker(&answer) {
            return Err(self.ended_in_handshake(answer));
        }
        let read = read_inputbridge_handshake_answer(&answer, &id);
        if !written && !matches!(read, Ok(InputBridgeAnswer::Failed(_))) {
            return Err(self.refuse(not_written));
        }
        match read {
            Ok(InputBridgeAnswer::Done(())) => {
                self.note_phone_time(asked_at, &InputBridgeRequest::Ping, &answer);
                Ok(self)
            }
            Ok(InputBridgeAnswer::Failed(failure)) => {
                let problem = InputBridgeProblem::HandshakeRefused { failure };
                Err(match self.tail(Vec::new()) {
                    Ok((_, elapsed)) => InputBridgeRefused::of(problem).after(elapsed),
                    Err(closed) => InputBridgeRefused { problem, ..closed },
                })
            }
            Err(unreadable) => Err(self.refuse(InputBridgeProblem::Unreadable(unreadable))),
        }
    }

    /// ACIPB-T1A: asks the session's `capabilities`: the screen's size and rotation and the most
    /// contacts, or the failure it names. A failing answer hands the session back running; any
    /// other end ends the child, its cause given.
    pub fn capabilities(
        self,
    ) -> Result<(Self, InputBridgeAnswer<InputBridgeCapabilities>), InputBridgeRefused> {
        self.exchange(
            &InputBridgeRequest::Capabilities,
            read_inputbridge_capabilities_answer,
        )
    }

    /// ACIPB-T1A: the `gesture_id` of the session's next gesture, which every frame of that
    /// gesture carries.
    pub fn next_gesture(&mut self) -> InputBridgeGestureId {
        self.gestures += 1;
        InputBridgeGestureId::numbered(self.gestures)
    }

    /// S1a: sends a frame of a gesture: its answer read as the dispatch, or as the failure it
    /// names, as [`Self::capabilities`] reads its own. ACIPB-T1A: the frame carries the gesture's
    /// `gesture_id` (Workflow #515 FREE-TOUCH: and no binding's generation).
    pub fn touch(
        self,
        gesture_id: &InputBridgeGestureId,
        touch: &InputBridgeTouch,
    ) -> Result<(Self, InputBridgeAnswer<InputBridgeDispatch>), InputBridgeRefused> {
        let request = InputBridgeRequest::Touch {
            gesture_id: gesture_id.clone(),
            touch: touch.clone(),
        };
        self.exchange(&request, read_inputbridge_touch_answer)
    }

    /// Workflow #515 ACIPB-WIRE: how long the module lets the session stay idle, as its hello said
    /// (`idle_timeout_ms`).
    pub const fn idle_timeout(&self) -> Duration {
        self.idle_timeout
    }

    /// ACIPB-T1A: whether an answer said the session's connection is closing: the module ends it,
    /// and it takes no request more (ACIPB-T1A's fix: nothing more is written to it; a request asked
    /// of it reads its end instead, [`InputBridgeChildProblem::RequestNotWritten`]).
    pub const fn closing(&self) -> bool {
        self.ending.is_some()
    }

    /// ACIPB-T1A: the exit the session's answers call for: the one a closing answer called for,
    /// else 2 after a refusal that kept the connection alive, else 0.
    pub const fn expected_exit(&self) -> InputBridgeSessionExit {
        match self.ending {
            Some(exit) => exit,
            None if self.refused => InputBridgeSessionExit::Refused,
            None => InputBridgeSessionExit::Done,
        }
    }

    /// Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 5 and
    /// 12): whether the session, kept since its last answer, may take another gesture: no answer
    /// said its connection is closing; it took fewer requests than the bounds' `session_requests`;
    /// less time passed since its last answer, on its child's own clock, than its hello's idle time
    /// less [`INPUTBRIDGE_IDLE_MARGIN_MS`]; its child has not ended and its errors read without
    /// fault; and no line came that nothing asked for (read here and dropped, so that it is never
    /// taken for the next request's answer). Nothing is written. A session that may not is its
    /// caller's to close before another opens.
    pub fn reusable(&mut self) -> bool {
        if self.closing() || self.asked >= self.bounds.session_requests {
            return false;
        }
        let idle = self.process.elapsed().saturating_sub(self.answered_at);
        let limit = self
            .idle_timeout
            .saturating_sub(Duration::from_millis(INPUTBRIDGE_IDLE_MARGIN_MS));
        if idle >= limit || !matches!(self.process.ended(), Ok(false)) {
            return false;
        }
        self.readers.poll();
        if self.readers.stream_problem().is_some() {
            return false;
        }
        matches!(
            self.process
                .next_line(Duration::ZERO, self.bounds.line_limit),
            InputBridgeLine::Nothing
        )
    }

    /// Writes `request` as one line under the session's next `id`: the `id`, and whether the line
    /// was written.
    fn send(&mut self, request: &InputBridgeRequest) -> (InputBridgeRequestId, bool) {
        self.asked += 1;
        let id = InputBridgeRequestId::numbered(self.asked);
        let mut line = request.line(&id).into_bytes();
        line.push(b'\n');
        let written = self
            .input
            .as_mut()
            .is_some_and(|input| input.write_all(&line).and_then(|()| input.flush()).is_ok());
        (id, written)
    }

    /// Sends `request` as one line under the session's next `id` and reads its one answer line
    /// within the bounds' answer wait with `read`. A request not written, an answer that does not
    /// come and one `read` refuses end the child, its cause given. ACIPB-T1A: a failing answer
    /// read is noted for the exit the session's close calls for. ACIPB-T1A's fix: a session whose
    /// connection is closing is written nothing ([`Self::unwritten_closing`]).
    fn exchange<T>(
        mut self,
        request: &InputBridgeRequest,
        read: impl FnOnce(
            &[u8],
            &InputBridgeRequestId,
        ) -> Result<InputBridgeAnswer<T>, InputBridgeUnreadable>,
    ) -> Result<(Self, InputBridgeAnswer<T>), InputBridgeRefused> {
        if self.ending.is_some() {
            return Err(self.unwritten_closing());
        }
        let asked_at = self.clock.now();
        let (id, written) = self.send(request);
        if !written {
            return Err(self.refuse(InputBridgeProblem::Child(
                InputBridgeChildProblem::RequestNotWritten,
            )));
        }
        let answer = match self.line_within(self.bounds.answer_wait) {
            Ok(answer) => answer,
            Err(problem) => return Err(self.refuse(InputBridgeProblem::Child(problem))),
        };
        self.answered_at = self.process.elapsed();
        if is_exit_marker(&answer) {
            return Err(self.ended_before(answer));
        }
        match read(&answer, &id) {
            Ok(read) => {
                match &read {
                    InputBridgeAnswer::Failed(failure) => self.note(*failure),
                    InputBridgeAnswer::Done(_) => {
                        self.note_phone_time(asked_at, request, &answer);
                    }
                }
                Ok((self, read))
            }
            Err(unreadable) => Err(self.refuse(InputBridgeProblem::Unreadable(unreadable))),
        }
    }

    /// ACIPB-T1A: notes a failing answer: a refusal whose connection stays alive, or the exit the
    /// end of a connection that is closing calls for.
    fn note(&mut self, failure: InputBridgeFailure) {
        match failure.connection {
            InputBridgeConnection::KeepAlive => self.refused = true,
            InputBridgeConnection::Closing => {
                self.ending = Some(InputBridgeSessionExit::closed_by(failure));
            }
        }
    }

    /// Workflow #515 S2b: hands the phone's own time that the done `answer` to `request` carries,
    /// when it has one, to the clock, with the host's time read before the request was written.
    fn note_phone_time(&self, asked_at: Instant, request: &InputBridgeRequest, answer: &[u8]) {
        if let Some(phone_ns) = read_inputbridge_phone_time(answer, request) {
            self.clock.touch_answered(asked_at, phone_ns);
        }
    }

    /// S1a: the child ended before an answer, its exit `marker` in the answer's place: its end is
    /// read as a close reads one; the answer is incomplete.
    fn ended_before(self, marker: Vec<u8>) -> InputBridgeRefused {
        let mut rest = marker;
        rest.push(b'\n');
        match self.tail(rest) {
            Ok((_, elapsed)) => {
                InputBridgeRefused::child(InputBridgeChildProblem::AnswerIncomplete).after(elapsed)
            }
            Err(refused) => refused,
        }
    }

    /// ACIPB-T1A's fix: the child ended after its hello and before the handshake's answer, its exit
    /// `marker` in the answer's place: [`InputBridgeProblem::HandshakeEnded`] with the exit the
    /// marker says, its end read as a close reads one, with what of that end could not be
    /// confirmed.
    fn ended_in_handshake(self, marker: Vec<u8>) -> InputBridgeRefused {
        let said = split_inputbridge_exit(&marker).map(|(_, exit)| exit);
        let Ok(exit) = said else {
            return self.ended_before(marker);
        };
        let problem = InputBridgeProblem::HandshakeEnded { exit };
        let mut rest = marker;
        rest.push(b'\n');
        match self.tail(rest) {
            Ok((_, elapsed)) => InputBridgeRefused::of(problem).after(elapsed),
            Err(closed) => InputBridgeRefused { problem, ..closed },
        }
    }

    /// ACIPB-T1A's fix: a request asked of a session whose connection is closing: nothing is
    /// written; the session's end is read as a close reads one, the module ending it by itself:
    /// [`InputBridgeChildProblem::RequestNotWritten`], with what of that end could not be
    /// confirmed.
    fn unwritten_closing(self) -> InputBridgeRefused {
        let problem = InputBridgeProblem::Child(InputBridgeChildProblem::RequestNotWritten);
        match self.tail(Vec::new()) {
            Ok((_, elapsed)) => InputBridgeRefused::of(problem).after(elapsed),
            Err(closed) => InputBridgeRefused { problem, ..closed },
        }
    }

    /// S1a: the time since the session's child started, on its own clock.
    pub fn elapsed(&self) -> Duration {
        self.process.elapsed()
    }

    /// S1a: waits until `at` of the child's own time, looking at it every `poll`; a child that
    /// ends meanwhile stops the wait (the next request finds the session ended). Whether it ended
    /// that cannot be read ends it, its cause given.
    pub fn hold_until(mut self, at: Duration) -> Result<Self, InputBridgeRefused> {
        loop {
            let left = at.saturating_sub(self.process.elapsed());
            if left.is_zero() {
                return Ok(self);
            }
            match self.process.ended() {
                Ok(true) => return Ok(self),
                Ok(false) => {}
                Err(_) => {
                    return Err(self.refuse(InputBridgeProblem::Child(
                        InputBridgeChildProblem::StateUnreadable,
                    )));
                }
            }
            if self.process.pause(left.min(self.bounds.poll)).is_err() {
                return Err(self.refuse(InputBridgeProblem::Child(
                    InputBridgeChildProblem::StateUnreadable,
                )));
            }
        }
    }

    /// Closes the session's input, so the module ends it, and reads what follows within the
    /// bounds' close wait: the exit marker alone, then the child's end. Anything else beside the
    /// marker is unreadable.
    pub fn close(self) -> Result<InputBridgeSessionEnd, InputBridgeRefused> {
        self.close_timed().map(|(end, _)| end)
    }

    /// S1a: [`Self::close`], with the child's own time at its end. Workflow #515 ACIPB-T1A: after
    /// an answer whose connection is closing the module ends the session by itself: its exit
    /// marker and its end are read here as they are after any close.
    pub fn close_timed(self) -> Result<(InputBridgeSessionEnd, Duration), InputBridgeRefused> {
        self.tail(Vec::new())
    }

    /// Closes the session's input and reads what follows within the bounds' close wait, after
    /// `rest`, what was already read of it: the exit marker alone, then the child's end.
    fn tail(
        mut self,
        mut rest: Vec<u8>,
    ) -> Result<(InputBridgeSessionEnd, Duration), InputBridgeRefused> {
        drop(self.input.take());
        let until = self
            .process
            .elapsed()
            .saturating_add(self.bounds.close_wait);
        loop {
            let left = until.saturating_sub(self.process.elapsed());
            if left.is_zero() {
                return Err(self.refuse(InputBridgeProblem::Child(
                    InputBridgeChildProblem::NoAnswerInTime,
                )));
            }
            let seen = match self
                .process
                .next_line(left.min(self.bounds.poll), self.bounds.line_limit)
            {
                InputBridgeLine::Line(line) => {
                    rest.extend_from_slice(&line);
                    rest.push(b'\n');
                    continue;
                }
                InputBridgeLine::Nothing => continue,
                InputBridgeLine::Ended => break,
                InputBridgeLine::TooLong => InputBridgeChildProblem::AnswerTooLong,
                InputBridgeLine::Unreadable => InputBridgeChildProblem::AnswerUnreadable,
                InputBridgeLine::ReaderNotStarted => InputBridgeChildProblem::ReadersNotStarted,
            };
            return Err(self.refuse(InputBridgeProblem::Child(seen)));
        }
        loop {
            let seen = match self.process.ended() {
                Ok(true) => break,
                Ok(false) if self.process.elapsed() >= until => {
                    InputBridgeChildProblem::NoAnswerInTime
                }
                Ok(false) => match self.process.pause(self.bounds.poll) {
                    Ok(()) => continue,
                    Err(_) => InputBridgeChildProblem::StateUnreadable,
                },
                Err(_) => InputBridgeChildProblem::StateUnreadable,
            };
            return Err(self.refuse(InputBridgeProblem::Child(seen)));
        }
        // Workflow #515 ACIPB-KEEP: the child's end is read; nothing is left to end.
        self.ended = true;
        let elapsed = self.process.elapsed();
        if !self.readers.settle(INPUTBRIDGE_END_WAIT) {
            let mut refused = InputBridgeRefused::child(InputBridgeChildProblem::AnswerIncomplete);
            refused.unconfirmed = Some(Box::new(unconfirmed_readers()));
            return Err(refused.after(elapsed));
        }
        if let Some(problem) = self.readers.stream_problem() {
            return Err(InputBridgeRefused::child(problem).after(elapsed));
        }
        let Some((errors, errors_cut)) = self.readers.take_errors() else {
            return Err(
                InputBridgeRefused::child(InputBridgeChildProblem::ErrorsUnreadable).after(elapsed),
            );
        };
        let exit = match split_inputbridge_exit(&rest) {
            Ok((before, exit)) if before.trim_ascii().is_empty() => exit,
            Ok(_) => {
                return Err(InputBridgeRefused::of(InputBridgeProblem::Unreadable(
                    InputBridgeUnreadable::OutputUnexpected,
                ))
                .after(elapsed));
            }
            Err(unreadable) => {
                return Err(
                    InputBridgeRefused::of(InputBridgeProblem::Unreadable(unreadable))
                        .after(elapsed),
                );
            }
        };
        Ok((
            InputBridgeSessionEnd {
                exit,
                errors,
                errors_cut,
            },
            elapsed,
        ))
    }

    /// The next line of the session's output within `wait`. A child that ended gives the lines it
    /// left within the end wait; after them its answer is incomplete.
    fn line_within(&mut self, wait: Duration) -> Result<Vec<u8>, InputBridgeChildProblem> {
        let until = self.process.elapsed().saturating_add(wait);
        let limit = self.bounds.line_limit;
        loop {
            self.readers.poll();
            if let Some(problem) = self.readers.stream_problem() {
                return Err(problem);
            }
            let left = until.saturating_sub(self.process.elapsed());
            if left.is_zero() {
                return Err(InputBridgeChildProblem::NoAnswerInTime);
            }
            match self.process.next_line(left.min(self.bounds.poll), limit) {
                InputBridgeLine::Line(line) => return Ok(line),
                InputBridgeLine::Nothing => {}
                InputBridgeLine::Ended => return Err(InputBridgeChildProblem::AnswerIncomplete),
                InputBridgeLine::TooLong => return Err(InputBridgeChildProblem::AnswerTooLong),
                InputBridgeLine::Unreadable => {
                    return Err(InputBridgeChildProblem::AnswerUnreadable);
                }
                InputBridgeLine::ReaderNotStarted => {
                    return Err(InputBridgeChildProblem::ReadersNotStarted);
                }
            }
            match self.process.ended() {
                Ok(false) => {}
                Ok(true) => {
                    return match self.process.next_line(INPUTBRIDGE_END_WAIT, limit) {
                        InputBridgeLine::Line(line) => Ok(line),
                        _ => Err(InputBridgeChildProblem::AnswerIncomplete),
                    };
                }
                Err(_) => return Err(InputBridgeChildProblem::StateUnreadable),
            }
        }
    }

    /// Ends the session's child with `problem` as the cause ([`end_child`]). Workflow #515
    /// ACIPB-KEEP: the Runtime ended it, whether or not its end was confirmed (what was not is in
    /// the answer): its `Drop` ends nothing more.
    fn refuse(mut self, problem: InputBridgeProblem) -> InputBridgeRefused {
        drop(self.input.take());
        self.ended = true;
        end_child(
            &mut *self.process,
            Some(&mut self.readers),
            Some(self.bounds.line_limit),
            problem,
        )
    }
}

impl Drop for InputBridgeSession {
    /// Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 11): the
    /// fallback of a session dropped while its child may still run (a touch that kept it dropped
    /// without its close): its input closed and its child ended. What that end meets has no one to
    /// read it; a close that must be confirmed is the touch's own close.
    fn drop(&mut self) {
        if !self.ended {
            self.ended = true;
            drop(self.input.take());
            self.process.end().ok();
        }
    }
}
