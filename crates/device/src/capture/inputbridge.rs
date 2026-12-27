// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #437 InputBridge S0 (the coordinator's rulings of 12-06, 2, 3, 4, 7, 10, 11 and 19):
//! what an Android handset's touch and frames through its InputBridge module are built from
//! (Workflow #515 ACIPB-WIRE wires it in: [`acipb`]).
//!
//! - **The closed command set** ([`command`]): the seven commands the Runtime may send (six before
//!   Workflow #515 S2c), each with its adb arguments. No other InputBridge command line can be built.
//! - **The runner** ([`run`]): one adb child per command, started through a launcher
//!   ([`InputBridgeLauncher`]: the system's processes, or a test's scripted ones), after the iOS
//!   handset's `acib` runner. A one-shot command has its standard input from nowhere and its
//!   output and errors read apart, each on a reader of its own, within its wait; past the wait the
//!   child is ended and its end confirmed, and a child whose end cannot be confirmed says so,
//!   its resources left unconfirmed. The session has its standard input through a pipe: its hello
//!   is read first, then one request line and one answer line at a time; closing its input ends
//!   it and its exit marker is read back. A shell command's exit status is read from the marker
//!   it ends with, never from adb's own.
//! - **The readers** ([`answer`], [`frame`]): the four status answers, the hello, the session's
//!   success answers and the frame's 40-byte header, each read only as far as the module's usage
//!   guide describes it; anything else is unreadable, its cause named, nothing guessed. Neither
//!   the answers' text nor the module's standard error is ever given to a record or a log.
//! - **The three classes** ([`class`]): what the exit statuses and the words the guide names
//!   tell of a gesture's end.
//!
//! The phone's serial reaches adb's command line alone: every `Debug` here shows its label.
//! Nothing here makes a gesture look human (no jitter, no made-up path): points and times are
//! sent as given.
//!
//! Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 3 to 7, 9, 10, 19, 21 to
//! 32 and 36), still wired into no backend and changing nothing the Runtime does; the slice that
//! wires it in (S1b) takes this module's allowance for unused code away:
//!
//! - **The readers** read a failing answer of the samples' shape (its `code` and, for a
//!   cancellation, its known word; never its text), the screen's rotation (a bind's before
//!   Workflow #515 FREE-TOUCH, the session's `capabilities`' since), and the three status
//!   answers of the open's self-check ([`answer`]; Workflow #515 ACIPB-T4: whatever their
//!   `schema`).
//! - **The classes** of a gesture's failure follow how far its requests went, each failure one
//!   closed cause ([`class`]).
//! - **One gesture** is one session: hello, its screen read (a bind before Workflow #515
//!   FREE-TOUCH, the session's `capabilities` since), the frame's size checked, then its plan's
//!   down, moves and up at their times on the child's own clock, then the close; an ask known
//!   to have pressed nothing after a hello is asked again by a new session ([`gesture`]; since
//!   Workflow #515 ACIPB-T1A's fix, only when the session's transport failed before its screen
//!   was read).
//! - **The open's self-check** runs the policy's, the controlled root's and the touch channel's
//!   status and judges them ([`check`]).
//!
//! Workflow #515 ACIPB-T1A: the backend is named ACIPB; its touch session speaks the module's
//! JSONL protocol version 2, still wired into no backend and changing nothing the Runtime does:
//!
//! - **The handshake**: the module's hello is its first line and must list version 2; the Runtime
//!   sends no hello, then a `ping`, whose own answer is the handshake done; the module's line under
//!   `__v2_init__` is its handshake refused (`BUSY`: another writer holds the seat) ([`run`]).
//! - **The requests** carry the keys the module takes and no other; every frame of a gesture the
//!   gesture's `gesture_id`; each `id` once in its session ([`answer`]).
//! - **The answers** are read by their disposition, connection and the word of their `code`,
//!   never their text; a word not known is an outcome not known, and a gesture whose outcome is
//!   not known is never asked again ([`class`]).
//! - **The session's exit** is one of 0, 2, 3 and 4, the one its answers call for ([`run`]).
//! - **The steps** of a session (open, its screen read and checked, one gesture, close) are each a
//!   function of their own; the gesture of S1a chains them ([`gesture`]).
//! - **Its fix** (the coordinator's work order of 12-16 on its review: without a new frame nothing
//!   is pressed again): an answer of the module is never asked again; a session that ended at the
//!   handshake is read by its exit (2 another writer's seat), never asked again; a frame that
//!   failed once something may have been pressed closes its session in the step; a session whose
//!   connection is closing is written nothing more ([`gesture`], [`run`]).
//!
//! Workflow #515 ACIPB-WIRE: the module is wired in. An instance selects its touch and its frames
//! with `touch_backend: "acipb"` and `capture_backend: "acipb"` ([`acipb`]): the touch's open is
//! the self-check and one session's handshake, each gesture one session of [`gesture`], each frame
//! one single-frame command of [`frame`]. Nothing of the module is left unused, so the allowance
//! for unused code is gone.
//!
//! Workflow #515 FREE-TOUCH: the module's touch is free: it binds no application and checks no
//! window focus, and the session's writer presses as soon as its handshake is done. Nothing binds
//! or unbinds, no frame carries a binding's generation, and before a press this layer checks the
//! screen's width, height and rotation alone, as the session's `capabilities` answer them. Which
//! window is in front nothing asks (since 0.12.185 the Runtime does not either).
//!
//! Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 1, 2, 3, 5,
//! 11 and 12; the owner's direction of 12-20): the touch keeps its writer's session. The session
//! its open's handshake made is not closed; each gesture asks its `capabilities` once on it and
//! presses. A session that may no longer be used (its child ended, a line nobody asked for, a
//! connection closing, its idle time nearly passed, its requests at their count) is closed before
//! another is opened, by its handshake alone. No `ping` keeps it alive ([`acipb`], [`run`]).
//!
//! Workflow #515 S2b (since 0.12.193): the phone's own time that the touch's answers carry is kept
//! ([`clock`]), one clock for each application ([`InputBridgeSource::with_clock`]), so that a later
//! slice can tell when a frame was taken on the host's clock. Nothing reads it yet.
//!
//! Workflow #515 S2c (since 0.12.193): the frames as one stream instead of one command each
//! ([`stream`]): the seventh command of the set, its frames read as they come ([`frame`]), and a
//! capture given only a frame taken after its floor, told by [`clock`]. Wired into no backend yet:
//! the capture `acipb` still takes each frame by its own command.

