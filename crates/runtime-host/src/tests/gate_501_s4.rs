// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 S4 (`contracts/linear-steps.md`, "External steps", "The host"; the coordinator's
//! rulings E5 to E8, H2, H3, LD2, LD4, PR3 to PR5): the host's half of an external step.
//!
//! The run of a step's program (`run_lent_step`) goes through a fake system whose clock moves only
//! while the process tree's runner or a read of the channel waits, or the runner pauses: its
//! started process writes scheduled bytes on its standard output, exits at a time or never, and
//! leaves one child in its job after it exits; a termination ends the job's processes, or (one test)
//! none. The lend is a fake that notes when it was asked and answers as the test says; the probe's
//! lines go to memory. Nothing of this machine is started, read or ended: the program's path is a
//! name in the system's temporary folder that the fake never opens. Two tests run the host itself
//! on the crate's fake device: an observation of a lent instance, and a native run's records.

use super::instance_workers::all_events;
use super::*;
use crate::host::external_step::{
    Filled, HANDSHAKE_LIMIT, LendDevice, LentEnd, LentRun, LentStep, ProbeKeeper, ProbeWriter,
    StepDisposition, disposition, event_line, fill_argument, not_started, recorded_level,
    run_lent_step, step_result,
};
use actingcommand_contract::external_proxy::{
    self as proxy, Action, DeviceAccess, Event, Hello, ProbeLevel, Ready, Refusal, Request,
    ServerState, WireFrame,
};
use actingcommand_contract::{
    ExternalHashCheck, ExternalProbeLevel, ExternalProbeSummary, ExternalStepResult,
};
use actingcommand_device::{
    ProcessTree, ProcessTreeChannelPipes, ProcessTreeReceived, ProcessTreeStart,
    ProcessTreeStartError, ProcessTreeStartFailure, ProcessTreeSystem, ProcessTreeSystemError,
    StartedProcessTree,
};
use actingcommand_execution_kernel::{ExternalArgument, ExternalRunnerDevice, ExternalStepAnswer};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

/// The nonce of every greeting here.
const NONCE: &str = "0123456789abcdef0123456789abcdef";
/// The step's limit of every run here.
const LIMIT: Duration = Duration::from_secs(60);
/// The run's last frame, as the probe's lines name it.
const LAST_FRAME: &str = "frame-neutral";

fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

struct World {
    now: Duration,
    /// When the started process exits and its exit code; `None`: never.
    exit: Option<(Duration, u32)>,
    /// What it writes on its standard output, in time order.
    output: Vec<(Duration, Vec<u8>)>,
    error_output: Vec<u8>,
    /// Whether a termination ends the job's processes.
    termination_ends: bool,
    terminated: bool,
    /// What it read on its standard input.
    received: Vec<u8>,
    /// When the device was lent.
    lent_at: Option<Duration>,
}

impl World {
    fn new() -> Self {
        Self {
            now: Duration::ZERO,
            exit: None,
            output: Vec::new(),
            error_output: Vec::new(),
            termination_ends: true,
            terminated: false,
            received: Vec::new(),
            lent_at: None,
        }
    }

    fn writes(mut self, at: Duration, bytes: Vec<u8>) -> Self {
        self.output.push((at, bytes));
        self
    }

    fn exits(mut self, at: Duration, exit_code: u32) -> Self {
        self.exit = Some((at, exit_code));
        self
    }

    fn exited(&self) -> bool {
        self.exit.is_some_and(|(at, _)| self.now >= at)
    }
}

#[derive(Clone)]
struct Fake(Rc<RefCell<World>>);

impl ProcessTreeSystem for Fake {
    fn may_leave_own_job(&self) -> bool {
        true
    }

    fn start(
        &self,
        _start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        let world = self.0.borrow();
        Ok(StartedProcessTree {
            process_id: 7,
            tree: Box::new(FakeTree(Rc::clone(&self.0))),
            input: Box::new(std::io::sink()),
            output: Box::new(Cursor::new(Vec::new())),
            error_output: Box::new(Cursor::new(world.error_output.clone())),
        })
    }

    fn channel(
        &self,
        _input: Box<dyn Write + Send>,
        _output: Box<dyn std::io::Read + Send>,
    ) -> Box<dyn ProcessTreeChannelPipes> {
        Box::new(FakePipes(Rc::clone(&self.0)))
    }

