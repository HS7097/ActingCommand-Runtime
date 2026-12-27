// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #437 InputBridge S0 (the coordinator's rulings of 12-06, 2, 3, 4, 7, 10, 11 and 19).
// adb is scripted as a child behind the launcher (`InputBridgeLauncher`), as the iOS handset's
// gates script `acib`; a scripted child's time is its own (a pause, and a wait for a line that
// gives none, add to its `elapsed`), so no clock is read and nothing sleeps. The answers are the
// module's usage guide's own examples where it gives one, as they stand; where it names members
// and gives no example, the answer is made of those members. No identifier of a phone exists
// here: the serial is a neutral fake. Workflow #515 ACIPB-T1A: the session's hello, requests and
// answers are those of the module's protocol version 2, as the samples of the phones print them
// (their identifiers replaced).

use super::answer::{
    InputBridgeAdbRootState, InputBridgeAdbRootStatus, InputBridgeAnswer, InputBridgeCapabilities,
    InputBridgeDispatch, InputBridgeDisplayState, InputBridgeDisplayStatus, InputBridgeGestureId,
    InputBridgeHello, InputBridgePoint, InputBridgePoints, InputBridgePolicyState,
    InputBridgePolicyStatus, InputBridgeRequest, InputBridgeRequestId, InputBridgeSlot,
    InputBridgeTouch, InputBridgeTouchState, InputBridgeTouchStatus, InputBridgeUnreadable,
    read_inputbridge_adb_root_status, read_inputbridge_capabilities_answer,
    read_inputbridge_display_status, read_inputbridge_hello, read_inputbridge_policy_status,
    read_inputbridge_touch_answer, read_inputbridge_touch_status, split_inputbridge_exit,
};
use super::class::{InputBridgeExit, InputBridgeTouchClass, InputBridgeTouchWord};
use super::command::{InputBridgeCommand, InputBridgeWay};
use super::frame::{
    INPUTBRIDGE_FRAME_MAGIC, InputBridgeFrameFormat, InputBridgeFrameHeader,
    InputBridgeFrameProblem, read_inputbridge_frame,
};
use super::run::{InputBridgeChildProblem, InputBridgeProblem, InputBridgeSessionEnd};
use super::{
    INPUTBRIDGE_PICTURE_LIMIT_BYTES, InputBridgeBounds, InputBridgeInvocation, InputBridgeLauncher,
    InputBridgeLine, InputBridgeProcess, InputBridgeSource,
};
use crate::{
    DeviceError, DeviceResourceCloseOutcome, DeviceResourceClosePhase, DeviceResourceKind,
    DeviceResourceQuiescence, DeviceResult, DeviceSerial,
};
use std::collections::VecDeque;
use std::io::{self, Cursor, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SERIAL: &str = "TESTSERIAL4370";
const ALIAS: &str = "neutral.inputbridge";
const ADB: &str = "neutral-adb";
const STDERR: &[u8] = b"NEUTRAL-STDERR-437";
/// Every wait of a scripted child: four looks.
const WAIT: Duration = Duration::from_millis(100);
/// The picture cap of the frame tests.
const LIMIT: usize = 64;
/// Workflow #515 S2c: the stream of frames, in its one format.
const STREAM: InputBridgeCommand = InputBridgeCommand::Stream {
    format: InputBridgeFrameFormat::Png,
};

// ---- the guide's answers ----

/// The hello of protocol version 2, as the samples print it (Workflow #515 ACIPB-T1A; Workflow #515
/// FREE-TOUCH: no bind or unbind among its commands).
const HELLO: &str = r#"{"protocol":"inputbridge\/1","service":"system_server","clock":"CLOCK_MONOTONIC","now_ns":"435083594364","max_pointers":10,"uapi_max_slots_cap":16,"max_line_bytes":65536,"idle_timeout_ms":10000,"input_available":true,"input_policy_snapshot":"idle@79@0","input_policy_failure":null,"first_dispatch_failure":null,"timestamp_window_past_ns":"250000000","timestamp_window_future_ns":"5000000","supported_commands":["hello","ping","status","capabilities","down","move","up","cancel"],"receipt_boundary":"native_dispatch_finished; application_trace_required_for_receiver_validation","type":"hello","ok":true,"supported_protocol_versions":[2],"endpoint":"rw"}"#;
/// The four status answers of the read-only self-checks (section 2), as the guide prints them.
const POLICY_ACTIVE: &str = r#"{"state":"ACTIVE"}"#;
const ADB_ROOT_OFF: &str =
    r#"{"status":"OFF", "enabled":false, "unscoped_shell_root_granted":false}"#;
const TOUCH_OK: &str = r#"{"status":"OK", "l4_quarantined":false, "display_calibrated":true}"#;
const DISPLAY_READY: &str = r#"{"status":"DISPLAY_ZERO_READY"}"#;

/// A status command's output: its answer, then the exit marker of a command that exited 0.
fn status_output(answer: &str) -> String {
    format!("{answer}\nac_inputbridge_rc=0\n")
}

/// The samples' answer to a down dispatched, under `id`, `active` contacts still down (Workflow
/// #515 ACIPB-T1A; Workflow #515 FREE-TOUCH: its thirteen members, nothing of a binding).
fn dispatched(id: &str, active: u32) -> String {
    format!(
        r#"{{"protocol_version":2,"id":"{id}","ok":true,"code":"OK","request_disposition":"EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":true,"active_pointer_count":{active},"cleanup_attempted":false,"cleanup_ok":true,"first_error":null,"error":null,"status":"NATIVE_DISPATCH_FINISHED","event_time_ns":"435120000000","down_time_ns":"435120000000","kernel_dispatch_submitted_ns":"435120110000","kernel_dispatch_completed_ns":"435120290000","release_at_ns":null,"action":0,"device_id":6,"x_precision":59.999584,"y_precision":296.29538}}"#
    )
}

/// Workflow #515 FREE-TOUCH: the samples' answer to a session's `capabilities` under `id` (in the
/// place of ACIPB-T1A's bind): 2400 x 1080, rotation 1, ten contacts.
fn screen(id: &str) -> String {
    format!(
        r#"{{"protocol_version":2,"id":"{id}","ok":true,"code":"OK","request_disposition":"EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":null,"error":null,"max_pointers":10,"device_id":6,"device_generation":50,"descriptor":"0000000000000000000000000000000000000000","device_name":"neutral_touch","display_id":0,"rotation":1,"width":2400,"height":1080,"raw_min_x":0,"raw_max_x":143999,"raw_min_y":0,"raw_max_y":319999,"device_max_slots":10,"uapi_max_slots_cap":16,"capability_outcome":"EXACT_MATCH","x_precision":59.999584,"y_precision":296.29538,"coordinate_units":"logical_display_pixels","time_units":"nanoseconds_decimal_string","pressure":"caller_supplied_normalized_value","optional_pointer_fields":["size","touch_major","touch_minor","tool_major","tool_minor","orientation"],"optional_event_fields":["at_ns","x_precision","y_precision","release_at_ns"]}}"#
    )
}

/// The samples' answer to a ping under `id` (ACIPB-T1A; Workflow #515 FREE-TOUCH: its thirteen
/// members).
fn pong(id: &str) -> String {
    format!(
        r#"{{"protocol_version":2,"id":"{id}","ok":true,"code":"OK","request_disposition":"EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":null,"error":null,"pong":true,"now_ns":"435200123456"}}"#
    )
}

// ---- requests ----

fn slot(number: u8) -> InputBridgeSlot {
    InputBridgeSlot::new(number).expect("a slot")
}

fn pressed(number: u8, x: u32, y: u32) -> InputBridgePoint {
    InputBridgePoint::pressed(slot(number), x, y)
}

fn lifted(number: u8, x: u32, y: u32) -> InputBridgePoint {
    InputBridgePoint::lifted(slot(number), x, y)
}

fn points(points: &[InputBridgePoint]) -> InputBridgePoints {
    InputBridgePoints::new(points.to_vec()).expect("points")
}

fn id(text: &str) -> InputBridgeRequestId {
    InputBridgeRequestId::new(text).expect("an id")
}

// ---- the scripted adb ----

/// How a scripted child ends by itself.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// At once: a one-shot child that answered, or a session that says nothing.
    AtOnce,
    /// Once its input is closed: a session.
    OnClose,
    /// Never: only the Runtime ends it.
    Never,
}