pub mod acipb;
pub mod answer;
pub mod check;
pub mod class;
pub mod clock;
pub mod command;
pub mod frame;
pub mod gesture;
pub mod run;
pub mod stream;

// Workflow #515 ACIPB-T4: the device crate's gate of this slice (exec gate map row "#515
// ACIPB-T4").
#[cfg(test)]
mod gate_515_acipb_t4;
// Workflow #437 InputBridge S0: the device crate's gate of this slice (exec gate map row "#437
// IB-S0").
#[cfg(test)]
mod gate_437_ib_s0;
// Workflow #437 InputBridge S1a: the device crate's gate of this slice (exec gate map row "#437
// IB-S1a").
#[cfg(test)]
mod gate_437_ib_s1a;

use crate::{DeviceResourceCloseOutcome, DeviceResult, DeviceSerial};
use clock::InputBridgePhoneClock;
use command::InputBridgeCommand;
use std::fmt;
use std::io::{self, Read, Write};
use std::process::{Child, Stdio};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// How long one status command may take before its child is ended.
pub const INPUTBRIDGE_STATUS_WAIT_MS: u64 = 10_000;
/// How long the one-frame command may take before its child is ended.
pub const INPUTBRIDGE_FRAME_WAIT_MS: u64 = 10_000;
/// How long a session's hello may take, from its child's start. Workflow #437 InputBridge S1a
/// (the coordinator's rulings of 12-06, 26): 3 s; the phones' hello came in about 0.7 s, and a
/// phone whose session another party holds sends none, so a short wait tells it.
pub const INPUTBRIDGE_HELLO_WAIT_MS: u64 = 3_000;
/// How long one answer of a session may take, from its request. S1a (rulings of 12-06, 26): 2 s;
/// the phones answered in some ten milliseconds.
pub const INPUTBRIDGE_ANSWER_WAIT_MS: u64 = 2_000;
/// How long a session may take to end once its input is closed. S1a (rulings of 12-06, 26): 3 s;
/// the phones ended theirs in about 0.9 s.
pub const INPUTBRIDGE_CLOSE_WAIT_MS: u64 = 3_000;
/// Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 25, after the iOS
/// handset's): the waits before the second and the third ask of a gesture whose ask pressed
/// nothing. Three asks at most.
pub const INPUTBRIDGE_ASK_WAITS_MS: [u64; 2] = [200, 400];
/// S1a (rulings of 12-06, 25): a gesture that has used more than this when an ask fails asks no
/// more: the longest an ask that pressed nothing takes by the session's own waits (its hello, the
/// handshake's answer since Workflow #515 ACIPB-T1A, its screen's answer (Workflow #515 FREE-TOUCH:
/// the `capabilities`' in the bind's place) and its close), so that a
/// first ask that may be asked again always is. This is the slice's own bound, as long as
/// nothing calls the gesture (the coordinator's ruling on PR 2094): the slice that wires it in
/// (S1b) has its caller pass the input's own time limit instead.
pub const INPUTBRIDGE_ASK_AGAIN_WITHIN_MS: u64 =
    INPUTBRIDGE_HELLO_WAIT_MS + 2 * INPUTBRIDGE_ANSWER_WAIT_MS + INPUTBRIDGE_CLOSE_WAIT_MS;
