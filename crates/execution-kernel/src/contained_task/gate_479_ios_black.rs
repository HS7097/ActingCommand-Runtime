// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-BLACK (since 0.12.135; the coordinator's rulings of 12-05;
// contracts/device-binding.md, "The black picture"). An iOS handset's capture refuses a picture
// whose every byte is zero as no frame and keeps its session; a run that met one in the arrival
// wait after its startup package started the application failed at once. Required: in a wait for a
// page such a capture is a frame on which no awaited page passed, and the wait goes on in its own
// window after its own pause; a window of them ends the wait with its own code and limit (the
// runtime names the black picture as the run's cause, which the host's gate pins); any other
// capture failure ends the run as before.
//
// The scripted runtime answers a capture that sees no picture with `NO_PICTURE`, classified
// nonfatal and as a capture that saw no picture (`capture_saw_no_picture`); its injected capture
// failure stays unclassified. Its clock moves only by the kernel's own waits (EXEC-I3), so where a
// window ends is the same on every run.
//
// Fix round 1 (the coordinator's rulings 6 and 9 of 12-05): each wait for a page goes on across
// such captures with one pause after each, as many pauses more than the same run without them:
// the run's page wait before its first step, the confirmation after a tap (declared, and its
// settled reading), and the arrival after a start above; a step plan's retry decision that sees
// only such captures inputs nothing again. Only an observation's own first capture is so: a
// reading's agreement frame that sees no picture, after the frame its page wait or its
// confirmation took, ends the run with that capture's failure as before, the run reaching no
// `Finalizing` (`gate_405_cf2`'s countdown package and its agreement of three frames).

use super::readings::gate_405_cf2::{
    FRAMES, INTERVAL_MS, WIDTH, colour, countdown_mark, open_task, prepared as reading_task,
    timestamp_value,
};
use super::tests::scripted::{
    INJECTED_CAPTURE_FAILURE, NO_PICTURE, ScriptedEvent, ScriptedFrame, ScriptedRuntime,
};
use super::*;
use actingcommand_recognition_pack::RecognitionPack;
use serde_json::{Value, json};
use std::path::PathBuf;

const CAPTURE_INTERVAL_MS: u64 = 100;
// The arrival's window.
const STEP_TIMEOUT_MS: u64 = 1_000;
// A task timeout no case reaches.
const TASK_TIMEOUT_MS: u64 = 60_000;

const HOME_PAGE: &str = "neutral/home";
const HOME: [u8; 3] = [255, 0, 0];
const DARK: [u8; 3] = [0, 0, 0];

const PAGE_NOT_CONFIRMED: &str = ExecutionKernelCode::PageConfirmationFailed.as_str();
const APPLICATION_UNCONFIRMED: &str =
    ExecutionKernelCode::ContainedTaskLinearApplicationUnconfirmed.as_str();

// The application's home page.
fn home() -> ScriptedFrame {
    ScriptedFrame::rgb(2, 1, &[HOME, DARK])
}

// What the device shows after the application effect: `black` captures that see no picture, then
// the home page on every later frame.
fn black_then_home(black: usize) -> Vec<ScriptedFrame> {
    let mut frames = vec![ScriptedFrame::no_picture(); black];
    frames.push(home());
    frames
}

// The device of an application entry: nothing is captured before the effect, and `after` is what
// it shows from then on.
fn started(after: Vec<ScriptedFrame>) -> ScriptedRuntime {
    ScriptedRuntime::new(vec![vec![home()], after]).with_application_effect()
}

// The recognition pack: the home page by its left pixel, on one frame each.
fn pack() -> RecognitionPack {
    serde_json::from_value(json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": HOME}
        ]
    }))
    .expect("recognition pack")
}

fn page_set() -> PageSet {
    serde_json::from_value(json!({
        "schema_version": "0.3",
        "pages": [{"id": HOME_PAGE, "required": ["page/home"]}]
    }))
    .expect("page set")
}

fn prepared(control: Value, program: Value) -> PreparedContainedTask {
    let control: TaskControl = serde_json::from_value(control).expect("task control");
    let program: TaskProgram = serde_json::from_value(program).expect("task program");
    let evaluator =
        RecognitionEvaluator::new(PathBuf::new(), pack()).expect("recognition evaluator");
    let detector = PageDetector::new(page_set()).expect("page detector");
    detector
        .validate(&evaluator)
        .expect("page detector targets");
    PreparedContainedTask {
        control,
        program,
        evaluator,
        detector,
        entry_page: None,
        scheduling_outcome: None,
        post_admission_ocr: None,
        post_admission_fields: None,
        entry_count: 1,
        task_count: 1,
    }
}