/// How a scripted child ends when the Runtime ends it.
#[derive(Clone, Copy)]
enum End {
    Confirmed,
    Unconfirmed,
}

/// One scripted adb child.
struct Script {
    /// A one-shot child's output, whole.
    output: Vec<u8>,
    /// A session's lines, one for each wait for a line.
    lines: Vec<String>,
    /// A session's lines once its input is closed.
    after_close: Vec<String>,
    errors: Vec<u8>,
    ending: Ending,
    end: End,
}

impl Script {
    /// A one-shot child that printed `output` and the neutral errors, and ended.
    fn once(output: impl Into<Vec<u8>>) -> Self {
        Self {
            output: output.into(),
            lines: Vec::new(),
            after_close: Vec::new(),
            errors: STDERR.to_vec(),
            ending: Ending::AtOnce,
            end: End::Confirmed,
        }
    }

    /// A session that gives `lines` as they are waited for, and once its input is closed its
    /// exit marker of 0, then ends.
    fn session(lines: &[&str]) -> Self {
        Self {
            output: Vec::new(),
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
            after_close: vec!["ac_inputbridge_rc=0".to_owned()],
            errors: STDERR.to_vec(),
            ending: Ending::OnClose,
            end: End::Confirmed,
        }
    }
}

/// What a scripted child's input received, and whether it was closed.
#[derive(Default)]
struct Written {
    bytes: Vec<u8>,
    closed: bool,
}

/// A scripted child's input: what is written is kept; dropping it closes it.
struct ScriptedInput(Arc<Mutex<Written>>);

impl Write for ScriptedInput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("input").bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for ScriptedInput {
    fn drop(&mut self) {
        if let Ok(mut written) = self.0.lock() {
            written.closed = true;
        }
    }
}

/// What a scripted launch saw.
struct Launched {
    arguments: Vec<String>,
    takes_requests: bool,
    debug: String,
    input: Arc<Mutex<Written>>,
}

#[derive(Default)]
struct ScriptedLauncher {
    scripts: Mutex<VecDeque<io::Result<Script>>>,
    launched: Mutex<Vec<Launched>>,
    ends: Arc<AtomicUsize>,
}

impl ScriptedLauncher {
    fn with(scripts: Vec<io::Result<Script>>) -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(scripts.into()),
            ..Self::default()
        })
    }

    /// How many children the Runtime ended.
    fn ends(&self) -> usize {
        self.ends.load(Ordering::Acquire)
    }

    /// What the `index`-th child's input received.
    fn written(&self, index: usize) -> String {
        let launched = self.launched.lock().expect("launches");
        let written = launched[index].input.lock().expect("input");
        String::from_utf8(written.bytes.clone()).expect("text")
    }

    /// Whether the `index`-th child's input was closed.
    fn closed(&self, index: usize) -> bool {
        let launched = self.launched.lock().expect("launches");
        launched[index].input.lock().expect("input").closed
    }
}

impl InputBridgeLauncher for ScriptedLauncher {
    fn launch(
        &self,
        invocation: &InputBridgeInvocation,
    ) -> io::Result<Box<dyn InputBridgeProcess>> {
        let input = Arc::new(Mutex::new(Written::default()));
        let takes_requests = invocation.command().takes_requests();
        self.launched.lock().expect("launches").push(Launched {
            arguments: invocation.arguments(),
            takes_requests,
            debug: format!("{invocation:?}"),
            input: Arc::clone(&input),
        });
        let script = self
            .scripts
            .lock()
            .expect("scripts")
            .pop_front()
            .expect("a script for every launch")?;
        Ok(Box::new(ScriptedProcess {
            input: takes_requests.then(|| ScriptedInput(Arc::clone(&input))),
            written: input,
            output: Some(script.output),
            errors: Some(script.errors),
            lines: script.lines.into_iter().map(String::into_bytes).collect(),
            after_close: script
                .after_close
                .into_iter()
                .map(String::into_bytes)
                .collect(),
            ending: script.ending,
            end: script.end,
            ended_by_runtime: false,
            waited: Duration::ZERO,
            ends: Arc::clone(&self.ends),
        }))
    }
}

struct ScriptedProcess {
    input: Option<ScriptedInput>,
    written: Arc<Mutex<Written>>,
    output: Option<Vec<u8>>,
    errors: Option<Vec<u8>>,
    lines: VecDeque<Vec<u8>>,
    after_close: VecDeque<Vec<u8>>,
    ending: Ending,
    end: End,
    ended_by_runtime: bool,
    waited: Duration,
    ends: Arc<AtomicUsize>,
}

impl ScriptedProcess {
    fn input_closed(&self) -> bool {
        match self.written.lock() {
            Ok(written) => written.closed,
            Err(_) => true,
        }
    }
}

impl InputBridgeProcess for ScriptedProcess {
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

    fn next_line(&mut self, span: Duration, _limit: usize) -> InputBridgeLine {
        if self.ended_by_runtime {
            return InputBridgeLine::Ended;
        }
        if let Some(line) = self.lines.pop_front() {
            return InputBridgeLine::Line(line);
        }
        if self.input_closed() {
            return self
                .after_close
                .pop_front()
                .map_or(InputBridgeLine::Ended, InputBridgeLine::Line);
        }
        if self.ending == Ending::AtOnce {
            return InputBridgeLine::Ended;
        }
        self.waited += span;
        InputBridgeLine::Nothing
    }