/// The longest line of a session read, in bytes, its line feed not counted.
pub const INPUTBRIDGE_LINE_LIMIT_BYTES: usize = 4 * 1024;
/// The longest output of a status command read, in bytes.
pub const INPUTBRIDGE_STATUS_LIMIT_BYTES: usize = 64 * 1024;
/// The standard error kept of a child, in bytes; the rest is read and dropped.
pub const INPUTBRIDGE_ERRORS_LIMIT_BYTES: usize = 64 * 1024;
/// The largest picture read, in bytes: the frame size cap of the other backends of picture.
pub const INPUTBRIDGE_PICTURE_LIMIT_BYTES: usize = super::DROIDCAST_MAX_RESPONSE_BYTES;
/// Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 5): how many
/// requests a kept session takes before the touch replaces it, at the next gesture, by a new one:
/// the module asks for a new connection near 90,000 of its 100,000. A constant of this build.
pub const INPUTBRIDGE_SESSION_REQUESTS: u64 = 90_000;
/// How often the Runtime looks at a child.
const INPUTBRIDGE_POLL: Duration = Duration::from_millis(25);
/// How long the Runtime waits for an ended child's streams, and for a child it ends.
const INPUTBRIDGE_END_WAIT: Duration = Duration::from_millis(500);
/// The backend name a child's close cause names.
const INPUTBRIDGE_BACKEND: &str = "inputbridge";