    fn now(&self) -> Duration {
        self.0.borrow().now
    }

    fn pause(&self, duration: Duration) {
        self.0.borrow_mut().now += duration;
    }
}

/// A system that starts nothing.
struct Refusing;

impl ProcessTreeSystem for Refusing {
    fn may_leave_own_job(&self) -> bool {
        true
    }

    fn start(
        &self,
        _start: &ProcessTreeStart<'_>,
    ) -> Result<StartedProcessTree, ProcessTreeStartError> {
        Err(ProcessTreeStartError {
            failure: ProcessTreeStartFailure::Unsupported,
            process_left: false,
        })
    }

    fn channel(
        &self,
        _input: Box<dyn Write + Send>,
        _output: Box<dyn std::io::Read + Send>,
    ) -> Box<dyn ProcessTreeChannelPipes> {
        unreachable!("nothing started")
    }

    fn now(&self) -> Duration {
        Duration::ZERO
    }

    fn pause(&self, _duration: Duration) {}
}

struct FakeTree(Rc<RefCell<World>>);

impl ProcessTree for FakeTree {
    fn wait_exit(&mut self, wait: Duration) -> Result<Option<u32>, ProcessTreeSystemError> {
        let mut world = self.0.borrow_mut();
        let until = world.now + wait;
        match world.exit {
            Some((at, exit_code)) if at <= until => {
                world.now = world.now.max(at);
                Ok(Some(exit_code))
            }
            _ => {
                world.now = until;
                Ok(None)
            }
        }
    }

    fn active_processes(&mut self) -> Result<u32, ProcessTreeSystemError> {
        let world = self.0.borrow();
        Ok(if world.terminated && world.termination_ends {
            0
        } else if world.exited() {
            // The child it started stays after it exits.
            1
        } else {
            2
        })
    }

    fn image_names(&mut self) -> Result<Vec<String>, ProcessTreeSystemError> {
        Ok(vec!["runner.exe".to_owned()])
    }

    fn terminate(&mut self) -> Result<(), ProcessTreeSystemError> {
        self.0.borrow_mut().terminated = true;
        Ok(())
    }
}

struct FakePipes(Rc<RefCell<World>>);

impl ProcessTreeChannelPipes for FakePipes {
    fn send(&mut self, bytes: &[u8]) -> Result<(), ProcessTreeSystemError> {
        self.0.borrow_mut().received.extend_from_slice(bytes);
        Ok(())
    }

    fn wait_sent(&mut self, _wait: Duration) -> Result<bool, ProcessTreeSystemError> {
        Ok(true)
    }

    fn receive(&mut self, wait: Duration) -> Result<ProcessTreeReceived, ProcessTreeSystemError> {
        let mut world = self.0.borrow_mut();
        let until = world.now + wait;
        if world.output.first().is_some_and(|(at, _)| *at <= until) {
            let (at, bytes) = world.output.remove(0);
            world.now = world.now.max(at);
            return Ok(ProcessTreeReceived::Bytes(bytes));
        }
        match world.exit {
            Some((at, _)) if at <= until => {
                world.now = world.now.max(at);
                Ok(ProcessTreeReceived::Ended)
            }
            _ => {
                world.now = until;
                Ok(ProcessTreeReceived::Nothing)
            }
        }
    }
}

/// The lend: notes when it was asked, and refuses when told to.
struct FakeLend {
    world: Rc<RefCell<World>>,
    refuse: bool,
    asked: u32,
}

impl LendDevice for FakeLend {
    type Failure = &'static str;

    fn lend(&mut self) -> Result<(), &'static str> {
        self.asked += 1;
        let mut world = self.world.borrow_mut();
        world.lent_at = Some(world.now);
        if self.refuse {
            Err("close not confirmed")
        } else {
            Ok(())
        }
    }
}

/// The probe's lines, in memory.
#[derive(Default)]
struct Lines(Vec<Vec<u8>>);

impl ProbeWriter for Lines {
    type Failure = ();

    fn line(&mut self, line: &[u8]) -> Result<(), ()> {
        self.0.push(line.to_vec());
        Ok(())
    }
}