    fn ended(&mut self) -> io::Result<bool> {
        Ok(self.ended_by_runtime
            || match self.ending {
                Ending::AtOnce => true,
                Ending::OnClose => self.input_closed(),
                Ending::Never => false,
            })
    }

    fn elapsed(&self) -> Duration {
        self.waited
    }

    fn pause(&mut self, span: Duration) -> io::Result<()> {
        self.waited += span;
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.ends.fetch_add(1, Ordering::AcqRel);
        match self.end {
            End::Confirmed => {
                self.ended_by_runtime = true;
                Ok(DeviceResourceCloseOutcome::confirmed(1))
            }
            End::Unconfirmed => Err(DeviceError::fatal("scripted adb child did not exit")
                .with_resource_close_cause(
                    DeviceResourceKind::ExternalChild,
                    DeviceResourceClosePhase::Deadline,
                    "inputbridge",
                    None,
                    None,
                    DeviceResourceQuiescence::Unconfirmed,
                    1,
                )),
        }
    }
}

fn serial() -> DeviceSerial {
    DeviceSerial::handset(SERIAL, ALIAS)
}

fn bounds() -> InputBridgeBounds {
    InputBridgeBounds {
        status_wait: WAIT,
        frame_wait: WAIT,
        hello_wait: WAIT,
        answer_wait: WAIT,
        close_wait: WAIT,
        ..InputBridgeBounds::runtime()
    }
}

/// The phone of the tests through `launcher`, within [`bounds`].
fn source(launcher: &Arc<ScriptedLauncher>) -> InputBridgeSource {
    InputBridgeSource::new(ADB, serial())
        .with_launcher(Arc::clone(launcher) as Arc<dyn InputBridgeLauncher>)
        .with_bounds(bounds())
}

// ---- frames ----

/// The first bytes of a PNG picture of `width` x `height`: its signature and its header chunk
/// (its check sum unread).
fn png_head(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(&13_u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0]);
    png.extend_from_slice(&[0, 0, 0, 0]);
    png
}

/// A frame header's fields as the module writes them.
#[derive(Clone, Copy)]
struct Header {
    magic: u32,
    version: u16,
    format: u16,
    sequence: u64,
    captured_ns: u64,
    width: i32,
    height: i32,
    rotation: i32,
    payload_len: i32,
}

impl Header {
    /// The header of `payload`, a PNG picture of `width` x `height`, the screen turned once.
    fn of(payload: &[u8], width: i32, height: i32) -> Self {
        Self {
            magic: INPUTBRIDGE_FRAME_MAGIC,
            version: 1,
            format: 2,
            sequence: 7,
            captured_ns: 123_456_789_000,
            width,
            height,
            rotation: 1,
            payload_len: i32::try_from(payload.len()).expect("a short payload"),
        }
    }

    /// The header's 40 bytes, big-endian, then `payload`.
    fn with(self, payload: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&self.magic.to_be_bytes());
        bytes.extend_from_slice(&self.version.to_be_bytes());
        bytes.extend_from_slice(&self.format.to_be_bytes());
        bytes.extend_from_slice(&self.sequence.to_be_bytes());
        bytes.extend_from_slice(&self.captured_ns.to_be_bytes());
        bytes.extend_from_slice(&self.width.to_be_bytes());
        bytes.extend_from_slice(&self.height.to_be_bytes());
        bytes.extend_from_slice(&self.rotation.to_be_bytes());
        bytes.extend_from_slice(&self.payload_len.to_be_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }
}

// ---- the gate ----

/// The coordinator's rulings of 12-06, 2: each command of the set is one adb command line, the
/// serial after `-s` and nowhere else; a shell command runs without a terminal and ends with its
/// exit marker; the frame goes through `exec-out` with its arguments fixed, Workflow #515 ACIPB-T4:
/// in one string that ends with the redirection of its standard error; Workflow #515 S2c: a stream
/// of frames goes the same way, its count and its frames a second fixed too. The runner starts adb
/// with exactly those arguments, a pipe for the input of the session alone, and the invocation's
/// `Debug` shows the serial's label, never the serial.
#[test]
fn ib_s0_1_each_command_is_its_one_adb_command_line_the_frames_errors_dropped_on_the_phone() {
    let serial = serial();
    let shell = |command: &str| {
        vec![
            "-s".to_owned(),
            SERIAL.to_owned(),
            "shell".to_owned(),
            "-T".to_owned(),
            format!("{command}; echo ac_inputbridge_rc=$?"),
        ]
    };
    let expected = [
        (
            InputBridgeCommand::Session,
            shell("/system/bin/inputbridge"),
        ),
        (
            InputBridgeCommand::PolicyStatus,
            shell("/system/bin/inputbridge-policy status"),
        ),
        (
            InputBridgeCommand::AdbRootStatus,
            shell("/system/bin/inputbridge-ctl adb-root status"),
        ),
        (
            InputBridgeCommand::TouchStatus,
            shell("/system/bin/inputbridge-ctl touch status"),
        ),
        (
            InputBridgeCommand::DisplayStatus,
            shell("/system/bin/inputbridge-ctl display-stream --status"),
        ),
        (
            InputBridgeCommand::OneFrame,
            [
                "-s",
                SERIAL,
                "exec-out",
                "/system/bin/inputbridge-ctl display-stream --stream --frames 1 --format png 2>/dev/null",
            ]
            .map(str::to_owned)
            .to_vec(),
        ),
        (
            STREAM,
            [
                "-s",
                SERIAL,
                "exec-out",
                "/system/bin/inputbridge-ctl display-stream --stream --frames 3000 --fps 5 --format png 2>/dev/null",
            ]
            .map(str::to_owned)
            .to_vec(),
        ),
    ];
    for (command, line) in &expected {
        assert_eq!(&command.adb_arguments(&serial), line, "{command:?}");
    }

    let launcher = ScriptedLauncher::with(
        InputBridgeCommand::ALL
            .iter()
            .map(|_| Ok(Script::once("ac_inputbridge_rc=0\n")))
            .collect(),
    );
    let source = source(&launcher);
    for command in InputBridgeCommand::ALL {
        source.run_once(command).expect("a child that ended");
    }
    let launched = launcher.launched.lock().expect("launches");
    assert_eq!(launched.len(), expected.len());
    for ((command, line), launch) in expected.iter().zip(launched.iter()) {
        assert_eq!(&launch.arguments, line, "{command:?}");
        assert_eq!(
            launch.takes_requests,
            *command == InputBridgeCommand::Session,
            "{command:?}"
        );
        assert!(!launch.debug.contains(SERIAL), "{}", launch.debug);
        assert!(launch.debug.contains(serial.label()), "{}", launch.debug);
    }
}