fn control(mode: &str) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.black.arrival",
        "execution_mode": mode,
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 2, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": CAPTURE_INTERVAL_MS,
        "step_timeout_ms": STEP_TIMEOUT_MS,
        "timeout_ms": TASK_TIMEOUT_MS,
        "max_steps": 1
    })
}

// The application entry (EXEC-3, R24): from any screen it restarts the application, to home.
fn restart() -> Value {
    json!({"id": "start", "from": "any", "to": "home", "application": {"action": "restart"}})
}

// A page graph's application entry, as a startup package or a ladder rung runs it.
fn graph_task() -> PreparedContainedTask {
    let task = prepared(
        control("navigable_route"),
        json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 2, "height": 1},
            "entry_page": "any",
            "target_page": "home",
            "operations": [restart()]
        }),
    );
    for operation in &task.program.operations {
        operation
            .validate(&task.control, TaskOperationDefaults::default(), "0.9")
            .expect("an admitted operation");
    }
    task
}

// A step plan's application entry.
fn linear_task() -> PreparedContainedTask {
    let task = prepared(
        control("linear_steps"),
        json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 2, "height": 1},
            "entry_page": "any",
            "target_page": "home",
            "max_steps": 1,
            "operations": [restart()]
        }),
    );
    if let Err(error) = task.program.validate_linear(&task.control, &task.detector) {
        panic!("the fixture is no admitted linear task: {error}");
    }
    task
}

// `case`'s run: the page graph's run as a startup package runs it, or the step plan's.
fn run(
    case: &str,
    runtime: &mut ScriptedRuntime,
) -> Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>> {
    if case == "graph" {
        graph_task().run_host_package(runtime)
    } else {
        linear_task().run(runtime)
    }
}

const CASES: [&str; 2] = ["graph", "linear"];

// The ruling's first case: the arrival wait after the start goes on across zero to three captures
// that see no picture and arrives on home; the run succeeds with its one restart and no input, each
// of those captures made and followed by one pause: as many captures and as many pauses more than
// the same run without them (fix round 1, ruling 9: equal, not at least).
#[test]
fn ios_black_the_arrival_goes_on_across_captures_that_see_no_picture() {
    for case in CASES {
        let mut without: Option<(usize, usize)> = None;
        for black in [0, 1, 2, 3] {
            let label = format!("{case}, {black} captures with no picture");
            let mut runtime = started(black_then_home(black));
            match run(case, &mut runtime) {
                Ok(outcome) => {
                    assert_eq!(outcome.outcome, TaskOutcome::Success, "{label}");
                    assert_eq!(outcome.final_page.as_deref(), Some(HOME_PAGE), "{label}");
                }
                Err(error) => panic!("{label}: expected the arrival on home, got {error:?}"),
            }
            assert_eq!(
                runtime.applications(),
                [ApplicationLifecycleAction::Restart],
                "{label}: one restart"
            );
            assert!(runtime.inputs().is_empty(), "{label}: no input");
            let (captures, pauses) =
                *without.get_or_insert((runtime.captures(), runtime.pauses().len()));
            assert_eq!(
                runtime.captures(),
                captures + black,
                "{label}: each capture with no picture, then the home"
            );
            assert_eq!(
                runtime.pauses().len(),
                pauses + black,
                "{label}: one pause after each capture with no picture: {:?}",
                runtime.pauses()
            );
        }
    }
}

// The ruling's second case: every capture after the start sees no picture; none confirms the step,
// and the wait ends where its window ends, with its own code and its 1 000 ms limit, the capture's
// refusal neither the code nor the error.
#[test]
fn ios_black_a_window_of_captures_with_no_picture_ends_the_wait_with_its_own_code() {
    for (case, code) in [
        ("graph", PAGE_NOT_CONFIRMED),
        ("linear", APPLICATION_UNCONFIRMED),
    ] {
        let mut runtime = started(vec![ScriptedFrame::no_picture()]);
        let error = match run(case, &mut runtime) {
            Err(ContainedTaskRunError::Task(error)) => error,
            Err(other) => panic!("{case}: expected the wait's own failure, got {other:?}"),
            Ok(outcome) => panic!("{case}: expected the wait's own failure, got {outcome:?}"),
        };
        assert_eq!(error.code().as_str(), code, "{case}: {error}");
        assert_eq!(
            error.timing().map(|timing| timing.limit_ms),
            Some(STEP_TIMEOUT_MS),
            "{case}: {error}"
        );
        assert!(
            runtime.captures() > 1,
            "{case}: the wait captured again across its window"
        );
        assert!(runtime.inputs().is_empty(), "{case}: no input");
    }
}