fn frame_bytes(frame: WireFrame) -> Vec<u8> {
    let mut bytes = Vec::new();
    frame.write_to(&mut bytes).expect("a frame into memory");
    bytes
}

fn ready(nonce: &str) -> Vec<u8> {
    frame_bytes(
        Ready {
            protocol: proxy::PROTOCOL,
            nonce: nonce.to_owned(),
            adapter_name: "neutral adapter".to_owned(),
            adapter_version: "1.0".to_owned(),
            engine_version: "neutral engine 2".to_owned(),
        }
        .encode()
        .expect("a reply"),
    )
}

fn event(seq: u64, body: &[u8]) -> Vec<u8> {
    frame_bytes(
        Event {
            seq,
            sent_ms: Some(seq * 10),
            topic: "progress".to_owned(),
            bytes: body.to_vec(),
        }
        .encode()
        .expect("an event"),
    )
}

/// One run's results.
struct Ran {
    run: LentRun<&'static str>,
    world: Fake,
    asked: u32,
    summary: Option<ExternalProbeSummary>,
    cap: Option<(u64, u64)>,
    lines: Vec<Vec<u8>>,
}

/// Runs a step's program in `world` with the probe at `level` keeping at most `max_events`; the
/// run is stopped once its clock reaches `stop_at`, and the lend refuses when `refuse_lend`.
fn run_in(
    world: World,
    stop_at: Option<Duration>,
    refuse_lend: bool,
    level: ProbeLevel,
    max_events: u64,
) -> Ran {
    let fake = Fake(Rc::new(RefCell::new(world)));
    let (server, greeting) = ServerState::open(Hello {
        protocol: proxy::PROTOCOL,
        nonce: NONCE.to_owned(),
        device_access: DeviceAccess::Lent,
        probe: level,
        device: None,
    })
    .expect("the greeting");
    let folder = std::env::temp_dir().join("external-step");
    let program = folder.join("runner.exe");
    let arguments = vec!["--once".to_owned()];
    let mut lend = FakeLend {
        world: Rc::clone(&fake.0),
        refuse: refuse_lend,
        asked: 0,
    };
    let now_unix_ms = || 1_700_000_000_000_u64;
    let mut keeper = ProbeKeeper::new(
        recorded_level(level),
        max_events,
        1 << 30,
        Lines::default(),
        &now_unix_ms,
        Some(LAST_FRAME.to_owned()),
    );
    let stop = || stop_at.is_some_and(|at| fake.0.borrow().now >= at);
    let run = run_lent_step(
        &fake,
        LentStep {
            program: &program,
            arguments: &arguments,
            directory: &folder,
            limit: LIMIT,
            server,
            greeting,
        },
        &stop,
        &mut lend,
        &mut keeper,
        (),
    );
    let summary = keeper.summary(None);
    let cap = keeper.cap();
    let (lines, failure) = keeper.into_parts();
    assert!(failure.is_none(), "the probe's writer refused nothing");
    Ran {
        run,
        world: fake,
        asked: lend.asked,
        summary,
        cap,
        lines: lines.0,
    }
}

fn run_world(world: World) -> Ran {
    run_in(world, None, false, ProbeLevel::Events, 100)
}

/// The step's result as the host writes it, the output and the hash check fixed.
fn result_of(ran: &Ran) -> ExternalStepResult {
    step_result(&ran.run, ExternalHashCheck::Checked, None, ran.summary)
}

/// Every process of the tree was ended and the job confirmed empty.
fn assert_tree_ended(ran: &Ran) {
    assert!(ran.world.0.borrow().terminated, "the tree was terminated");
    assert!(ran.run.tree_confirmed, "the job was confirmed empty");
}