/// The coordinator's rulings of 12-06, 2: the set is the ruling's six commands and, by his rulings of
/// 12-20 on the kept session, 4 (Workflow #515 S2c), the stream of frames, and no other. The list
/// below matches every command without a wildcard, so an eighth fails to build here until it is
/// listed; the session is the one command that takes requests, and the frame and the stream the two
/// through `exec-out`; and no command line holds a word of what is never sent.
#[test]
fn ib_s0_2_the_closed_set_is_seven_commands_and_holds_no_forbidden_word() {
    fn listed(command: InputBridgeCommand) -> usize {
        match command {
            InputBridgeCommand::Session => 0,
            InputBridgeCommand::PolicyStatus => 1,
            InputBridgeCommand::AdbRootStatus => 2,
            InputBridgeCommand::TouchStatus => 3,
            InputBridgeCommand::DisplayStatus => 4,
            InputBridgeCommand::OneFrame => 5,
            InputBridgeCommand::Stream {
                format: InputBridgeFrameFormat::Png,
            } => 6,
        }
    }
    assert_eq!(InputBridgeCommand::ALL.map(listed), [0, 1, 2, 3, 4, 5, 6]);
    for command in InputBridgeCommand::ALL {
        assert_eq!(
            command.takes_requests(),
            command == InputBridgeCommand::Session
        );
        assert_eq!(
            command.way() == InputBridgeWay::ExecOut,
            [InputBridgeCommand::OneFrame, STREAM].contains(&command)
        );
    }
    const FORBIDDEN: &[&str] = &[
        "enable",
        "disable",
        "recover-to-off",
        "reset-quarantine",
        "release",
        "set-display-state",
        "blackout",
        "power-key-toggle",
        "--capture-secure",
        "tap",
        "long-press",
        "swipe",
        "--hold",
        "--raw",
        "--preempt-owner",
        "install",
        "ksud",
        "su",
        "--once",
        "jpeg",
        "webp",
        "--quality",
        "--max-width",
    ];
    let serial = serial();
    for command in InputBridgeCommand::ALL {
        let arguments = command.adb_arguments(&serial);
        assert_eq!(arguments[..2], ["-s", SERIAL]);
        assert_eq!(
            arguments
                .iter()
                .filter(|argument| argument.contains(SERIAL))
                .count(),
            1
        );
        for word in arguments
            .iter()
            .flat_map(|argument| argument.split([' ', ';']))
        {
            assert!(!FORBIDDEN.contains(&word), "{command:?} sends {word}");
        }
    }
}

/// A shell command's own exit status is read from the marker it ends with, never from adb: the
/// last marker of the output, followed by a whole number and nothing but white space. No marker,
/// a marker without a number or with more after it is unreadable; a status command whose exit
/// status is not 0 has no status answer, whatever it printed.
#[test]
fn ib_s0_3_a_shell_commands_exit_status_is_read_from_its_marker_or_is_unreadable() {
    assert_eq!(
        split_inputbridge_exit(b"{\"state\":\"ACTIVE\"}\nac_inputbridge_rc=0\n"),
        Ok((&b"{\"state\":\"ACTIVE\"}\n"[..], 0))
    );
    assert_eq!(
        split_inputbridge_exit(b"ac_inputbridge_rc=127\n"),
        Ok((&b""[..], 127))
    );
    // A command whose output ends without a line feed: the marker follows it on its line.
    assert_eq!(
        split_inputbridge_exit(b"{}ac_inputbridge_rc=76"),
        Ok((&b"{}"[..], 76))
    );
    // The last marker is the shell's own.
    assert_eq!(
        split_inputbridge_exit(b"ac_inputbridge_rc=1\nac_inputbridge_rc=0\n"),
        Ok((&b"ac_inputbridge_rc=1\n"[..], 0))
    );
    let unreadable: [&[u8]; 7] = [
        b"{\"state\":\"ACTIVE\"}\n",
        b"",
        b"ac_inputbridge_rc=\n",
        b"ac_inputbridge_rc=zero\n",
        b"ac_inputbridge_rc=-1\n",
        b"ac_inputbridge_rc=0\nmore\n",
        b"ac_inputbridge_rc=99999999999\n",
    ];
    for output in unreadable {
        assert_eq!(
            split_inputbridge_exit(output),
            Err(InputBridgeUnreadable::ExitUnreadable),
            "{}",
            String::from_utf8_lossy(output)
        );
    }
    assert_eq!(
        read_inputbridge_policy_status(b"{\"state\":\"ACTIVE\"}\nac_inputbridge_rc=1\n"),
        Err(InputBridgeUnreadable::ExitNotZero { exit: 1 })
    );
    assert_eq!(
        read_inputbridge_policy_status(b"{\"state\":\"ACTIVE\"}\n"),
        Err(InputBridgeUnreadable::ExitUnreadable)
    );
}