// Workflow #522 C3: a calibration miss has the same bounded arrival treatment as
// a turned frame, not the general no-picture treatment of every wait.
#[test]
fn calibration_miss_only_the_application_arrival_may_try_another_frame() {
    for (case, code) in [
        ("graph", PAGE_NOT_CONFIRMED),
        ("linear", APPLICATION_UNCONFIRMED),
    ] {
        let mut runtime = started(vec![
            ScriptedFrame::uncalibrated(),
            ScriptedFrame::uncalibrated(),
            home(),
        ]);
        let outcome = run(case, &mut runtime).expect("arrival on third frame");
        assert_eq!(outcome.outcome, TaskOutcome::Success);
        assert_eq!(runtime.captures(), 3);
        assert!(runtime.inputs().is_empty());

        let mut runtime = started(vec![ScriptedFrame::uncalibrated()]);
        let Err(ContainedTaskRunError::Task(error)) = run(case, &mut runtime) else {
            panic!("an exhausted arrival must fail the step");
        };
        assert_eq!(error.code().as_str(), code);
        assert_eq!(error.timing().map(|t| t.limit_ms), Some(STEP_TIMEOUT_MS));
        assert!(runtime.inputs().is_empty());
    }
    let (result, runtime) = tap_run(vec![vec![ScriptedFrame::uncalibrated(), home()]], false);
    assert!(matches!(
        result,
        Err(ContainedTaskRunError::NonfatalOperation(_))
    ));
    assert_eq!(runtime.captures(), 1);
    assert!(runtime.inputs().is_empty());
}

// The ruling's third case: a capture failure of another cause between captures that see no picture
// ends the run at once with that failure, as before.
#[test]
fn ios_black_another_capture_failure_between_them_still_ends_the_run() {
    for case in CASES {
        let mut runtime = started(black_then_home(3)).with_failing_capture_from(3);
        match run(case, &mut runtime) {
            Err(ContainedTaskRunError::Boundary(error)) => {
                assert_eq!(error, INJECTED_CAPTURE_FAILURE, "{case}");
                assert_ne!(error, NO_PICTURE, "{case}");
            }
            Err(other) => panic!("{case}: expected the injected failure, got {other:?}"),
            Ok(outcome) => panic!("{case}: expected the injected failure, got {outcome:?}"),
        }
        assert_eq!(
            runtime.captures(),
            3,
            "{case}: no capture after the failure"
        );
    }
}

// ---- Fix round 1 (the coordinator's rulings 6 and 9 of 12-05).

const RESULT: [u8; 3] = [0, 255, 0];
// The tap's `post_delay_ms`, the limit of its settled reading.
const POST_DELAY_MS: u64 = 200;
// The settled path's `poll_ms`.
const POLL_MS: u64 = 50;
// The step plan's confirmation and its step timeout (the retry decision's wait); the package
// declares no capture interval, so a wait takes a frame every 50 ms: 13 frames in 600 ms, 21 in
// 1 000 ms, the first at once.
const CONFIRMATION_MS: u64 = 600;
const DECISION_MS: u64 = 1_000;
const ARRIVAL_FRAMES: usize = 13;
const DECISION_FRAMES: usize = 21;

type RunResult = Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>;

// A frame of the tap's packages whose left pixel is `left`.
fn shown(left: [u8; 3]) -> ScriptedFrame {
    ScriptedFrame::rgb(2, 1, &[left, DARK])
}

// `black` captures that see no picture, then `then` on every later frame.
fn black_then(black: usize, then: ScriptedFrame) -> Vec<ScriptedFrame> {
    let mut frames = vec![ScriptedFrame::no_picture(); black];
    frames.push(then);
    frames
}