// H2, E6, LD4: the program is greeted (protocol, the run's nonce, `lent`, `events`), answers, and
// only then is the device lent; it reports one event and exits 0: the step's answer is that exit,
// its result (exit code, handshake, hash check, probe) goes on the effect, the event is one line
// of the probe's attachment, the child it left is ended and the job confirmed empty, and its error
// output is kept.
#[test]
fn s4_a_program_that_answers_is_lent_the_device_and_its_exit_0_is_its_effect() {
    let mut world = World::new()
        .writes(ms(100), ready(NONCE))
        .writes(ms(200), event(1, br#"{"stars":3}"#))
        .exits(ms(1_000), 0);
    world.error_output = b"engine log\n".to_vec();
    let ran = run_world(world);

    assert_eq!(ran.run.end, LentEnd::Exited { exit_code: 0 });
    assert_eq!(ran.run.error_output.bytes, b"engine log\n");
    assert!(!ran.run.error_output.truncated);
    assert!(ran.run.lent);
    assert_eq!(ran.asked, 1, "the device was lent once");
    let lent_at = ran.world.0.borrow().lent_at.expect("lent");
    assert!(lent_at >= ms(100), "lent after the reply came: {lent_at:?}");
    let received = ran.world.0.borrow().received.clone();
    let greeting = proxy::read_frame(&mut received.as_slice())
        .expect("a frame")
        .expect("the greeting");
    let hello = proxy::decode_hello(&greeting).expect("a greeting");
    assert_eq!(hello.nonce, NONCE);
    assert_eq!(hello.device_access, DeviceAccess::Lent);
    assert_eq!(hello.probe, ProbeLevel::Events);
    assert_tree_ended(&ran);
    assert_eq!(
        disposition(&ran.run),
        StepDisposition::Answer(ExternalStepAnswer::Exited { exit_code: 0 })
    );

    let result = result_of(&ran);
    assert_eq!(result.exit_code, Some(0));
    let handshake = result.handshake.as_ref().expect("the handshake's names");
    assert_eq!(handshake.adapter_name, "neutral adapter");
    assert_eq!(handshake.engine_version, "neutral engine 2");
    assert_eq!(result.hash_check, ExternalHashCheck::Checked);
    result.validate_exited().expect("an effect's result");
    let summary = result.probe.expect("the probe's summary");
    assert_eq!(summary.level, ExternalProbeLevel::Events);
    assert_eq!((summary.events, summary.dropped), (1, 0));
    assert!(summary.complete);
    let [line] = ran.lines.as_slice() else {
        panic!("one line: {:?}", ran.lines);
    };
    let line: serde_json::Value = serde_json::from_slice(line).expect("a JSON line");
    assert_eq!(line["seq"], json!(1));
    assert_eq!(line["raw"], json!(r#"{"stars":3}"#));
    assert_eq!(line["sent_ms"], json!(10));
    assert_eq!(line["received_step_ms"], json!(200));
    assert_eq!(line["last_frame_id"], json!(LAST_FRAME));
}

// E4: an exit with another code is still the program's own exit: its result goes on the effect,
// with the code, and the kernel fails the step with it.
#[test]
fn s4_an_exit_with_another_code_is_its_effect_with_the_code() {
    let ran = run_world(World::new().writes(ms(100), ready(NONCE)).exits(ms(500), 3));

    assert_eq!(
        disposition(&ran.run),
        StepDisposition::Answer(ExternalStepAnswer::Exited { exit_code: 3 })
    );
    let result = result_of(&ran);
    assert_eq!(result.exit_code, Some(3));
    result.validate_exited().expect("an effect's result");
    assert_tree_ended(&ran);
}

// H2: three handshakes that fail lend nothing and end the tree: a program that never answers (at
// the handshake's limit), one that answers with another nonce (at once), and one that exits before
// it answers (its exit code kept). Each result is a terminal's, without a handshake.
#[test]
fn s4_a_handshake_that_fails_lends_nothing_and_ends_the_tree() {
    let silent = run_world(World::new());
    assert_eq!(silent.run.end, LentEnd::HandshakeFailed { exit_code: None });
    assert!(
        silent.run.elapsed >= HANDSHAKE_LIMIT,
        "{:?}",
        silent.run.elapsed
    );
    assert!(silent.run.elapsed < HANDSHAKE_LIMIT + Duration::from_secs(6));

    let other_nonce =
        run_world(World::new().writes(ms(100), ready("ffffffffffffffffffffffffffffffff")));
    assert_eq!(
        other_nonce.run.end,
        LentEnd::HandshakeFailed { exit_code: None }
    );
    assert!(other_nonce.run.elapsed < Duration::from_secs(6));

    let exited = run_world(World::new().exits(ms(500), 2));
    assert_eq!(
        exited.run.end,
        LentEnd::HandshakeFailed { exit_code: Some(2) }
    );

    for ran in [&silent, &other_nonce, &exited] {
        assert_eq!(ran.asked, 0, "nothing was lent");
        assert!(!ran.run.lent);
        assert_tree_ended(ran);
        assert_eq!(
            disposition(&ran.run),
            StepDisposition::Answer(ExternalStepAnswer::HandshakeFailed)
        );
        let result = result_of(ran);
        assert!(result.handshake.is_none());
        result.validate().expect("a terminal's result");
        assert!(result.validate_exited().is_err(), "no effect's result");
    }
    assert_eq!(result_of(&exited).exit_code, Some(2));
    assert_eq!(result_of(&silent).exit_code, None);
}

// E7: a program that answered and never exits is ended at the step's limit, its whole tree with
// it; the result, without an exit code, is the terminal's.
#[test]
fn s4_the_limit_ends_the_whole_tree() {
    let ran = run_world(World::new().writes(ms(100), ready(NONCE)));

    assert_eq!(ran.run.end, LentEnd::TimedOut);
    assert!(ran.run.lent);
    assert_tree_ended(&ran);
    assert!(ran.run.elapsed >= LIMIT);
    assert_eq!(
        disposition(&ran.run),
        StepDisposition::Answer(ExternalStepAnswer::TimedOut)
    );
    let result = result_of(&ran);
    assert_eq!(result.exit_code, None);
    assert!(result.handshake.is_some());
    result.validate().expect("a terminal's result");
}

// E7: the run's stop (its deadline, a stop of the run, a person's pause whose drain timed out, the
// host's shutdown: the host's stop check answers each) ends the whole tree at once: after the
// handshake the device was lent; before it nothing was.
#[test]
fn s4_a_stop_ends_the_whole_tree() {
    let lent = run_in(
        World::new().writes(ms(100), ready(NONCE)),
        Some(Duration::from_secs(2)),
        false,
        ProbeLevel::Events,
        100,
    );
    assert_eq!(lent.run.end, LentEnd::Stopped);
    assert!(lent.run.lent);
    assert!(lent.run.elapsed < Duration::from_secs(3));
    assert_eq!(disposition(&lent.run), StepDisposition::Stopped);
    assert_tree_ended(&lent);

    let early = run_in(
        World::new().writes(ms(100), ready(NONCE)),
        Some(ms(50)),
        false,
        ProbeLevel::Events,
        100,
    );
    assert_eq!(early.run.end, LentEnd::Stopped);
    assert_eq!(early.asked, 0, "stopped before the handshake: nothing lent");
    assert_eq!(disposition(&early.run), StepDisposition::Stopped);
    assert_tree_ended(&early);
    let result = result_of(&early);
    assert!(result.handshake.is_none() && result.exit_code.is_none());
    result.validate().expect("a terminal's result");
}

// E7: a tree whose job is not confirmed empty fences the instance alone, whatever ended the
// program, even its own exit with 0: no effect is recorded.
#[test]
fn s4_a_tree_not_confirmed_empty_is_fenced() {
    let mut world = World::new()
        .writes(ms(100), ready(NONCE))
        .exits(ms(1_000), 0);
    world.termination_ends = false;
    let ran = run_world(world);

    assert_eq!(ran.run.end, LentEnd::Exited { exit_code: 0 });
    assert!(!ran.run.tree_confirmed);
    assert_eq!(disposition(&ran.run), StepDisposition::TreeUnconfirmed);
    result_of(&ran).validate().expect("a terminal's result");
}

// E6: the device could not be lent (its session's close not confirmed): the tree is ended, the
// close's failure is the run's.
#[test]
fn s4_a_lend_that_fails_ends_the_tree_and_lends_nothing() {
    let ran = run_in(
        World::new().writes(ms(100), ready(NONCE)),
        None,
        true,
        ProbeLevel::Events,
        100,
    );

    assert_eq!(ran.run.end, LentEnd::LendRefused);
    assert!(!ran.run.lent);
    assert_eq!(ran.run.lend_failure, Some("close not confirmed"));
    assert_eq!(disposition(&ran.run), StepDisposition::LendRefused);
    assert_tree_ended(&ran);
}

// PR3: past `probe.max_events` nothing more is kept, every event still counted: the summary says
// the probe is not complete and how many were dropped, the cap is reached once, and the step goes
// on to its exit.
#[test]
fn s4_events_past_the_bound_are_counted_and_not_kept() {
    let ran = run_in(
        World::new()
            .writes(ms(100), ready(NONCE))
            .writes(ms(200), event(1, b"one"))
            .writes(ms(300), event(2, b"two"))
            .writes(ms(400), event(3, b"three"))
            .exits(ms(1_000), 0),
        None,
        false,
        ProbeLevel::Events,
        2,
    );

    assert_eq!(ran.run.end, LentEnd::Exited { exit_code: 0 });
    assert_eq!(ran.lines.len(), 2);
    assert_eq!(ran.cap, Some((2, 2)));
    let summary = ran.summary.expect("the probe's summary");
    assert_eq!((summary.events, summary.dropped), (3, 1));
    assert!(!summary.complete);
    result_of(&ran)
        .validate_exited()
        .expect("an effect's result");
}

// H3: after a lent handshake the stream carries probe messages alone; a request ends the tree as a
// protocol error and nothing more is read; the refused bytes' excerpt is kept.
#[test]
fn s4_a_request_on_a_lent_stream_is_a_protocol_error() {
    let request = frame_bytes(
        Request {
            seq: 1,
            action: Action::Capture,
        }
        .encode()
        .expect("a request"),
    );
    let ran = run_world(
        World::new()
            .writes(ms(100), ready(NONCE))
            .writes(ms(200), request),
    );

    assert_eq!(ran.run.end, LentEnd::ProtocolInvalid(Refusal::LentFrame));
    assert!(ran.run.elapsed < Duration::from_secs(6));
    assert_tree_ended(&ran);
    assert_eq!(
        disposition(&ran.run),
        StepDisposition::Answer(ExternalStepAnswer::ProtocolInvalid {
            refusal: Refusal::LentFrame
        })
    );
    let excerpt = ran.run.excerpt.as_ref().expect("the excerpt");
    assert!(excerpt.starts_with(&proxy::MAGIC));
    let result = result_of(&ran);
    assert!(result.handshake.is_some() && result.exit_code.is_none());
    result.validate().expect("a terminal's result");
}

// LD4: where each end's result goes. A program that did not start, and every other end before its
// own exit, leaves its result on the run's terminal; a step whose program never started writes the
// result of one that did not (no time, no exit code, no handshake); only an exit after a handshake
// is an effect's.
#[test]
fn s4_each_end_leaves_its_result_where_the_ledger_takes_it() {
    let spawn = run_lent_step(
        &Refusing,
        LentStep {
            program: &std::env::temp_dir()
                .join("external-step")
                .join("runner.exe"),
            arguments: &[],
            directory: &std::env::temp_dir(),
            limit: LIMIT,
            server: ServerState::open(Hello {
                protocol: proxy::PROTOCOL,
                nonce: NONCE.to_owned(),
                device_access: DeviceAccess::Lent,
                probe: ProbeLevel::Off,
                device: None,
            })
            .expect("the greeting")
            .0,
            greeting: Hello {
                protocol: proxy::PROTOCOL,
                nonce: NONCE.to_owned(),
                device_access: DeviceAccess::Lent,
                probe: ProbeLevel::Off,
                device: None,
            }
            .encode()
            .expect("the greeting"),
        },
        &|| false,
        &mut FakeLend {
            world: Rc::new(RefCell::new(World::new())),
            refuse: false,
            asked: 0,
        },
        &mut ProbeKeeper::new(
            ExternalProbeLevel::Off,
            1,
            1 << 20,
            Lines::default(),
            &|| 0_u64,
            None,
        ),
        (),
    );
    assert_eq!(spawn.end, LentEnd::SpawnFailed);
    assert!(spawn.tree_confirmed, "nothing started, nothing left");
    assert_eq!(
        disposition(&spawn),
        StepDisposition::Answer(ExternalStepAnswer::SpawnFailed)
    );
    let result = step_result(&spawn, ExternalHashCheck::Unchecked, None, None);
    assert!(result.exit_code.is_none() && result.handshake.is_none() && result.probe.is_none());
    result.validate().expect("a terminal's result");

    let refused = not_started(ExternalHashCheck::Checked);
    assert_eq!(refused.duration_ms, 0);
    assert!(refused.exit_code.is_none() && refused.output.is_none());
    refused.validate().expect("a terminal's result");
    assert!(refused.validate_exited().is_err());
}

// K2: the arguments as the host fills them: the adb and the address of the instance's binding,
// the working directory, a choice's text and an integer in decimal; a value with `://`, a switch's
// or an ordered list's value, and a variable the run holds no value of refuse the step; an
// instance whose backend gives no adb refuses `{adb_path}`.
#[test]
fn s4_arguments_are_filled_or_refused() {
    let device = ExternalRunnerDevice {
        adb_path: "neutral-adb".to_owned(),
        address: "127.0.0.1:16384".to_owned(),
    };
    let work_dir = std::env::temp_dir().join("external-step");
    let values = |name: &str| match name {
        "stage" => Some(actingcommand_contract::FactValue::String(
            "stage_7".to_owned(),
        )),
        "rounds" => Some(actingcommand_contract::FactValue::Integer(3)),
        "web" => Some(actingcommand_contract::FactValue::String(
            "https://example.invalid".to_owned(),
        )),
        "switch" => Some(actingcommand_contract::FactValue::Boolean(true)),
        _ => None,
    };
    let fill = |argument: ExternalArgument, device: Option<&ExternalRunnerDevice>| {
        fill_argument(&argument, device, &work_dir, &values)
    };
    assert_eq!(
        fill(ExternalArgument::AdbPath, Some(&device)),
        Filled::Value("neutral-adb".to_owned())
    );
    assert_eq!(
        fill(ExternalArgument::DeviceAddress, Some(&device)),
        Filled::Value("127.0.0.1:16384".to_owned())
    );
    assert_eq!(
        fill(ExternalArgument::WorkDir, Some(&device)),
        Filled::Value(work_dir.to_str().expect("a text path").to_owned())
    );
    assert_eq!(
        fill(ExternalArgument::Variable("stage".to_owned()), None),
        Filled::Value("stage_7".to_owned())
    );
    assert_eq!(
        fill(ExternalArgument::Variable("rounds".to_owned()), None),
        Filled::Value("3".to_owned())
    );
    for refused in ["web", "switch", "nobody"] {
        assert_eq!(
            fill(ExternalArgument::Variable(refused.to_owned()), None),
            Filled::Refused,
            "{refused}"
        );
    }
    assert_eq!(
        fill(ExternalArgument::Literal("a://b".to_owned()), None),
        Filled::Refused
    );
    assert_eq!(
        fill(ExternalArgument::AdbPath, None),
        Filled::BackendUnsupported
    );
}

// PR5: an event's bytes are kept as they came: as a JSON string when they are UTF-8, else in
// base64, marked so; both read back to the same bytes.
#[test]
fn s4_an_event_line_keeps_its_bytes_as_they_came() {
    let text = Event {
        seq: 4,
        sent_ms: None,
        topic: "result".to_owned(),
        bytes: "\u{1}done\n".as_bytes().to_vec(),
    };
    let line: serde_json::Value =
        serde_json::from_slice(&event_line(&text, 5, 6, None)).expect("a JSON line");
    assert_eq!(line["raw"], json!("\u{1}done\n"));
    assert!(line.get("raw_base64").is_none() && line.get("sent_ms").is_none());

    let binary = Event {
        seq: 5,
        sent_ms: Some(9),
        topic: "result".to_owned(),
        bytes: vec![0xff, 0x00, 0x41],
    };
    let line: serde_json::Value =
        serde_json::from_slice(&event_line(&binary, 5, 6, Some(LAST_FRAME))).expect("a JSON line");
    assert_eq!(line["raw_base64"], json!("/wBB"));
    assert!(line.get("raw").is_none());
}

// E6: while an instance's device is lent, a keyless read-only observation of it is refused
// `device_lent_external` before anything is captured; once it is back, the observation is served.
#[test]
fn s4_an_observation_of_a_lent_instance_is_refused() {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = host_with_state(&root, "node.a", Arc::clone(&state));
    let mut client = TestClient::connect(&host);

    host.lend_instance_for_test("node.a", true)
        .expect("the instance lent");
    let captures_before = state.capture_count.load(Ordering::Acquire);
    let observe = client.request(RuntimeOperation::ObserveReadonly {
        instance_alias: "node.a".to_owned(),
    });
    let refused = client.send(&observe);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    let outcome = refused.outcome();
    assert_eq!(
        outcome.code().as_str(),
        HostCode::DeviceLentExternal.as_str()
    );
    assert_eq!(outcome.value("alias"), Some(&json!("node.a")));
    assert_eq!(outcome.value("operation"), Some(&json!("observe_readonly")));
    assert_eq!(
        state.capture_count.load(Ordering::Acquire),
        captures_before,
        "nothing captured"
    );

    host.lend_instance_for_test("node.a", false)
        .expect("the instance back");
    let observe = client.request(RuntimeOperation::ObserveReadonly {
        instance_alias: "node.a".to_owned(),
    });
    let served = client.send(&observe);
    assert_eq!(served.state(), RuntimeReceiptState::Completed, "{served:?}");
    drop(client);
    host.close().expect("close runtime host");
}

/// A `linear_steps` source package of game `neutral` without an external step: `open` taps from
/// `home` (a red first pixel) into `done` (a white one).
fn write_native_package(directory: &Path) {
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.s4.native",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 2, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 50,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 1
    });
    let probe = |id: &str, expected: [u8; 3]| {
        json!({"id": id,
               "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
               "expected": expected})
    };
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "S4 native fixture",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [probe("first_red", [255, 0, 0]), probe("first_white", [255, 255, 255])],
        "page_rules": {
            "home": {"required": ["first_red"]},
            "done": {"required": ["first_white"]}
        },
        "entry_page": "home",
        "target_page": "done",
        "max_steps": 1,
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "task_done", "effect": "no_designated_effect",
             "terminal_pages": ["done"]}
        ]},
        "operations": [
            {"id": "open", "from": "home", "to": "done",
             "click": {"kind": "point", "x": 1, "y": 0},
             "unguarded_trusted_coordinate": true,
             "expect_after": {"page_id": "done", "timeout_ms": 200}}
        ]
    });
    for (path, value) in [
        ("control.json", control),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ] {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().expect("package file parent")).expect("package dir");
        fs::write(
            path,
            serde_json::to_vec_pretty(&value).expect("package JSON"),
        )
        .expect("write package file");
    }
}

