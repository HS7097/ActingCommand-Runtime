// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-ENTRY (0.12.119; the coordinator's ruling of 12-02 on the work order
// rd-1123/brief-479-ios-entry.md; contracts/display-adapter.md section 8; contracts/
// application-lifecycle.md). On a phone the screen behind a landscape application is its home
// screen, upright, and an application a `launch` or a `restart` has just started may take a moment
// to turn the screen to its own orientation: the arrival wait after the effect sees frames of the
// other orientation first, which the frame gate refuses (`display_map_unresolved`,
// `orientation_mismatch`, `display_map_build`). Required, as #402 HS-5d's display change: in the
// arrival wait after an application effect such a refusal ends the observation, not the wait, which
// counts it as a frame that did not confirm the step and goes on in the same window after the same
// pause; a window it spends ends the wait as before, with the wait's own code and limit and no
// cause of the frame gate's. After an input such a frame still ends the run with the gate's code.
//
// The kernel tells a turned frame only by its shape: here a 1x2 frame (no producer geometry, so
// its rotation is unknown, which the gate refuses as `orientation_mismatch`) against the 2x1
// package. The scripted runtime's clock moves only by the kernel's own waits (EXEC-I3), so the
// frames each observation takes and where the window ends are the same on every run.

use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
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
const AWAY: [u8; 3] = [0, 0, 255];
const DARK: [u8; 3] = [0, 0, 0];

const PAGE_NOT_CONFIRMED: &str = ExecutionKernelCode::PageConfirmationFailed.as_str();
const APPLICATION_UNCONFIRMED: &str =
    ExecutionKernelCode::ContainedTaskLinearApplicationUnconfirmed.as_str();
const MAP_UNRESOLVED: &str = "display_map_unresolved";

// A frame of the other orientation than the package's: the phone's upright home screen.
fn turned() -> ScriptedFrame {
    ScriptedFrame::rgb(1, 2, &[DARK, DARK])
}

// The application's home page.
fn home() -> ScriptedFrame {
    ScriptedFrame::rgb(2, 1, &[HOME, DARK])
}

// The application's page `away`, where an input step starts.
fn away() -> ScriptedFrame {
    ScriptedFrame::rgb(2, 1, &[AWAY, DARK])
}

// What the device shows after the effect or the input: `turned` frames of the other orientation,
// then the home page on every later frame.
fn turned_then_home(turned_frames: usize) -> Vec<ScriptedFrame> {
    let mut frames = vec![turned(); turned_frames];
    frames.push(home());
    frames
}

// The device of an application entry: nothing is captured before the effect, and `after` is what
// it shows from then on.
fn started(after: Vec<ScriptedFrame>) -> ScriptedRuntime {
    ScriptedRuntime::new(vec![vec![turned()], after]).with_application_effect()
}

// The device of an input step: its page `away`, and `after` once the input was sent.
fn pressed(after: Vec<ScriptedFrame>) -> ScriptedRuntime {
    ScriptedRuntime::new(vec![vec![away()], after])
}

// The recognition pack: the two pages by their left pixel, on one frame each.
fn pack() -> RecognitionPack {
    serde_json::from_value(json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": HOME},
            {"type": "color", "id": "page/away",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": AWAY}
        ]
    }))
    .expect("recognition pack")
}

fn page_set() -> PageSet {
    serde_json::from_value(json!({
        "schema_version": "0.3",
        "pages": [
            {"id": HOME_PAGE, "required": ["page/home"]},
            {"id": "neutral/away", "required": ["page/away"]}
        ]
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
        "package_id": "neutral.turned.arrival",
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

// A page graph's task of one operation, `operation`, entered on `entry_page`, to home.
fn graph_task(entry_page: &str, operation: Value) -> PreparedContainedTask {
    let task = prepared(
        control("navigable_route"),
        json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 2, "height": 1},
            "entry_page": entry_page,
            "target_page": "home",
            "operations": [operation]
        }),
    );
    for operation in &task.program.operations {
        operation
            .validate(&task.control, TaskOperationDefaults::default(), "0.9")
            .expect("an admitted operation");
    }
    task
}

// A step plan of one step, `operation`, entered on `entry_page`, to home.
fn linear_task(entry_page: &str, operation: Value) -> PreparedContainedTask {
    let task = prepared(
        control("linear_steps"),
        json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 2, "height": 1},
            "entry_page": entry_page,
            "target_page": "home",
            "max_steps": 1,
            "operations": [operation]
        }),
    );
    if let Err(error) = task.program.validate_linear(&task.control, &task.detector) {
        panic!("the fixture is no admitted linear task: {error}");
    }
    task
}

// The application entry (EXEC-3, R24): from any screen it restarts the application, to home.
fn restart() -> Value {
    json!({"id": "start", "from": "any", "to": "home", "application": {"action": "restart"}})
}