/// The bounds of the children: each wait, each cap and the time between two looks. Constants of
/// this build, not configuration; the samples of the phones may move them.
///
/// Workflow #437 InputBridge S1a: and a gesture's asks again, the waits between them
/// (`ask_waits`, slept between two sessions, when no child runs) and the time after which it
/// asks no more (`ask_again_within`, measured on its children's own times and those waits; this
/// slice's own bound until S1b's caller passes the input's time limit in its place).
///
/// Workflow #515 ACIPB-KEEP: and the requests a kept session takes before it is replaced
/// (`session_requests`, [`INPUTBRIDGE_SESSION_REQUESTS`]; a test gives a small one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeBounds {
    pub status_wait: Duration,
    pub frame_wait: Duration,
    pub hello_wait: Duration,
    pub answer_wait: Duration,
    pub close_wait: Duration,
    pub line_limit: usize,
    pub status_limit: usize,
    pub errors_limit: usize,
    pub picture_limit: usize,
    pub poll: Duration,
    pub ask_waits: [Duration; 2],
    pub ask_again_within: Duration,
    pub session_requests: u64,
}

impl InputBridgeBounds {
    /// The Runtime's bounds: the constants above and a look every 25 ms.
    pub const fn runtime() -> Self {
        Self {
            status_wait: Duration::from_millis(INPUTBRIDGE_STATUS_WAIT_MS),
            frame_wait: Duration::from_millis(INPUTBRIDGE_FRAME_WAIT_MS),
            hello_wait: Duration::from_millis(INPUTBRIDGE_HELLO_WAIT_MS),
            answer_wait: Duration::from_millis(INPUTBRIDGE_ANSWER_WAIT_MS),
            close_wait: Duration::from_millis(INPUTBRIDGE_CLOSE_WAIT_MS),
            line_limit: INPUTBRIDGE_LINE_LIMIT_BYTES,
            status_limit: INPUTBRIDGE_STATUS_LIMIT_BYTES,
            errors_limit: INPUTBRIDGE_ERRORS_LIMIT_BYTES,
            picture_limit: INPUTBRIDGE_PICTURE_LIMIT_BYTES,
            poll: INPUTBRIDGE_POLL,
            ask_waits: [
                Duration::from_millis(INPUTBRIDGE_ASK_WAITS_MS[0]),
                Duration::from_millis(INPUTBRIDGE_ASK_WAITS_MS[1]),
            ],
            ask_again_within: Duration::from_millis(INPUTBRIDGE_ASK_AGAIN_WITHIN_MS),
            session_requests: INPUTBRIDGE_SESSION_REQUESTS,
        }
    }
}

/// Where an Android handset's InputBridge is reached: the installation's adb, the phone's serial,
/// the bounds and the launcher. Its commands run through [`run`]. Workflow #515 S2b: and what is
/// known of the phone's clock.
#[derive(Clone)]
pub struct InputBridgeSource {
    adb: String,
    serial: DeviceSerial,
    bounds: InputBridgeBounds,
    launcher: Arc<dyn InputBridgeLauncher>,
    clock: Arc<InputBridgePhoneClock>,
}

impl InputBridgeSource {
    /// The phone `serial` through the adb at `adb`, the Runtime's bounds, the system's processes
    /// and a clock of its own nothing is known of yet.
    pub fn new(adb: impl Into<String>, serial: DeviceSerial) -> Self {
        Self {
            adb: adb.into(),
            serial,
            bounds: InputBridgeBounds::runtime(),
            launcher: Arc::new(SystemInputBridgeLauncher),
            clock: Arc::new(InputBridgePhoneClock::new()),
        }
    }

    /// Workflow #515 S2b: the same source on `clock`, the one the application's other sources of
    /// this phone tell and read.
    pub fn with_clock(mut self, clock: Arc<InputBridgePhoneClock>) -> Self {
        self.clock = clock;
        self
    }

    /// The same source starting its children through `launcher` (a test's scripted adb).
    pub fn with_launcher(mut self, launcher: Arc<dyn InputBridgeLauncher>) -> Self {
        self.launcher = launcher;
        self
    }

    /// The same source within `bounds`.
    pub fn with_bounds(mut self, bounds: InputBridgeBounds) -> Self {
        self.bounds = bounds;
        self
    }

    /// The child of `command` on this phone.
    pub fn invocation(&self, command: InputBridgeCommand) -> InputBridgeInvocation {
        InputBridgeInvocation {
            program: self.adb.clone(),
            serial: self.serial.clone(),
            command,
        }
    }
}