// LD2, LD4: a run without an external step writes its records as before: no step start carries a
// runner's tag, no effect and no terminal carries a program's result, and none of their records
// names either member.
#[test]
fn s4_a_run_without_an_external_step_writes_no_external_member() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("s4-native");
    write_native_package(&package);
    let device = Arc::new(FakeState::default());
    *device.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(|_: usize, inputs: usize| match inputs {
            0 => Vec::<(usize, [u8; 3])>::new(),
            _ => vec![(0_usize, [255_u8, 255, 255])],
        }));
    device.physical_task_geometry.store(true, Ordering::Release);
    *device
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root).with_runtime_clock(clock),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&device),
        )),
    )
    .expect("runtime host");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            POLICY_INSTANCE_ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.to_string_lossy().into_owned())
                .expect("task request"),
        ),
    );
    let receipt = host
        .process_request_for_test(&run, ConnectionId::new(501).expect("connection"))
        .expect("run receipt");
    let events = all_events(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");

    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        receipt.outcome()
    );
    let mut starts = 0;
    let mut effects = 0;
    let mut terminals = 0;
    for event in &events {
        let EventPayload::Task(TaskPayload::Semantic(payload)) = event.payload() else {
            continue;
        };
        match payload.fact() {
            TaskSemanticFact::StepStarted { external, .. } => {
                starts += 1;
                assert!(external.is_none());
            }
            TaskSemanticFact::EffectCompleted {
                external_result, ..
            } => {
                effects += 1;
                assert!(external_result.is_none());
            }
            TaskSemanticFact::TerminalCommitted {
                external_result, ..
            } => {
                terminals += 1;
                assert!(external_result.is_none());
            }
            _ => continue,
        }
        let written = serde_json::to_string(payload.fact()).expect("the record's fact");
        assert!(
            !written.contains("\"external\"") && !written.contains("\"external_result\""),
            "{written}"
        );
    }
    assert_eq!((starts, effects, terminals), (1, 1, 1));
}