// An input step: a tap on `away`, to home (a page graph's not retried).
fn tap(graph: bool) -> Value {
    let mut operation = json!({
        "id": "go",
        "from": "away",
        "to": "home",
        "click": {"kind": "point", "x": 1, "y": 0},
        "unguarded_trusted_coordinate": true
    });
    if graph {
        operation["retryable"] = json!(false);
    }
    operation
}

fn arrived(
    case: &str,
    result: Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>,
    runtime: &ScriptedRuntime,
) {
    match result {
        Ok(outcome) => {
            assert_eq!(outcome.outcome, TaskOutcome::Success, "{case}");
            assert_eq!(outcome.final_page.as_deref(), Some(HOME_PAGE), "{case}");
        }
        Err(error) => panic!("{case}: expected the arrival on home, got {error:?}"),
    }
    assert_eq!(
        runtime.applications(),
        [ApplicationLifecycleAction::Restart],
        "{case}: one restart"
    );
    assert!(runtime.inputs().is_empty(), "{case}: no input");
}

fn failure(
    case: &str,
    result: Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>,
) -> ContainedTaskError {
    match result {
        Err(ContainedTaskRunError::Task(error)) => error,
        Err(other) => panic!("{case}: expected a task failure, got {other:?}"),
        Ok(outcome) => panic!("{case}: expected a task failure, the run ended {outcome:?}"),
    }
}

// Whether `outcome` names `code` among its causes, at any depth.
fn caused_by(outcome: &actingcommand_contract::outcome::Outcome, code: &str) -> bool {
    outcome
        .causes()
        .iter()
        .any(|link| link.outcome().code().as_str() == code || caused_by(link.outcome(), code))
}

// How many turned frames come after the start before the application's own: none, one, two and
// three.
const TURNED: [usize; 4] = [0, 1, 2, 3];

// A page graph's application entry, as a startup package or a ladder rung runs it: after however
// many turned frames, the wait goes on and arrives on home.
#[test]
fn turned_graph_arrival_goes_on_across_turned_frames() {
    for turned_frames in TURNED {
        let case = format!("{turned_frames} turned frames");
        let mut runtime = started(turned_then_home(turned_frames));
        let result = graph_task("any", restart()).run_host_package(&mut runtime);
        arrived(&case, result, &runtime);
    }
}

// A step plan's application entry: the same.
#[test]
fn turned_linear_arrival_goes_on_across_turned_frames() {
    for turned_frames in TURNED {
        let case = format!("{turned_frames} turned frames");
        let mut runtime = started(turned_then_home(turned_frames));
        let result = linear_task("any", restart()).run(&mut runtime);
        arrived(&case, result, &runtime);
    }
}

// Every frame after the start is turned: none confirms the step, and the wait ends where its
// window ends, with its own code and its 1 000 ms limit, the frame gate's code neither the code
// nor a cause.
#[test]
fn turned_a_window_of_turned_frames_ends_the_wait_with_its_own_code() {
    for (case, code) in [
        ("graph", PAGE_NOT_CONFIRMED),
        ("linear", APPLICATION_UNCONFIRMED),
    ] {
        let mut runtime = started(vec![turned()]);
        let result = if case == "graph" {
            graph_task("any", restart()).run_host_package(&mut runtime)
        } else {
            linear_task("any", restart()).run(&mut runtime)
        };
        let error = failure(case, result);
        assert_eq!(error.code().as_str(), code, "{case}: {error}");
        assert_eq!(
            error.timing().map(|timing| timing.limit_ms),
            Some(STEP_TIMEOUT_MS),
            "{case}: {error}"
        );
        assert!(
            !caused_by(&error.outcome(), MAP_UNRESOLVED),
            "{case}: no cause of the frame gate's: {error}"
        );
    }
}

// After an input the rule is as before: the wait after a tap that sees a turned frame ends the run
// at once with the frame gate's code and its `orientation_mismatch`.
#[test]
fn turned_a_turned_frame_after_an_input_still_ends_the_run() {
    for case in ["graph", "linear"] {
        let mut runtime = pressed(turned_then_home(1));
        let result = if case == "graph" {
            graph_task("away", tap(true)).run(&mut runtime)
        } else {
            linear_task("away", tap(false)).run(&mut runtime)
        };
        let error = failure(case, result);
        assert_eq!(error.code().as_str(), MAP_UNRESOLVED, "{case}: {error}");
        assert_eq!(
            error.outcome().value("display_problem"),
            Some(&json!("orientation_mismatch")),
            "{case}: {error}"
        );
        assert_eq!(runtime.inputs().len(), 1, "{case}: the one tap");
        assert!(runtime.applications().is_empty(), "{case}: no effect");
    }
}