/// A child past its wait is ended, its end confirmed (`NoAnswerInTime`); one whose end cannot be
/// confirmed is `NotEnded`, its resources unconfirmed beside the cause; one the system could not
/// start is `NotStarted` and nothing is ended. A session whose hello does not come within its wait
/// is ended the same way.
#[test]
fn ib_s0_4_a_child_past_its_wait_is_ended_and_one_that_cannot_be_ended_says_so() {
    let launcher = ScriptedLauncher::with(vec![
        Ok(Script {
            ending: Ending::Never,
            ..Script::once("")
        }),
        Ok(Script {
            ending: Ending::Never,
            end: End::Unconfirmed,
            ..Script::once("")
        }),
        Err(io::Error::other("scripted start failure")),
        Ok(Script {
            ending: Ending::Never,
            ..Script::session(&[])
        }),
    ]);
    let source = source(&launcher);

    let refused = source
        .run_once(InputBridgeCommand::TouchStatus)
        .expect_err("past its wait");
    assert_eq!(
        refused.problem,
        InputBridgeProblem::Child(InputBridgeChildProblem::NoAnswerInTime)
    );
    assert!(refused.unconfirmed.is_none());
    assert_eq!(launcher.ends(), 1);

    let refused = source
        .run_once(InputBridgeCommand::OneFrame)
        .expect_err("not ended");
    assert_eq!(
        refused.problem,
        InputBridgeProblem::Child(InputBridgeChildProblem::NotEnded)
    );
    let unconfirmed = refused.unconfirmed.expect("the child's end unconfirmed");
    assert_eq!(
        unconfirmed.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    assert_eq!(launcher.ends(), 2);

    let refused = source
        .run_once(InputBridgeCommand::PolicyStatus)
        .expect_err("not started");
    assert_eq!(
        refused.problem,
        InputBridgeProblem::Child(InputBridgeChildProblem::NotStarted)
    );
    assert_eq!(launcher.ends(), 2, "a child never started is not ended");

    let refused = source.open_session().expect_err("no hello in time");
    assert_eq!(
        refused.problem,
        InputBridgeProblem::Child(InputBridgeChildProblem::NoAnswerInTime)
    );
    assert!(refused.unconfirmed.is_none());
    assert_eq!(launcher.written(3), "", "nothing is asked before a hello");
    assert_eq!(launcher.ends(), 3);
}

/// A one-shot command's standard output is kept whole and its standard error apart, over its cap
/// its first bytes kept and the rest read and dropped; the four status answers the guide prints
/// read as the self-checks need them, and the frame's bytes are the frame.
#[test]
fn ib_s0_5_a_one_shot_commands_output_and_errors_are_kept_apart_and_read() {
    let png = png_head(4, 3);
    let frame = Header::of(&png, 4, 3).with(&png);
    let launcher = ScriptedLauncher::with(vec![
        Ok(Script::once(status_output(POLICY_ACTIVE))),
        Ok(Script::once(status_output(ADB_ROOT_OFF))),
        Ok(Script::once(status_output(TOUCH_OK))),
        Ok(Script::once(status_output(DISPLAY_READY))),
        Ok(Script::once(frame.clone())),
        Ok(Script {
            errors: b"0123456789".to_vec(),
            ..Script::once(status_output(POLICY_ACTIVE))
        }),
    ]);
    let narrow = source(&launcher).with_bounds(InputBridgeBounds {
        errors_limit: 4,
        ..bounds()
    });
    let source = source(&launcher);

    let policy = source
        .run_once(InputBridgeCommand::PolicyStatus)
        .expect("the policy");
    assert_eq!(policy.output, status_output(POLICY_ACTIVE).into_bytes());
    assert_eq!(policy.errors, STDERR);
    assert!(!policy.errors_cut);
    assert_eq!(
        read_inputbridge_policy_status(&policy.output),
        Ok(InputBridgePolicyStatus {
            state: InputBridgePolicyState::Active
        })
    );
    let adb_root = source
        .run_once(InputBridgeCommand::AdbRootStatus)
        .expect("adb-root");
    assert_eq!(
        read_inputbridge_adb_root_status(&adb_root.output),
        Ok(InputBridgeAdbRootStatus {
            status: InputBridgeAdbRootState::Off,
            enabled: false,
            unscoped_shell_root_granted: false,
        })
    );
    let touch = source
        .run_once(InputBridgeCommand::TouchStatus)
        .expect("the touch");
    assert_eq!(
        read_inputbridge_touch_status(&touch.output),
        Ok(InputBridgeTouchStatus {
            status: InputBridgeTouchState::Ok,
            l4_quarantined: false,
            display_calibrated: true,
        })
    );
    let display = source
        .run_once(InputBridgeCommand::DisplayStatus)
        .expect("the display");
    assert_eq!(
        read_inputbridge_display_status(&display.output),
        Ok(InputBridgeDisplayStatus {
            status: InputBridgeDisplayState::DisplayZeroReady
        })
    );

    let taken = source
        .run_once(InputBridgeCommand::OneFrame)
        .expect("the frame");
    assert_eq!(taken.output, frame);
    assert_eq!(taken.errors, STDERR);
    let read =
        read_inputbridge_frame(&taken.output, INPUTBRIDGE_PICTURE_LIMIT_BYTES).expect("a frame");
    assert_eq!((read.header.width, read.header.height), (4, 3));

    let cut = narrow
        .run_once(InputBridgeCommand::PolicyStatus)
        .expect("the policy");
    assert_eq!(cut.output, status_output(POLICY_ACTIVE).into_bytes());
    assert_eq!(cut.errors, b"0123");
    assert!(cut.errors_cut);
}

/// The coordinator's rulings of 12-06, 4, and Workflow #515 ACIPB-T1A: the session's hello is read
/// first, nothing asked before it and no hello sent; then the handshake's ping, its own answer the
/// handshake done; then one request line and one answer line at a time, each request under an `id`
/// of its own, the samples' tap (Workflow #515 FREE-TOUCH: the session's `capabilities` in the
/// bind's place, then a down and an up of one gesture, no binding's generation on them) answered as
/// the samples answer it; closing its input ends it and its exit marker gives its exit. A hello of another protocol, a hello whose input is not available, a hello that
/// does not list version 2 and a child that says nothing end the child with nothing asked; output
/// beside the exit marker after the close is unreadable, and any exit is read as it stands.
#[test]
fn ib_s0_6_a_session_reads_its_hello_then_its_handshake_then_one_answer_per_request_and_its_exit() {
    let launcher = ScriptedLauncher::with(vec![
        Ok(Script::session(&[
            HELLO,
            &pong("r1"),
            &screen("r2"),
            &dispatched("r3", 1),
            &dispatched("r4", 0),
        ])),
        Ok(Script::session(&[
            &HELLO.replace(r"inputbridge\/1", r"inputbridge\/2")
        ])),
        Ok(Script::session(&[&HELLO.replace(
            "\"input_available\":true",
            "\"input_available\":false",
        )])),
        Ok(Script {
            ending: Ending::AtOnce,
            ..Script::session(&[])
        }),
        Ok(Script {
            after_close: vec!["done".to_owned(), "ac_inputbridge_rc=0".to_owned()],
            ..Script::session(&[HELLO, &pong("r1")])
        }),
        Ok(Script {
            after_close: vec!["ac_inputbridge_rc=3".to_owned()],
            ..Script::session(&[HELLO, &pong("r1")])
        }),
        Ok(Script::session(&[&HELLO.replace(
            "\"supported_protocol_versions\":[2]",
            "\"supported_protocol_versions\":[1]",
        )])),
    ]);
    let source = source(&launcher);

    let (session, hello) = source.open_session().expect("a hello");
    assert_eq!(
        hello,
        InputBridgeHello {
            input_available: true,
            max_pointers: 10,
            idle_timeout_ms: 10_000,
            supports_v2: true,
        }
    );
    assert_eq!(launcher.written(0), "", "nothing is asked before the hello");
    let mut session = session.handshake().expect("the handshake");
    assert_eq!(launcher.written(0), "{\"id\":\"r1\",\"cmd\":\"ping\"}\n");
    let (next, capabilities) = session.capabilities().expect("an answer");
    session = next;
    assert_eq!(
        capabilities,
        InputBridgeAnswer::Done(InputBridgeCapabilities {
            width: 2400,
            height: 1080,
            rotation: 1,
            max_pointers: 10,
        })
    );
    let gesture = session.next_gesture();
    let mut dispatches = Vec::new();
    for touch in [
        InputBridgeTouch::Down {
            pointer: slot(0),
            points: points(&[pressed(0, 1200, 540)]),
        },
        InputBridgeTouch::Up {
            pointer: slot(0),
            points: points(&[lifted(0, 1200, 540)]),
        },
    ] {
        let (next, dispatch) = session.touch(&gesture, &touch).expect("an answer");
        session = next;
        dispatches.push(dispatch);
    }
    assert_eq!(
        dispatches,
        [
            InputBridgeAnswer::Done(InputBridgeDispatch {
                active_pointer_count: 1
            }),
            InputBridgeAnswer::Done(InputBridgeDispatch {
                active_pointer_count: 0
            }),
        ]
    );
    assert_eq!(
        launcher.written(0),
        concat!(
            r#"{"id":"r1","cmd":"ping"}"#,
            "\n",
            r#"{"id":"r2","cmd":"capabilities"}"#,
            "\n",
            r#"{"id":"r3","cmd":"down","gesture_id":"g1","pointer":0,"points":[{"id":0,"x":1200,"y":540,"pressure":1}]}"#,
            "\n",
            r#"{"id":"r4","cmd":"up","gesture_id":"g1","pointer":0,"points":[{"id":0,"x":1200,"y":540,"pressure":0}]}"#,
            "\n",
        )
    );
    let end = session.close().expect("its exit");
    assert_eq!(
        end,
        InputBridgeSessionEnd {
            exit: 0,
            errors: STDERR.to_vec(),
            errors_cut: false,
        }
    );
    assert!(launcher.closed(0));
    assert_eq!(launcher.ends(), 0, "a session closed is not ended");

    for (index, problem) in [
        (
            1,
            InputBridgeProblem::Unreadable(InputBridgeUnreadable::ProtocolUnknown),
        ),
        (2, InputBridgeProblem::InputUnavailable),
        (
            3,
            InputBridgeProblem::Child(InputBridgeChildProblem::AnswerIncomplete),
        ),
    ] {
        let refused = source.open_session().expect_err("no session");
        assert_eq!(refused.problem, problem);
        assert!(refused.unconfirmed.is_none());
        assert_eq!(launcher.written(index), "");
        assert_eq!(launcher.ends(), index, "{problem:?}");
    }

    let (session, _) = source.open_session().expect("a hello");
    let refused = session
        .handshake()
        .expect("the handshake")
        .close()
        .expect_err("more than the marker");
    assert_eq!(
        refused.problem,
        InputBridgeProblem::Unreadable(InputBridgeUnreadable::OutputUnexpected)
    );
    let (session, _) = source.open_session().expect("a hello");
    let session = session.handshake().expect("the handshake");
    assert_eq!(session.close().expect("its exit").exit, 3);
    assert_eq!(launcher.ends(), 3);

    let refused = source.open_session().expect_err("no version 2");
    assert_eq!(refused.problem, InputBridgeProblem::VersionUnsupported);
    assert_eq!(launcher.written(6), "");
    assert_eq!(launcher.ends(), 4);
}

/// An answer whose `id` is not its request's is unreadable, and ends the session and its child;
/// so is an answer without an `id`. Workflow #515 ACIPB-T1A: the handshake's ping is the session's
/// first request, so the next is the second.
#[test]
fn ib_s0_7_an_answer_whose_id_is_not_its_requests_is_unreadable() {
    let launcher = ScriptedLauncher::with(vec![Ok(Script::session(&[
        HELLO,
        &pong("r1"),
        &pong("r3"),
    ]))]);
    let (session, _) = source(&launcher).open_session().expect("a hello");
    let refused = session
        .handshake()
        .expect("the handshake")
        .capabilities()
        .expect_err("another id");
    assert_eq!(
        refused.problem,
        InputBridgeProblem::Unreadable(InputBridgeUnreadable::IdMismatch)
    );
    assert_eq!(
        launcher.written(0),
        "{\"id\":\"r1\",\"cmd\":\"ping\"}\n{\"id\":\"r2\",\"cmd\":\"capabilities\"}\n"
    );
    assert_eq!(launcher.ends(), 1);

    assert_eq!(
        read_inputbridge_touch_answer(dispatched("d0", 1).as_bytes(), &id("d1")),
        Err(InputBridgeUnreadable::IdMismatch)
    );
    assert_eq!(
        read_inputbridge_touch_answer(
            dispatched("d1", 1).replace("\"id\":\"d1\",", "").as_bytes(),
            &id("d1")
        ),
        Err(InputBridgeUnreadable::MemberMissing { member: "id" })
    );
}

/// The coordinator's rulings of 12-06, 11: a frame's 40-byte big-endian header is read and checked
/// against its PNG picture, and each way bytes are no frame is its own cause.
#[test]
fn ib_s0_8_a_frames_header_is_read_and_each_bad_header_is_its_own_cause() {
    let png = png_head(4, 3);
    let good = Header::of(&png, 4, 3);
    let bytes = good.with(&png);
    let frame = read_inputbridge_frame(&bytes, LIMIT).expect("a frame");
    assert_eq!(
        frame.header,
        InputBridgeFrameHeader {
            sequence: 7,
            capture_monotonic_ns: 123_456_789_000,
            width: 4,
            height: 3,
            rotation: 1,
            payload_len: 33,
        }
    );
    assert_eq!(frame.png, &png[..]);

    let mut trailing = good.with(&png);
    trailing.extend_from_slice(br#"{"frames":1}"#);
    let over = i32::try_from(LIMIT + 1).expect("a small cap");
    let blank = [0_u8; 33];
    let cases = [
        (Vec::new(), InputBridgeFrameProblem::HeaderTruncated),
        (
            bytes[..39].to_vec(),
            InputBridgeFrameProblem::HeaderTruncated,
        ),
        (
            Header {
                magic: 0x4942_4447,
                ..good
            }
            .with(&png),
            InputBridgeFrameProblem::MagicWrong,
        ),
        (
            Header { version: 2, ..good }.with(&png),
            InputBridgeFrameProblem::VersionUnknown,
        ),
        (
            Header { format: 1, ..good }.with(&png),
            InputBridgeFrameProblem::FormatNotPng,
        ),
        (
            Header { format: 3, ..good }.with(&png),
            InputBridgeFrameProblem::FormatNotPng,
        ),
        (
            Header { format: 0, ..good }.with(&png),
            InputBridgeFrameProblem::FormatNotPng,
        ),
        (
            Header { width: 0, ..good }.with(&png),
            InputBridgeFrameProblem::SizeInvalid,
        ),
        (
            Header { height: -3, ..good }.with(&png),
            InputBridgeFrameProblem::SizeInvalid,
        ),
        (
            Header {
                rotation: 4,
                ..good
            }
            .with(&png),
            InputBridgeFrameProblem::RotationUnknown,
        ),
        (
            Header {
                rotation: -1,
                ..good
            }
            .with(&png),
            InputBridgeFrameProblem::RotationUnknown,
        ),
        (
            Header {
                payload_len: -1,
                ..good
            }
            .with(&png),
            InputBridgeFrameProblem::PayloadLengthInvalid,
        ),
        (
            Header {
                payload_len: over,
                ..good
            }
            .with(&png),
            InputBridgeFrameProblem::PayloadLengthInvalid,
        ),
        (
            good.with(&png[..20]),
            InputBridgeFrameProblem::PayloadTruncated,
        ),
        (trailing, InputBridgeFrameProblem::TrailingBytes),
        (
            Header::of(&blank, 4, 3).with(&blank),
            InputBridgeFrameProblem::PictureUnreadable,
        ),
        (
            Header::of(&png, 3, 4).with(&png),
            // Workflow #515 ACIPB-WIRE: with the header's size and the picture's.
            InputBridgeFrameProblem::PictureSizeMismatch {
                header: (3, 4),
                picture: (4, 3),
            },
        ),
    ];
    for (bytes, problem) in cases {
        assert_eq!(
            read_inputbridge_frame(&bytes, LIMIT),
            Err(problem),
            "{problem:?}"
        );
    }
}

/// The coordinator's rulings of 12-06, 19, and Workflow #515 ACIPB-T1A: the samples' requests of
/// protocol version 2 are encoded as they print them, line for line, each with the keys the module
/// takes for its `cmd` and no other: the ping, the down, the move and the up of one gesture (its
/// gesture id on every frame; Workflow #515 FREE-TOUCH: no binding's generation, and no bind or
/// unbind to encode); a second contact's down, a cancel and the capabilities with the same keys;
/// the next gesture's id is another. The hello and the answers read as the samples show them; a
/// request's members stay within the ranges the guide gives.
#[test]
fn ib_s0_9_the_samples_requests_are_encoded_with_their_keys_alone() {
    let line = |text: &str, request: InputBridgeRequest| request.line(&id(text));
    let frame = |touch: InputBridgeTouch| InputBridgeRequest::Touch {
        gesture_id: InputBridgeGestureId::numbered(1),
        touch,
    };
    assert_eq!(
        line("r1", InputBridgeRequest::Ping),
        r#"{"id":"r1","cmd":"ping"}"#
    );
    assert_eq!(
        line(
            "r2",
            frame(InputBridgeTouch::Down {
                pointer: slot(0),
                points: points(&[pressed(0, 1200, 540)])
            })
        ),
        r#"{"id":"r2","cmd":"down","gesture_id":"g1","pointer":0,"points":[{"id":0,"x":1200,"y":540,"pressure":1}]}"#
    );
    assert_eq!(
        line(
            "r3",
            frame(InputBridgeTouch::Move {
                points: points(&[pressed(0, 1260, 540)])
            })
        ),
        r#"{"id":"r3","cmd":"move","gesture_id":"g1","points":[{"id":0,"x":1260,"y":540,"pressure":1}]}"#
    );
    assert_eq!(
        line(
            "r4",
            frame(InputBridgeTouch::Up {
                pointer: slot(0),
                points: points(&[lifted(0, 1260, 540)])
            })
        ),
        r#"{"id":"r4","cmd":"up","gesture_id":"g1","pointer":0,"points":[{"id":0,"x":1260,"y":540,"pressure":0}]}"#
    );
    // A second contact's down: its pointer and both contacts.
    assert_eq!(
        line(
            "d1",
            frame(InputBridgeTouch::Down {
                pointer: slot(1),
                points: points(&[pressed(0, 400, 1200), pressed(1, 700, 1200)])
            })
        ),
        r#"{"id":"d1","cmd":"down","gesture_id":"g1","pointer":1,"points":[{"id":0,"x":400,"y":1200,"pressure":1},{"id":1,"x":700,"y":1200,"pressure":1}]}"#
    );
    assert_eq!(
        line(
            "x1",
            frame(InputBridgeTouch::Cancel {
                points: points(&[pressed(0, 540, 1200)])
            })
        ),
        r#"{"id":"x1","cmd":"cancel","gesture_id":"g1","points":[{"id":0,"x":540,"y":1200,"pressure":1}]}"#
    );
    assert_eq!(
        line("c1", InputBridgeRequest::Capabilities),
        r#"{"id":"c1","cmd":"capabilities"}"#
    );
    assert_eq!(InputBridgeGestureId::numbered(2).as_str(), "g2");

    // The samples' hello and answers.
    assert_eq!(
        read_inputbridge_hello(HELLO.as_bytes()),
        Ok(InputBridgeHello {
            input_available: true,
            max_pointers: 10,
            idle_timeout_ms: 10_000,
            supports_v2: true,
        })
    );
    assert_eq!(
        read_inputbridge_touch_answer(dispatched("r3", 1).as_bytes(), &id("r3")),
        Ok(InputBridgeAnswer::Done(InputBridgeDispatch {
            active_pointer_count: 1
        }))
    );
    assert_eq!(
        read_inputbridge_capabilities_answer(screen("r1").as_bytes(), &id("r1")),
        Ok(InputBridgeAnswer::Done(InputBridgeCapabilities {
            width: 2400,
            height: 1080,
            rotation: 1,
            max_pointers: 10,
        }))
    );

    // The ranges the guide gives a request's members.
    assert_eq!(InputBridgeSlot::new(10), None);
    assert_eq!(InputBridgePoint::new(slot(0), 1, 1, 1025), None);
    assert!(InputBridgePoint::new(slot(0), 1, 1, 1024).is_some());
    assert_eq!(InputBridgePoints::new(Vec::new()), None);
    assert_eq!(
        InputBridgePoints::new(vec![pressed(3, 1, 1), pressed(3, 2, 2)]),
        None
    );
    assert_eq!(InputBridgeRequestId::new(""), None);
    assert_eq!(InputBridgeRequestId::new("a b"), None);
    assert_eq!(InputBridgeRequestId::new("r".repeat(97)), None);
    assert!(InputBridgeRequestId::new("r".repeat(96)).is_some());
}

/// The coordinator's rulings of 12-06, 7: the exit statuses and the words the guide names fall
/// into the three classes; any other status or spelling is none of them. A refusal answered after
/// the press cannot say that nothing was pressed.
#[test]
fn ib_s0_10_the_guides_exit_statuses_and_words_fall_into_the_three_classes() {
    assert_eq!(InputBridgeExit::of(0), Some(InputBridgeExit::Done));
    assert_eq!(InputBridgeExit::Done.class(), None);
    for (status, class) in [
        (2, InputBridgeTouchClass::PressedNothing),
        (75, InputBridgeTouchClass::PressedNothing),
        (76, InputBridgeTouchClass::Lifted),
    ] {
        let exit = InputBridgeExit::of(status).expect("a named status");
        assert_eq!(exit.status(), status);
        assert_eq!(exit.class(), Some(class), "{status}");
    }
    for status in [1, 3, 74, 77, 127, 255, -1] {
        assert_eq!(InputBridgeExit::of(status), None, "{status}");
    }

    for (spelling, class) in [
        ("REJECTED_L3", InputBridgeTouchClass::PressedNothing),
        ("ERANGE_COORD", InputBridgeTouchClass::PressedNothing),
        ("EINVAL_SLOT", InputBridgeTouchClass::PressedNothing),
        ("ESTALE_LAYOUT", InputBridgeTouchClass::PressedNothing),
        ("CANCELLED", InputBridgeTouchClass::Lifted),
        ("FOCUS_CHANGED", InputBridgeTouchClass::Lifted),
        ("LAYOUT_CHANGED", InputBridgeTouchClass::Lifted),
        ("ECANCELED", InputBridgeTouchClass::Lifted),
        ("QUARANTINED_L4", InputBridgeTouchClass::Unknown),
        ("EUCLEAN", InputBridgeTouchClass::Unknown),
    ] {
        let word = InputBridgeTouchWord::of(spelling).expect("a named word");
        assert_eq!(word.as_str(), spelling);
        assert_eq!(word.class(), class, "{spelling}");
    }
    assert_eq!(InputBridgeTouchWord::ALL.len(), 10);
    for spelling in [
        "rejected_l3",
        "OK",
        "NATIVE_DISPATCH_FINISHED",
        "OWNER_BUSY",
        "",
    ] {
        assert_eq!(InputBridgeTouchWord::of(spelling), None, "{spelling}");
    }

    assert_eq!(
        InputBridgeTouchClass::PressedNothing.after_press(),
        InputBridgeTouchClass::Unknown
    );
    assert_eq!(
        InputBridgeTouchClass::Lifted.after_press(),
        InputBridgeTouchClass::Lifted
    );
    assert_eq!(
        InputBridgeTouchClass::Unknown.after_press(),
        InputBridgeTouchClass::Unknown
    );
}

/// The coordinator's rulings of 12-06, 10 and 19: a word the guide does not name, a member read
/// that is missing or of another form, and a hello that is not one are unreadable, never guessed;
/// members the guide does not name are left unread. (Workflow #515 ACIPB-T1A: a failing answer is
/// read by its words, no longer unreadable: the gate of ACIPB-T1A.)
#[test]
fn ib_s0_11_an_unknown_word_or_a_missing_member_is_unreadable() {
    let policy = |answer: &str| read_inputbridge_policy_status(status_output(answer).as_bytes());
    assert_eq!(
        policy(r#"{"state":"OFF"}"#),
        Ok(InputBridgePolicyStatus {
            state: InputBridgePolicyState::Off
        })
    );
    assert_eq!(
        policy(r#"{"state":"ACTIVE","since_ns":"1","boot_id":"neutral"}"#),
        Ok(InputBridgePolicyStatus {
            state: InputBridgePolicyState::Active
        })
    );
    for (answer, unreadable) in [
        (
            r#"{"state":"ENABLED"}"#,
            InputBridgeUnreadable::WordUnknown { member: "state" },
        ),
        (
            r#"{"state":"active"}"#,
            InputBridgeUnreadable::WordUnknown { member: "state" },
        ),
        (
            "{}",
            InputBridgeUnreadable::MemberMissing { member: "state" },
        ),
        (
            r#"{"state":1}"#,
            InputBridgeUnreadable::MemberInvalid { member: "state" },
        ),
        ("state=ACTIVE", InputBridgeUnreadable::NotJson),
        (
            "{\"state\":\"ACTIVE\"}\n{\"state\":\"ACTIVE\"}",
            InputBridgeUnreadable::NotJson,
        ),
        ("", InputBridgeUnreadable::NotJson),
    ] {
        assert_eq!(policy(answer), Err(unreadable), "{answer}");
    }
    assert_eq!(
        read_inputbridge_adb_root_status(
            status_output(r#"{"status":"OFF","enabled":false}"#).as_bytes()
        ),
        Err(InputBridgeUnreadable::MemberMissing {
            member: "unscoped_shell_root_granted"
        })
    );
    assert_eq!(
        read_inputbridge_adb_root_status(
            status_output(
                r#"{"status":"DISABLED_CLEAN","enabled":false,"unscoped_shell_root_granted":false}"#
            )
            .as_bytes()
        ),
        Err(InputBridgeUnreadable::WordUnknown { member: "status" })
    );
    assert_eq!(
        read_inputbridge_adb_root_status(
            status_output(
                r#"{"status":"ACTIVE","enabled":true,"unscoped_shell_root_granted":true}"#
            )
            .as_bytes()
        ),
        Ok(InputBridgeAdbRootStatus {
            status: InputBridgeAdbRootState::Active,
            enabled: true,
            unscoped_shell_root_granted: true,
        })
    );
    assert_eq!(
        read_inputbridge_touch_status(
            status_output(
                r#"{"status":"QUARANTINED_L4","l4_quarantined":true,"display_calibrated":true}"#
            )
            .as_bytes()
        ),
        Err(InputBridgeUnreadable::WordUnknown { member: "status" })
    );
    assert_eq!(
        read_inputbridge_touch_status(
            status_output(r#"{"status":"OK","l4_quarantined":"no","display_calibrated":true}"#)
                .as_bytes()
        ),
        Err(InputBridgeUnreadable::MemberInvalid {
            member: "l4_quarantined"
        })
    );
    assert_eq!(
        read_inputbridge_display_status(
            status_output(r#"{"status":"DISPLAY_ZERO_STARTING"}"#).as_bytes()
        ),
        Err(InputBridgeUnreadable::WordUnknown { member: "status" })
    );

    assert_eq!(
        read_inputbridge_hello(HELLO.replace("\"idle_timeout_ms\":10000,", "").as_bytes()),
        Err(InputBridgeUnreadable::MemberMissing {
            member: "idle_timeout_ms"
        })
    );
    assert_eq!(
        read_inputbridge_hello(dispatched("r1", 0).as_bytes()),
        Err(InputBridgeUnreadable::MemberMissing { member: "type" })
    );
    assert_eq!(
        read_inputbridge_hello(
            HELLO
                .replace("\"type\":\"hello\"", "\"type\":\"welcome\"")
                .as_bytes()
        ),
        Err(InputBridgeUnreadable::NotHello)
    );

    // A touch done without its contacts' count, and (Workflow #515 FREE-TOUCH: in the place of a
    // bind's) a session's capabilities of a width 0.
    assert_eq!(
        read_inputbridge_touch_answer(
            dispatched("d1", 1)
                .replace(",\"active_pointer_count\":1", "")
                .as_bytes(),
            &id("d1")
        ),
        Err(InputBridgeUnreadable::MemberMissing {
            member: "active_pointer_count"
        })
    );
    assert_eq!(
        read_inputbridge_capabilities_answer(
            screen("b1")
                .replace("\"width\":2400", "\"width\":0")
                .as_bytes(),
            &id("b1")
        ),
        Err(InputBridgeUnreadable::MemberInvalid { member: "width" })
    );
}