impl fmt::Debug for InputBridgeSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InputBridgeSource")
            .field("adb", &self.adb)
            .field("serial", &self.serial)
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}

/// One adb child of the closed set: the installation's adb, the phone's serial and the command.
/// Its `Debug` shows the serial's label alone ([`DeviceSerial`]); the serial reaches only the
/// arguments adb is given ([`Self::arguments`]).
#[derive(Debug, Clone)]
pub struct InputBridgeInvocation {
    program: String,
    serial: DeviceSerial,
    command: InputBridgeCommand,
}

impl InputBridgeInvocation {
    /// The adb started.
    pub fn program(&self) -> &str {
        &self.program
    }

    /// The command of the set.
    pub const fn command(&self) -> InputBridgeCommand {
        self.command
    }

    /// The arguments adb is given ([`InputBridgeCommand::adb_arguments`]).
    pub fn arguments(&self) -> Vec<String> {
        self.command.adb_arguments(&self.serial)
    }
}

/// What starts adb: the system's processes ([`SystemInputBridgeLauncher`]), or a test's scripted
/// ones.
pub trait InputBridgeLauncher: Send + Sync {
    /// Starts adb for `invocation`: its arguments, its standard input through a pipe when its
    /// command takes requests (the session) and from nowhere otherwise, its output and its errors
    /// through pipes.
    fn launch(&self, invocation: &InputBridgeInvocation)
    -> io::Result<Box<dyn InputBridgeProcess>>;
}

/// What a session's output gave within a wait ([`InputBridgeProcess::next_line`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputBridgeLine {
    /// One line, its line feed taken off.
    Line(Vec<u8>),
    /// The output ended.
    Ended,
    /// No line came within the wait.
    Nothing,
    /// A line longer than its limit.
    TooLong,
    /// The output could not be read.
    Unreadable,
    /// The reader of the output could not be started.
    ReaderNotStarted,
}

/// One started adb as the runner follows it. Its time is its own: how long since it started
/// ([`Self::elapsed`]), a wait for its end ([`Self::pause`]) and a wait for a line
/// ([`Self::next_line`]).
pub trait InputBridgeProcess: Send {
    /// Its standard input, once: a pipe for the session alone.
    fn input(&mut self) -> Option<Box<dyn Write + Send>>;
    /// Its standard output, once, read whole (a one-shot command).
    fn output(&mut self) -> Option<Box<dyn Read + Send>>;
    /// Its standard error, once.
    fn errors(&mut self) -> Option<Box<dyn Read + Send>>;
    /// Its standard output's next line within `span`, lines of at most `limit` bytes (the
    /// session; a child's output is read either whole or by lines, never both).
    fn next_line(&mut self, span: Duration, limit: usize) -> InputBridgeLine;
    /// Whether it ended.
    fn ended(&mut self) -> io::Result<bool>;
    /// The time since it started.
    fn elapsed(&self) -> Duration;
    /// Waits until it ends or `span` passes.
    fn pause(&mut self, span: Duration) -> io::Result<()>;
    /// Ends it and confirms its end ([`crate::stop_child`]).
    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome>;
}

/// The system's processes: the installation's adb, started as every adb child of the Runtime is
/// ([`crate::adb::installation_adb_command`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemInputBridgeLauncher;

impl InputBridgeLauncher for SystemInputBridgeLauncher {
    fn launch(
        &self,
        invocation: &InputBridgeInvocation,
    ) -> io::Result<Box<dyn InputBridgeProcess>> {
        let mut command = crate::adb::installation_adb_command(invocation.program())
            .map_err(|_| io::Error::other("the installation could not be read before adb"))?;
        let input = if invocation.command().takes_requests() {
            Stdio::piped()
        } else {
            Stdio::null()
        };
        command
            .args(invocation.arguments())
            .stdin(input)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = crate::adb::spawn_child(&mut command)?;
        Ok(Box::new(SystemInputBridgeProcess {
            child,
            started: Instant::now(),
            lines: None,
        }))
    }
}