// The tap's packages' recognition pack: `home` and `result` by their left pixel.
fn tap_pack() -> RecognitionPack {
    let colour = |id: &str, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    serde_json::from_value(json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [colour("page/home", HOME), colour("page/result", RESULT)]
    }))
    .expect("recognition pack")
}

fn tap_prepared(control: Value, program: Value) -> PreparedContainedTask {
    let control: TaskControl = serde_json::from_value(control).expect("task control");
    control.validate().expect("an admitted control");
    let program: TaskProgram = serde_json::from_value(program).expect("task program");
    let evaluator =
        RecognitionEvaluator::new(PathBuf::new(), tap_pack()).expect("recognition evaluator");
    let detector = PageDetector::new(
        serde_json::from_value(json!({"schema_version": "0.3", "pages": [
            {"id": "home", "required": ["page/home"]},
            {"id": "result", "required": ["page/result"]}
        ]}))
        .expect("page set"),
    )
    .expect("page detector");
    detector
        .validate(&evaluator)
        .expect("page detector targets");
    let scheduling_outcome = program.scheduling_outcome.clone();
    PreparedContainedTask {
        control,
        program,
        evaluator,
        detector,
        entry_page: None,
        scheduling_outcome,
        post_admission_ocr: None,
        post_admission_fields: None,
        entry_count: 1,
        task_count: 1,
    }
}

// The page-graph package of one trusted tap `open` from `home` to `result`, confirmed within
// 1 000 ms after its `post_delay_ms`. It names no entry page, so the run's first frame is its page
// wait's.
fn tap_task() -> PreparedContainedTask {
    let task = tap_prepared(
        json!({
            "schema_version": "Lab-1y.control.v2",
            "package_id": "neutral.black.tap",
            "execution_mode": "navigable_route",
            "game": "neutral",
            "server": "test",
            "resolution": {"width": 2, "height": 1},
            "entry_task_id": "task",
            "timeout_ms": TASK_TIMEOUT_MS
        }),
        json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 2, "height": 1},
            "target_page": "result",
            "operations": [{
                "id": "open", "from": "home",
                "click": {"kind": "point", "x": 1, "y": 0},
                "unguarded_trusted_coordinate": true,
                "post_delay_ms": POST_DELAY_MS,
                "expect_after": {"page_id": "result", "timeout_ms": 1_000}
            }]
        }),
    );
    for operation in &task.program.operations {
        operation
            .validate(&task.control, TaskOperationDefaults::default(), "0.9")
            .expect("an admitted operation");
    }
    task
}

// The step plan of the same tap from `home` to `result`, confirmed within 600 ms, which may be
// attempted twice, 100 ms apart; its step timeout (the retry decision's wait) is 1 000 ms.
fn retried_plan() -> PreparedContainedTask {
    let task = tap_prepared(
        json!({
            "schema_version": "Lab-1y.control.v2",
            "package_id": "neutral.black.plan",
            "execution_mode": "linear_steps",
            "game": "neutral",
            "server": "test",
            "resolution": {"width": 2, "height": 1},
            "entry_task_id": "task",
            "step_timeout_ms": DECISION_MS,
            "timeout_ms": TASK_TIMEOUT_MS,
            "max_steps": 1
        }),
        json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 2, "height": 1},
            "entry_page": "home",
            "target_page": "result",
            "max_steps": 1,
            "operations": [{
                "id": "open", "from": "home",
                "click": {"kind": "point", "x": 1, "y": 0},
                "unguarded_trusted_coordinate": true,
                "expect_after": {"page_id": "result", "timeout_ms": CONFIRMATION_MS},
                "retryable": true,
                "max_attempts": 2,
                "retry_interval_ms": 100
            }]
        }),
    );
    if let Err(error) = task.program.validate_linear(&task.control, &task.detector) {
        panic!("the fixture is no admitted step plan: {error}");
    }
    task
}

// The tap package's run on `screens` (`[0]` before the tap, `[1]` after it), with the settled path
// (`poll_ms` 50, one frame) handed at every step when `settled`.
fn tap_run(screens: Vec<Vec<ScriptedFrame>>, settled: bool) -> (RunResult, ScriptedRuntime) {
    let mut runtime = ScriptedRuntime::new(screens);
    if settled {
        runtime = runtime.with_settled_path(
            SettledPath::new(Duration::from_millis(POLL_MS), 1, 500),
            Duration::from_millis(60_000),
        );
    }
    let result = tap_task().run(&mut runtime);
    (result, runtime)
}

