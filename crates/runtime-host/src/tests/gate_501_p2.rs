// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 P2 (`contracts/external-proxy.md`; `contracts/linear-steps.md`, "External steps",
//! "The host"; the coordinator's work order of 12-16, items 1 to 13): the host's half of an
//! external step of the `proxy` form, whose program reaches no device and asks the run for every
//! frame and input.
//!
//! The run of a step's program (`run_proxy_step`) goes through a fake system whose clock moves only
//! while the process tree's runner or a read of the channel waits, or the runner pauses: its
//! started process writes scheduled frames on its standard output, exits at a time or never, and
//! leaves one child in its job after it exits; a termination ends the job's processes. The run's
//! own capture and input are a fake that notes what it was asked, when, and whether it did it, and
//! refuses as the test says, as a gate of the run refuses (its failure a word here); the probe's
//! lines go to memory. Nothing of this machine is started, read or ended: the program's path is a
//! name in the system's temporary folder that the fake never opens.

use super::*;
use crate::host::external_step::{
    LentEnd, LentRun, ProbeKeeper, ProbeWriter, ProxyDenied, ProxyFrame, ProxyService, ProxyStep,
    StepDisposition, disposition, proxy_backend_refusal, recorded_level, run_proxy_step,
    step_result,
};
use actingcommand_contract::external_proxy::{
    self as proxy, Action, AnswerResult, DeviceAccess, Event, Hello, PixelFormat, ProbeLevel,
    Ready, Refusal, Request, ServerState, WireFrame,
};
use actingcommand_contract::{
    ApplicationLifecycleAction, ExternalHashCheck, ExternalProbeSummary, ExternalProxyCounts,
    InputAction, InputPathPoint,
};
use actingcommand_device::{
    ProcessTree, ProcessTreeChannelPipes, ProcessTreeReceived, ProcessTreeStart,
    ProcessTreeStartError, ProcessTreeSystem, ProcessTreeSystemError, StartedProcessTree,
};
use actingcommand_execution_kernel::{
    ExternalHandshakeFailure, ExternalRunStage, ExternalStepAnswer, StepKey,
};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

/// The nonce of every greeting here.
const NONCE: &str = "0123456789abcdef0123456789abcdef";
/// The device id of every greeting here.
const DEVICE: &str = "fedcba9876543210fedcba9876543210";
/// The step's limit of every run here but one.
const LIMIT: Duration = Duration::from_secs(60);
/// The handshake's time of every run here: a runner's default `handshake_ms`.
const HANDSHAKE: Duration = Duration::from_secs(30);
/// The shortest time between two captures of every run here: a runner's default
/// `capture_interval_ms`.
const INTERVAL: Duration = Duration::from_millis(1_000);
/// The device frame's size, and its bytes of `rgb8`.
const WIDTH: u32 = 4;
const HEIGHT: u32 = 3;
const FRAME_BYTES: usize = 4 * 3 * 3;

fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

/// What the run was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    Capture,
    Input(InputAction),
    Application(ApplicationLifecycleAction),
}

struct World {
    now: Duration,
    /// When the started process exits and its exit code; `None`: never.
    exit: Option<(Duration, u32)>,
    /// What it writes on its standard output, in time order.
    output: Vec<(Duration, Vec<u8>)>,
    /// When the job was terminated.
    terminated: Option<Duration>,
    /// What it read on its standard input.
    received: Vec<u8>,
    /// Its standard input takes nothing from this time on (it closed it).
    input_closed_at: Option<Duration>,
    /// When the Runtime let the channel's pipes go, closing the program's standard input.
    pipes_dropped: Option<Duration>,
    /// What the run was asked, when, and whether it did it.
    asked: Vec<(Duration, Asked, bool)>,
}

