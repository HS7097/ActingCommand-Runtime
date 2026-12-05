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

use super::tests::scripted::{
    INJECTED_CAPTURE_FAILURE, NO_PICTURE, ScriptedFrame, ScriptedRuntime,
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
// of those captures made and followed by a pause.
#[test]
fn ios_black_the_arrival_goes_on_across_captures_that_see_no_picture() {
    for case in CASES {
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
            assert!(
                runtime.captures() > black,
                "{label}: each capture with no picture, then the home: {}",
                runtime.captures()
            );
            assert!(
                runtime.pauses().len() >= black,
                "{label}: a pause after each capture with no picture: {:?}",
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