#[track_caller]
fn succeeded(label: &str, result: &RunResult) {
    assert!(
        matches!(result, Ok(outcome) if outcome.outcome == TaskOutcome::Success),
        "{label}: expected the run to succeed: {result:?}"
    );
}

// The pauses of the run, split at its inputs: `[n]` holds the pauses after the `n`-th input and
// before the next one.
fn pauses_by_input(runtime: &ScriptedRuntime) -> Vec<Vec<Duration>> {
    let mut segments = vec![Vec::new()];
    for event in runtime.events() {
        match event {
            ScriptedEvent::Input => segments.push(Vec::new()),
            ScriptedEvent::Paused(pause) => segments
                .last_mut()
                .expect("a segment of pauses")
                .push(*pause),
            ScriptedEvent::Recognized | ScriptedEvent::EffectIntent => {}
        }
    }
    segments
}

// `runtime`'s run against the same run without captures that see no picture (`without`): `black`
// captures more, each followed by one pause, in the stretch between inputs `segment`, every other
// stretch's pauses as they were, and its one tap.
#[track_caller]
fn assert_one_pause_each(
    label: &str,
    runtime: &ScriptedRuntime,
    without: &ScriptedRuntime,
    (segment, black): (usize, usize),
) {
    assert_eq!(runtime.inputs().len(), 1, "{label}: the one tap");
    assert_eq!(
        runtime.captures(),
        without.captures() + black,
        "{label}: each capture with no picture, then the page"
    );
    let (pauses, before) = (pauses_by_input(runtime), pauses_by_input(without));
    assert_eq!(pauses.len(), before.len(), "{label}");
    for (index, (pauses, before)) in pauses.iter().zip(&before).enumerate() {
        let more = if index == segment { black } else { 0 };
        assert_eq!(
            pauses.len(),
            before.len() + more,
            "{label}: stretch {index}: one pause after each capture with no picture: {pauses:?}"
        );
    }
}

// Ruling 9, the page wait: the run's first frame, its page wait's, sees no picture once or twice
// before `home`; the wait goes on, the tap follows on `home` and the run reaches `result`.
#[test]
fn ios_black_the_page_wait_goes_on_across_captures_that_see_no_picture() {
    let (result, without) = tap_run(vec![vec![shown(HOME)], vec![shown(RESULT)]], false);
    succeeded("no capture without a picture", &result);
    for black in [1, 2] {
        let label = format!("{black} captures with no picture before home");
        let (result, runtime) = tap_run(
            vec![black_then(black, shown(HOME)), vec![shown(RESULT)]],
            false,
        );
        succeeded(&label, &result);
        assert_one_pause_each(&label, &runtime, &without, (0, black));
    }
}

// Ruling 9, the wait after an input that starts no application: after the tap, its `post_delay_ms`
// and then one or two captures that see no picture before `result`; the confirmation goes on and
// the run reaches `result`. With the settled path handed, its settled reading does the same within
// its `post_delay_ms`.
#[test]
fn ios_black_the_confirmation_after_a_tap_goes_on_across_captures_that_see_no_picture() {
    for (mode, settled) in [("declared", false), ("settled", true)] {
        let (result, without) = tap_run(vec![vec![shown(HOME)], vec![shown(RESULT)]], settled);
        succeeded(mode, &result);
        for black in [1, 2] {
            let label = format!("{mode}, {black} captures with no picture after the tap");
            let (result, runtime) = tap_run(
                vec![vec![shown(HOME)], black_then(black, shown(RESULT))],
                settled,
            );
            succeeded(&label, &result);
            assert_one_pause_each(&label, &runtime, &without, (1, black));
        }
    }
}