impl World {
    fn new() -> Self {
        Self {
            now: Duration::ZERO,
            exit: None,
            output: Vec::new(),
            terminated: None,
            received: Vec::new(),
            input_closed_at: None,
            pipes_dropped: None,
            asked: Vec::new(),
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
        Ok(StartedProcessTree {
            process_id: 7,
            tree: Box::new(FakeTree(Rc::clone(&self.0))),
            input: Box::new(std::io::sink()),
            output: Box::new(Cursor::new(Vec::new())),
            error_output: Box::new(Cursor::new(Vec::new())),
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
        Ok(if world.terminated.is_some() {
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
        let mut world = self.0.borrow_mut();
        let now = world.now;
        world.terminated.get_or_insert(now);
        Ok(())
    }
}

struct FakePipes(Rc<RefCell<World>>);

impl ProcessTreeChannelPipes for FakePipes {
    fn send(&mut self, bytes: &[u8]) -> Result<(), ProcessTreeSystemError> {
        let mut world = self.0.borrow_mut();
        if world.input_closed_at.is_some_and(|at| world.now >= at) {
            return Err(ProcessTreeSystemError::Io(std::io::ErrorKind::BrokenPipe));
        }
        world.received.extend_from_slice(bytes);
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

impl Drop for FakePipes {
    fn drop(&mut self) {
        let mut world = self.0.borrow_mut();
        let now = world.now;
        world.pipes_dropped = Some(now);
    }
}

/// The run's own capture and input: notes what it is asked and answers as the test says.
struct FakeRun {
    world: Rc<RefCell<World>>,
    /// The request to the run (from 0) that is denied, and how.
    deny: Option<(usize, ProxyDenied<&'static str>)>,
}

impl FakeRun {
    fn ask(&mut self, asked: Asked) -> Result<usize, ProxyDenied<&'static str>> {
        let mut world = self.world.borrow_mut();
        let index = world.asked.len();
        let now = world.now;
        let denied = match &self.deny {
            Some((at, denied)) if *at == index => Some(denied.clone()),
            _ => None,
        };
        world.asked.push((now, asked, denied.is_none()));
        match denied {
            Some(denied) => Err(denied),
            None => Ok(index),
        }
    }
}

impl ProxyService for FakeRun {
    type Failure = &'static str;

    fn capture(&mut self) -> Result<ProxyFrame, ProxyDenied<&'static str>> {
        let index = self.ask(Asked::Capture)?;
        Ok(ProxyFrame {
            width: WIDTH,
            height: HEIGHT,
            pixel_format: PixelFormat::Rgb8,
            pixels: vec![u8::try_from(index).unwrap_or(u8::MAX); FRAME_BYTES],
            run_frame_id: Some(format!("frame-{index}")),
        })
    }

    fn input(&mut self, action: InputAction) -> Result<(), ProxyDenied<&'static str>> {
        self.ask(Asked::Input(action)).map(|_| ())
    }

    fn application(
        &mut self,
        action: ApplicationLifecycleAction,
    ) -> Result<(), ProxyDenied<&'static str>> {
        self.ask(Asked::Application(action)).map(|_| ())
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

fn ready() -> Vec<u8> {
    frame_bytes(
        Ready {
            protocol: proxy::PROTOCOL,
            nonce: NONCE.to_owned(),
            adapter_name: "neutral adapter".to_owned(),
            adapter_version: "1.0".to_owned(),
            engine_version: "neutral engine 2".to_owned(),
        }
        .encode()
        .expect("a reply"),
    )
}

fn request(seq: u64, action: Action) -> Request {
    Request { seq, action }
}

fn sent(request: &Request) -> Vec<u8> {
    frame_bytes(request.encode().expect("a request"))
}

fn tap(seq: u64, frame: u64, x: i32, y: i32) -> Request {
    request(seq, Action::Tap { frame, x, y })
}

fn event(seq: u64) -> Vec<u8> {
    frame_bytes(
        Event {
            seq,
            sent_ms: None,
            topic: "progress".to_owned(),
            bytes: br#"{"neutral":1}"#.to_vec(),
        }
        .encode()
        .expect("an event"),
    )
}

/// A frame of the wire, its header written as given (for a header no encoder makes).
fn raw_frame(header: &serde_json::Value) -> Vec<u8> {
    let header = serde_json::to_vec(header).expect("a header");
    let mut bytes = proxy::MAGIC.to_vec();
    bytes.extend_from_slice(&u32::try_from(header.len()).expect("a length").to_be_bytes());
    bytes.extend_from_slice(&0_u32.to_be_bytes());
    bytes.extend_from_slice(&header);
    bytes
}

/// One run's results.
struct Ran {
    run: LentRun<&'static str>,
    world: Rc<RefCell<World>>,
    summary: Option<ExternalProbeSummary>,
    lines: Vec<Vec<u8>>,
}

impl Ran {
    /// What the run was asked, in order.
    fn asked(&self) -> Vec<(Duration, Asked, bool)> {
        self.world.borrow().asked.clone()
    }

    /// The frames the program read on its standard input, the greeting first.
    fn written(&self) -> Vec<WireFrame> {
        let received = self.world.borrow().received.clone();
        let mut input = received.as_slice();
        let mut frames = Vec::new();
        while let Some(frame) = proxy::read_frame(&mut input).expect("a whole frame") {
            frames.push(frame);
        }
        frames
    }

    /// The answers the program read, each decoded against the request it answers.
    fn answers(&self, requests: &[&Request]) -> Vec<AnswerResult> {
        let written = self.written();
        assert_eq!(
            written.len(),
            requests.len() + 1,
            "the greeting and one answer a request"
        );
        written
            .into_iter()
            .skip(1)
            .zip(requests)
            .map(|(frame, request)| {
                proxy::decode_answer(frame, request)
                    .expect("an answer")
                    .result
            })
            .collect()
    }

    /// Whether the program's output still holds frames the Runtime never read.
    fn unread(&self) -> usize {
        self.world.borrow().output.len()
    }
}

/// Runs a proxy step's program in `world`, its run's own capture and input denying as `deny`
/// says; the run is stopped once its clock reaches `stop_at`, and the step's limit is `limit`.
fn run_in(
    world: World,
    stop_at: Option<Duration>,
    limit: Duration,
    deny: Option<(usize, ProxyDenied<&'static str>)>,
) -> Ran {
    let shared = Rc::new(RefCell::new(world));
    let fake = Fake(Rc::clone(&shared));
    let (server, greeting) = ServerState::open(Hello {
        protocol: proxy::PROTOCOL,
        nonce: NONCE.to_owned(),
        device_access: DeviceAccess::Proxy,
        probe: ProbeLevel::Events,
        device: Some(DEVICE.to_owned()),
    })
    .expect("the greeting");
    let folder = std::env::temp_dir().join("external-step");
    let program = folder.join("runner.exe");
    let mut service = FakeRun {
        world: Rc::clone(&shared),
        deny,
    };
    let now_unix_ms = || 1_700_000_000_000_u64;
    let mut keeper = ProbeKeeper::new(
        recorded_level(ProbeLevel::Events),
        100,
        1 << 30,
        Lines::default(),
        &now_unix_ms,
        None,
    );
    let stop = || stop_at.is_some_and(|at| shared.borrow().now >= at);
    let run = run_proxy_step(
        &fake,
        ProxyStep {
            program: &program,
            arguments: &[],
            directory: &folder,
            limit,
            handshake: HANDSHAKE,
            capture_interval: INTERVAL,
            server,
            greeting,
        },
        &stop,
        &mut service,
        &mut keeper,
        (),
    );
    let summary = keeper.summary(None);
    let (lines, failure) = keeper.into_parts();
    assert!(failure.is_none(), "the probe's writer refused nothing");
    Ran {
        run,
        world: shared,
        summary,
        lines: lines.0,
    }
}

fn run_world(world: World) -> Ran {
    run_in(world, None, LIMIT, None)
}

/// Every process of the tree was ended, the job confirmed empty and the program's standard input
/// closed.
fn assert_tree_ended(ran: &Ran) {
    assert!(
        ran.world.borrow().terminated.is_some(),
        "the tree was ended"
    );
    assert!(ran.run.tree_confirmed, "the job was confirmed empty");
    assert!(
        ran.world.borrow().pipes_dropped.is_some(),
        "its standard input was closed"
    );
}

/// No input and no application's action was asked of the run at or after `from`.
fn assert_no_input_from(ran: &Ran, from: Duration) {
    let late: Vec<_> = ran
        .asked()
        .into_iter()
        .filter(|(at, asked, _)| *at >= from && *asked != Asked::Capture)
        .collect();
    assert!(late.is_empty(), "inputs after {from:?}: {late:?}");
}

// Items 3 to 6 and 11: the program is greeted `proxy` with the run's device id and no `begin`
// follows its reply; each request of the closed set is then served by the run's own capture and
// input, one at a time and in order, and answered: a capture with the device's own frame under
// the id 1, then 2; a tap, a swipe, a long tap, a whole stroke (one press through its points in
// the whole frame), the back key (as a key step presses it) and an application's restart with
// `ok`. The second capture, asked 700 ms after the first, waits for the interval and is taken
// 1000 ms after it. The program reports one event between them, whose line names the run's frame
// handed last. It exits with 0: the step's answer is that exit, nothing was lent, and the result
// counts two captures and five inputs (an application's action is no input).
#[test]
fn p2_each_request_of_the_closed_set_is_served_by_the_run_and_counted() {
    let points = vec![
        InputPathPoint { x: 0, y: 0 },
        InputPathPoint { x: 3, y: 2 },
        InputPathPoint { x: 1, y: 1 },
    ];
    let requests = [
        request(1, Action::Capture),
        tap(2, 1, 1, 1),
        request(
            3,
            Action::Swipe {
                frame: 1,
                x1: 0,
                y1: 0,
                x2: 3,
                y2: 2,
                duration_ms: 100,
            },
        ),
        request(
            4,
            Action::LongTap {
                frame: 1,
                x: 2,
                y: 2,
                duration_ms: 500,
            },
        ),
        request(
            5,
            Action::Drag {
                frame: 1,
                points: points.clone(),
                segment_duration_ms: vec![100, 120],
                corner_hold_ms: 50,
            },
        ),
        request(
            6,
            Action::Key {
                frame: 1,
                key: "back".to_owned(),
            },
        ),
        request(
            7,
            Action::Application {
                action: ApplicationLifecycleAction::Restart,
            },
        ),
        request(8, Action::Capture),
    ];
    let mut world = World::new()
        .writes(ms(100), ready())
        .writes(ms(200), sent(&requests[0]))
        .writes(ms(250), event(1));
    for (at, request) in (300..).step_by(100).zip(&requests[1..]) {
        world = world.writes(ms(at), sent(request));
    }
    let ran = run_world(world.exits(ms(3_000), 0));

    assert_eq!(ran.run.end, LentEnd::Exited { exit_code: 0 });
    assert_eq!(
        disposition(&ran.run),
        StepDisposition::Answer(ExternalStepAnswer::Exited { exit_code: 0 })
    );
    assert!(!ran.run.lent, "nothing was lent");
    assert_tree_ended(&ran);
    let written = ran.written();
    let hello = proxy::decode_hello(&written[0]).expect("the greeting");
    assert_eq!(hello.device_access, DeviceAccess::Proxy);
    assert_eq!(hello.device.as_deref(), Some(DEVICE));
    assert_eq!(hello.nonce, NONCE);
    assert!(
        proxy::decode_begin(&written[1]).is_err(),
        "no begin follows a proxy program's reply"
    );
    let answers = ran.answers(&requests.iter().collect::<Vec<_>>());
    let AnswerResult::Frame(first) = &answers[0] else {
        panic!("a frame: {:?}", answers[0]);
    };
    assert_eq!(
        (first.id, first.width, first.height, first.pixel_format),
        (1, WIDTH, HEIGHT, PixelFormat::Rgb8)
    );
    assert_eq!(first.pixels, vec![0; FRAME_BYTES]);
    assert_eq!(answers[1..7], vec![AnswerResult::Done; 6]);
    let AnswerResult::Frame(second) = &answers[7] else {
        panic!("a frame: {:?}", answers[7]);
    };
    assert_eq!(second.id, 2);

    let asked = ran.asked();
    let what: Vec<Asked> = asked.iter().map(|(_, asked, _)| asked.clone()).collect();
    assert_eq!(
        what,
        vec![
            Asked::Capture,
            Asked::Input(InputAction::Tap { x: 1, y: 1 }),
            Asked::Input(InputAction::Swipe {
                x1: 0,
                y1: 0,
                x2: 3,
                y2: 2,
                duration_ms: 100,
            }),
            Asked::Input(InputAction::LongTap {
                x: 2,
                y: 2,
                duration_ms: 500,
            }),
            Asked::Input(InputAction::SingleTouchPathDragV1 {
                box_x: 0,
                box_y: 0,
                box_width: 4,
                box_height: 3,
                points,
                segment_duration_ms: vec![100, 120],
                corner_hold_ms: 50,
            }),
            Asked::Input(StepKey::Back.action()),
            Asked::Application(ApplicationLifecycleAction::Restart),
            Asked::Capture,
        ]
    );
    assert!(asked.iter().all(|(_, _, done)| *done), "{asked:?}");
    assert_eq!(asked[0].0, ms(200));
    assert_eq!(
        asked[7].0,
        ms(1_200),
        "the interval after the first capture"
    );

    let result = step_result(&ran.run, ExternalHashCheck::Checked, None, ran.summary);
    assert_eq!(
        result.proxy,
        Some(ExternalProxyCounts {
            captures: 2,
            inputs: 5,
        })
    );
    assert_eq!(result.exit_code, Some(0));
    result.validate_exited().expect("an effect's result");
    let [line] = ran.lines.as_slice() else {
        panic!("one line: {:?}", ran.lines);
    };
    let line: serde_json::Value = serde_json::from_slice(line).expect("a JSON line");
    assert_eq!(line["seq"], json!(1));
    assert_eq!(line["last_frame_id"], json!("frame-0"));
}

// Items 4 and 5: a key outside the vocabulary is answered `unsupported` without asking the run,
// and the step goes on (the tap after it is served); the step's result counts it apart. An input
// that names another frame than the last one handed, or one before any frame was handed, is
// answered `refused`, nothing is asked of the run, the step ends (its own answer, which the kernel
// ends the run with) and nothing more is read.
#[test]
fn p2_a_key_outside_the_vocabulary_is_unsupported_and_an_input_on_another_frame_is_refused() {
    let capture = request(1, Action::Capture);
    let home = request(
        2,
        Action::Key {
            frame: 1,
            key: "home".to_owned(),
        },
    );
    let after = tap(3, 1, 2, 1);
    let ran = run_world(
        World::new()
            .writes(ms(100), ready())
            .writes(ms(200), sent(&capture))
            .writes(ms(300), sent(&home))
            .writes(ms(400), sent(&after))
            .exits(ms(1_000), 0),
    );
    assert_eq!(ran.run.end, LentEnd::Exited { exit_code: 0 });
    assert_eq!(ran.run.unsupported, 1);
    let answers = ran.answers(&[&capture, &home, &after]);
    assert_eq!(answers[1], AnswerResult::Unsupported);
    assert_eq!(answers[2], AnswerResult::Done);
    let what: Vec<Asked> = ran.asked().into_iter().map(|(_, asked, _)| asked).collect();
    assert_eq!(
        what,
        vec![
            Asked::Capture,
            Asked::Input(InputAction::Tap { x: 2, y: 1 })
        ]
    );
    assert_eq!(
        ran.run.proxy,
        Some(ExternalProxyCounts {
            captures: 1,
            inputs: 1,
        })
    );

    for (case, stale, first) in [
        ("another frame", tap(2, 2, 1, 1), Some(capture.clone())),
        ("before any frame", tap(1, 1, 1, 1), None),
    ] {
        let mut world = World::new().writes(ms(100), ready());
        let mut requests = Vec::new();
        if let Some(first) = &first {
            world = world.writes(ms(200), sent(first));
            requests.push(first);
        }
        let later = request(stale.seq + 1, Action::Capture);
        let ran = run_world(
            world
                .writes(ms(300), sent(&stale))
                .writes(ms(400), sent(&later)),
        );
        assert_eq!(ran.run.end, LentEnd::InputFrameStale, "{case}");
        assert_eq!(
            disposition(&ran.run),
            StepDisposition::Answer(ExternalStepAnswer::InputFrameStale),
            "{case}"
        );
        requests.push(&stale);
        let answers = ran.answers(&requests);
        assert_eq!(answers.last(), Some(&AnswerResult::Refused), "{case}");
        assert_no_input_from(&ran, Duration::ZERO);
        assert_eq!(
            ran.unread(),
            1,
            "{case}: the request after it was never read"
        );
        assert_tree_ended(&ran);
    }
}

/// Runs a program that asks for a capture, then `second`, then a tap that never comes to be
/// read, the run's request numbered `refused` (from 0) refused by the gate `gate`.
fn refused_by(gate: &'static str, second: Action, refused: usize) -> (Ran, Vec<Request>) {
    let requests = vec![
        request(1, Action::Capture),
        request(2, second),
        tap(3, 1, 1, 1),
    ];
    let ran = run_in(
        World::new()
            .writes(ms(100), ready())
            .writes(ms(200), sent(&requests[0]))
            .writes(ms(300), sent(&requests[1]))
            .writes(ms(400), sent(&requests[2])),
        None,
        LIMIT,
        Some((refused, ProxyDenied::Refused(gate))),
    );
    (ran, requests)
}

/// A gate's refusal: the request was answered `refused`, the step ends with that gate's own
/// failure, the tree was ended, the `unread` requests after it were never read and nothing more
/// was asked of the run.
fn assert_ended_by_gate(ran: &Ran, gate: &str, answered: &[&Request], unread: usize) {
    assert_eq!(ran.run.end, LentEnd::GateRefused, "{gate}");
    assert_eq!(ran.run.gate_failure, Some(gate), "{gate}");
    assert_eq!(
        disposition(&ran.run),
        StepDisposition::GateRefused,
        "{gate}"
    );
    assert_eq!(
        ran.answers(answered).last(),
        Some(&AnswerResult::Refused),
        "{gate}"
    );
    let asked = ran.asked();
    let (refused_at, _, done) = asked.last().expect("the refused request").clone();
    assert!(!done, "{gate}: the refused request was not done");
    assert_no_input_from(ran, refused_at + ms(1));
    assert_eq!(
        ran.unread(),
        unread,
        "{gate}: what came after it was never read"
    );
    assert_tree_ended(ran);
}

// Item 7, the foreground: the run's input gate finds another application in front and refuses
// the tap.
#[test]
fn p2_a_tap_the_foreground_gate_refuses_ends_the_step_with_its_code() {
    let (ran, requests) = refused_by("application_not_foreground", tap(0, 1, 1, 1).action, 1);
    assert_ended_by_gate(
        &ran,
        "application_not_foreground",
        &[&requests[0], &requests[1]],
        1,
    );
}

// Item 7, the fence: the instance is fenced, and the first capture is refused before anything;
// neither request after it is read.
#[test]
fn p2_a_capture_of_a_fenced_instance_ends_the_step_with_its_code() {
    let (ran, requests) = refused_by("instance_resources_fenced", Action::Capture, 0);
    assert_ended_by_gate(&ran, "instance_resources_fenced", &[&requests[0]], 2);
    assert_eq!(ran.run.proxy.map(|counts| counts.captures), Some(0));
}

// Item 7, a pause: a person's pause of the run refuses the swipe.
#[test]
fn p2_a_swipe_a_pause_refuses_ends_the_step_with_its_code() {
    let (ran, requests) = refused_by(
        "contained_task_paused",
        Action::Swipe {
            frame: 1,
            x1: 0,
            y1: 0,
            x2: 1,
            y2: 1,
            duration_ms: 100,
        },
        1,
    );
    assert_ended_by_gate(
        &ran,
        "contained_task_paused",
        &[&requests[0], &requests[1]],
        1,
    );
}

// Item 7, the key: the run's lease was handed on, and the application's action is refused.
#[test]
fn p2_an_application_action_on_a_key_handed_on_ends_the_step_with_its_code() {
    let (ran, requests) = refused_by(
        "lease_handed_on",
        Action::Application {
            action: ApplicationLifecycleAction::Launch,
        },
        1,
    );
    assert_ended_by_gate(&ran, "lease_handed_on", &[&requests[0], &requests[1]], 1);
}

// Items 8 and 9: a capture sooner than the interval waits for it; the run's stop at 700 ms, while
// it waits, ends the step there: the second capture is never taken, no input is asked from then
// on, nothing more is read (the tap after it stays unread), the program's standard input is closed
// and its tree ended; the step ends with the stop. The step's limit at 900 ms ends it the same
// way, its answer the limit.
#[test]
fn p2_a_stop_or_the_limit_while_a_capture_waits_ends_the_step_with_nothing_more() {
    let world = || {
        World::new()
            .writes(ms(100), ready())
            .writes(ms(200), sent(&request(1, Action::Capture)))
            .writes(ms(300), sent(&request(2, Action::Capture)))
            .writes(ms(1_300), sent(&tap(3, 2, 1, 1)))
    };
    let stopped = run_in(world(), Some(ms(700)), LIMIT, None);
    let limited = run_in(world(), None, ms(900), None);
    for (case, ran, end) in [
        ("the stop", &stopped, LentEnd::Stopped),
        ("the limit", &limited, LentEnd::TimedOut),
    ] {
        assert_eq!(ran.run.end, end, "{case}");
        let asked = ran.asked();
        assert_eq!(asked.len(), 1, "{case}: one capture only: {asked:?}");
        assert_no_input_from(ran, Duration::ZERO);
        assert_eq!(ran.unread(), 1, "{case}: the tap was never read");
        assert_eq!(
            ran.written().len(),
            2,
            "{case}: the greeting and one answer"
        );
        assert_tree_ended(ran);
        let terminated = ran.world.borrow().terminated.expect("ended");
        assert!(
            terminated >= ms(700) && terminated <= ms(925),
            "{case}: ended at {terminated:?}"
        );
    }
    assert_eq!(disposition(&stopped.run), StepDisposition::Stopped);
    assert_eq!(
        disposition(&limited.run),
        StepDisposition::Answer(ExternalStepAnswer::TimedOut)
    );
}

// Item 9: while the program is awaited the run's stop is read at least every 25 ms: a stop at
// 500 ms ends the tree by 525 ms, and the tap the program sends at 1000 ms is never read or
// served.
#[test]
fn p2_a_stop_while_the_program_is_awaited_ends_the_tree_within_a_poll() {
    let ran = run_in(
        World::new()
            .writes(ms(100), ready())
            .writes(ms(200), sent(&request(1, Action::Capture)))
            .writes(ms(1_000), sent(&tap(2, 1, 1, 1))),
        Some(ms(500)),
        LIMIT,
        None,
    );
    assert_eq!(ran.run.end, LentEnd::Stopped);
    assert_eq!(disposition(&ran.run), StepDisposition::Stopped);
    let terminated = ran.world.borrow().terminated.expect("ended");
    assert!(
        terminated >= ms(500) && terminated <= ms(525),
        "ended at {terminated:?}"
    );
    assert_no_input_from(&ran, Duration::ZERO);
    assert_eq!(ran.unread(), 1, "the tap was never read");
    assert_tree_ended(&ran);
}

// Item 10: bytes that are no frame end the step (`external_proxy_protocol_invalid`, the codec's
// word), the excerpt keeps them, and nothing after them is taken, a whole request behind them in
// the same write included (no new search for the next magic); a header over its bound likewise; a
// point outside the frame the input names is a value out of its bounds.
#[test]
fn p2_bytes_out_of_the_protocol_end_the_step_and_nothing_after_them_is_taken() {
    let capture = sent(&request(1, Action::Capture));
    let mut noise = b"engine log line\n".to_vec();
    noise.extend_from_slice(&capture);
    let mut long_header = proxy::MAGIC.to_vec();
    long_header.extend_from_slice(&(proxy::MAX_HEADER_BYTES + 1).to_be_bytes());
    long_header.extend_from_slice(&0_u32.to_be_bytes());
    for (case, bytes, refusal) in [
        ("log text", noise, Refusal::MagicMismatch),
        ("a long header", long_header, Refusal::HeaderTooLong),
    ] {
        let ran = run_world(World::new().writes(ms(100), ready()).writes(ms(200), bytes));
        assert_eq!(ran.run.end, LentEnd::ProtocolInvalid(refusal), "{case}");
        assert_eq!(
            disposition(&ran.run),
            StepDisposition::Answer(ExternalStepAnswer::ProtocolInvalid { refusal }),
            "{case}"
        );
        assert!(
            ran.asked().is_empty(),
            "{case}: nothing was asked of the run"
        );
        assert!(ran.run.excerpt.is_some(), "{case}: an excerpt is kept");
        assert_tree_ended(&ran);
    }

    let off = tap(2, 1, i32::try_from(WIDTH).expect("a side"), 0);
    let ran = run_world(
        World::new()
            .writes(ms(100), ready())
            .writes(ms(200), capture)
            .writes(ms(300), sent(&off)),
    );
    assert_eq!(ran.run.end, LentEnd::ProtocolInvalid(Refusal::ValueInvalid));
    assert_no_input_from(&ran, Duration::ZERO);
    assert_tree_ended(&ran);
}

// Item 10: a reply of another protocol fails the handshake (`protocol_mismatch`), its own code;
// nothing is asked of the run.
#[test]
fn p2_a_reply_of_another_protocol_fails_the_handshake() {
    let reply = raw_frame(&json!({
        "kind": "ready",
        "protocol": proxy::PROTOCOL + 1,
        "nonce": NONCE,
        "adapter_name": "neutral adapter",
        "adapter_version": "1.0",
        "engine_version": "neutral engine 2",
    }));
    let ran = run_world(
        World::new()
            .writes(ms(100), reply)
            .writes(ms(200), sent(&request(1, Action::Capture))),
    );
    assert_eq!(
        ran.run.end,
        LentEnd::HandshakeFailed {
            reason: ExternalHandshakeFailure::ProtocolMismatch,
            exit_code: None,
        }
    );
    assert!(ran.asked().is_empty());
    assert!(ran.run.ready.is_none());
    assert_tree_ended(&ran);
}

// A program that closed its standard input takes no answer: the write of the capture's answer
// fails, and the step ends naming the write (`external_run_wait_failed`, stage `write`).
#[test]
fn p2_an_answer_the_program_does_not_take_ends_the_step() {
    let mut world = World::new()
        .writes(ms(100), ready())
        .writes(ms(200), sent(&request(1, Action::Capture)));
    world.input_closed_at = Some(ms(150));
    let ran = run_world(world);
    assert_eq!(
        ran.run.end,
        LentEnd::WaitFailed {
            stage: ExternalRunStage::Write,
            error: ProcessTreeSystemError::Io(std::io::ErrorKind::BrokenPipe),
        }
    );
    assert_tree_ended(&ran);
}

// Item 2: a `proxy` runner is refused on a handset before anything starts
// (`external_proxy_backend_unsupported`); on an emulator it is served, and a `lent` runner is
// served on either.
#[test]
fn p2_a_proxy_runner_on_a_handset_is_refused() {
    use actingcommand_runtime_config::DeviceAccess as Access;
    assert_eq!(
        proxy_backend_refusal(Access::Proxy, true),
        Some(ExternalStepAnswer::ProxyBackendUnsupported)
    );
    assert_eq!(proxy_backend_refusal(Access::Proxy, false), None);
    assert_eq!(proxy_backend_refusal(Access::Lent, true), None);
    assert_eq!(proxy_backend_refusal(Access::Lent, false), None);
}