/// A started adb of the system.
struct SystemInputBridgeProcess {
    child: Child,
    started: Instant,
    /// The reader of its output's lines, once a line was asked for.
    lines: Option<mpsc::Receiver<InputBridgeLine>>,
}

impl InputBridgeProcess for SystemInputBridgeProcess {
    fn input(&mut self) -> Option<Box<dyn Write + Send>> {
        self.child
            .stdin
            .take()
            .map(|stream| Box::new(stream) as Box<dyn Write + Send>)
    }

    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        self.child
            .stdout
            .take()
            .map(|stream| Box::new(stream) as Box<dyn Read + Send>)
    }

    fn errors(&mut self) -> Option<Box<dyn Read + Send>> {
        self.child
            .stderr
            .take()
            .map(|stream| Box::new(stream) as Box<dyn Read + Send>)
    }

    fn next_line(&mut self, span: Duration, limit: usize) -> InputBridgeLine {
        if self.lines.is_none() {
            let Some(stream) = self.child.stdout.take() else {
                return InputBridgeLine::Unreadable;
            };
            match read_lines(Box::new(stream), limit) {
                Ok(lines) => self.lines = Some(lines),
                Err(_) => return InputBridgeLine::ReaderNotStarted,
            }
        }
        let Some(lines) = &self.lines else {
            return InputBridgeLine::ReaderNotStarted;
        };
        match lines.recv_timeout(span) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => InputBridgeLine::Nothing,
            Err(mpsc::RecvTimeoutError::Disconnected) => InputBridgeLine::Ended,
        }
    }

    fn ended(&mut self) -> io::Result<bool> {
        self.child.try_wait().map(|status| status.is_some())
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn pause(&mut self, span: Duration) -> io::Result<()> {
        crate::adb::wait_for_child_exit(&self.child, span)
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        crate::stop_child(&mut self.child, INPUTBRIDGE_END_WAIT, INPUTBRIDGE_BACKEND)
    }
}

/// Reads `stream` line by line on a thread of its own, so that its pipe never fills: each line
/// (its line feed taken off) as it comes, a last line without a line feed when the stream ends,
/// then its end. A line longer than `limit` bytes, or a failed read, ends the reading.
fn read_lines(
    mut stream: Box<dyn Read + Send>,
    limit: usize,
) -> io::Result<mpsc::Receiver<InputBridgeLine>> {
    let (sender, lines) = mpsc::channel();
    // A reader is not joined: it ends with its stream, and its end is what it sends.
    let _reader = thread::Builder::new()
        .name("actingcommand-inputbridge-lines".to_owned())
        .spawn(move || {
            let mut pending = Vec::new();
            let mut buffer = vec![0_u8; 4096];
            loop {
                let count = match stream.read(&mut buffer) {
                    Ok(count) => count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        sender.send(InputBridgeLine::Unreadable).ok();
                        return;
                    }
                };
                if count == 0 {
                    if !pending.is_empty() {
                        sender.send(InputBridgeLine::Line(pending)).ok();
                    }
                    sender.send(InputBridgeLine::Ended).ok();
                    return;
                }
                pending.extend_from_slice(&buffer[..count]);
                while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
                    let rest = pending.split_off(end + 1);
                    let mut line = std::mem::replace(&mut pending, rest);
                    line.truncate(end);
                    if line.len() > limit {
                        sender.send(InputBridgeLine::TooLong).ok();
                        return;
                    }
                    if sender.send(InputBridgeLine::Line(line)).is_err() {
                        return;
                    }
                }
                if pending.len() > limit {
                    sender.send(InputBridgeLine::TooLong).ok();
                    return;
                }
            }
        })?;
    Ok(lines)
}