// Ruling 9, the step plan's retry decision: after the tap the arrival sees a dark screen (no page)
// for its 600 ms, and from the retry decision on every capture sees no picture. The decision takes
// its 1 000 ms of such captures, sees neither page and inputs nothing again; the closing decision's
// first capture sees none either and ends it with nothing, so the run fails as the retry decision
// ended it (`page_confirmation_failed`, its 1 000 ms limit), after the one tap.
#[test]
fn ios_black_a_retry_decision_that_sees_no_picture_inputs_nothing_again() {
    let mut after_tap = vec![shown(DARK); ARRIVAL_FRAMES];
    after_tap.push(ScriptedFrame::no_picture());
    let mut runtime = ScriptedRuntime::new(vec![vec![shown(HOME)], after_tap]);
    let error = match retried_plan().run(&mut runtime) {
        Err(ContainedTaskRunError::Task(error)) => error,
        other => panic!("expected the retry decision's failure, got {other:?}"),
    };
    assert_eq!(error.code().as_str(), PAGE_NOT_CONFIRMED, "{error}");
    assert_eq!(
        error.timing().map(|timing| timing.limit_ms),
        Some(DECISION_MS),
        "{error}"
    );
    assert_eq!(runtime.inputs().len(), 1, "no input after the decision");
    assert_eq!(
        runtime.captures_after(1),
        ARRIVAL_FRAMES + DECISION_FRAMES + 1,
        "the arrival's frames, the decision's captures, the closing decision's first"
    );
}

// The countdown package's frame of `page`.
fn reading_frame(page: &str) -> ScriptedFrame {
    let mut pixels = vec![DARK; WIDTH as usize];
    pixels[0] = colour(page);
    ScriptedFrame::rgb(WIDTH, 1, &pixels)
}

// The countdown package of `gate_405_cf2` (the tap `open` from `home` to `terminal`, its page wait
// first), its mark on `page` with the agreement of three frames 1 000 ms apart.
fn agreeing_task(page: &str) -> PreparedContainedTask {
    let mut mark = countdown_mark(
        timestamp_value("clock_hms"),
        Some(json!({"frames": FRAMES, "interval_ms": INTERVAL_MS})),
    );
    mark["page_id"] = json!(page);
    reading_task(open_task(vec![mark]))
}

// Ruling 6: `result` is the run's end, the capture that saw no picture its failure as the runtime
// gave it (nonfatal, not changed into another kind), after `captures` captures and `inputs` inputs;
// the frame was handed to the readings once and the run reached no `Finalizing`.
#[track_caller]
fn assert_ended_by_the_agreement_frame(
    label: &str,
    result: RunResult,
    runtime: &ScriptedRuntime,
    (captures, inputs): (usize, usize),
) {
    match result {
        Err(ContainedTaskRunError::NonfatalOperation(error)) => {
            assert_eq!(error, NO_PICTURE, "{label}");
        }
        other => panic!("{label}: expected the agreement frame's failure, got {other:?}"),
    }
    assert_eq!(runtime.captures(), captures, "{label}: nothing after it");
    assert_eq!(runtime.inputs().len(), inputs, "{label}");
    let handed = runtime
        .traces()
        .iter()
        .filter(|trace| matches!(trace, ContainedTaskTrace::ResourceReadingFrame { .. }))
        .count();
    assert_eq!(handed, 1, "{label}: the handed-off frame alone");
    assert!(
        !runtime
            .traces()
            .iter()
            .any(|trace| matches!(trace, ContainedTaskTrace::Finalizing { .. })),
        "{label}: no Finalizing"
    );
}

// Ruling 6 in the page wait: the run's first frame shows `home`, whose mark the run reads; the
// agreement's next frame, 1 000 ms on, sees no picture. That capture is no frame of the page wait:
// the run ends with it, after two captures and no input.
#[test]
fn ios_black_an_agreement_frame_with_no_picture_ends_the_run_in_the_page_wait() {
    let mut runtime = ScriptedRuntime::new(vec![
        vec![
            reading_frame("home"),
            ScriptedFrame::no_picture(),
            reading_frame("home"),
        ],
        vec![reading_frame("terminal")],
    ]);
    let result = agreeing_task("home").run(&mut runtime);
    assert_ended_by_the_agreement_frame("the page wait", result, &runtime, (2, 0));
}

// Ruling 6 in the confirmation after a tap: the tap's first frame after it shows `terminal`, whose
// mark the run reads; the agreement's next frame sees no picture. The run ends with it, after three
// captures and the one tap.
#[test]
fn ios_black_an_agreement_frame_with_no_picture_ends_the_run_after_a_tap() {
    let mut runtime = ScriptedRuntime::new(vec![
        vec![reading_frame("home")],
        vec![
            reading_frame("terminal"),
            ScriptedFrame::no_picture(),
            reading_frame("terminal"),
        ],
    ]);
    let result = agreeing_task("terminal").run(&mut runtime);
    assert_ended_by_the_agreement_frame("the confirmation", result, &runtime, (3, 1));
}
