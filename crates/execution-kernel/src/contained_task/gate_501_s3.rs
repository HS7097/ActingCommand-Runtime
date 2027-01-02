// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 S3 (contracts/linear-steps.md, "External steps"; contracts/component-interfaces.md,
// the `package` row 47; the coordinator's rulings E1 to E5, K1 to K4 and its table of codes, and
// its notes in the work order): a `linear_steps` operation's effect may be
// `"external": {"runner", "args", "max_ms"}`, a runner the machine's configuration names, whose
// one process the runtime runs on the instance. A run of a package with one asks the runtime, after
// `RunStarted` and before any capture, input or effect intent, whether the configuration names
// each runner (`external_runner_unknown` where it does not). The step's page passes on its frame,
// it starts, and the runtime answers how the process ended: a process that exited by itself is
// followed by the effect completion, and then an exit with 0 goes on to the step's arrival (its
// own code, `contained_task_linear_external_unconfirmed`, where the destination does not come) and
// another exit code fails the step naming the runner and the code; every end without such an exit
// fails it with its own code and no effect completion. Admission holds K2 and K3, each refusal its
// own `reason`; a page graph refuses the step; a package with one needs `package` 47. Fix round 1
// (the coordinator's ruling): a package with one is no prerequisite, return-home or entry recovery
// package (`contained_task_prerequisite_incompatible`, `reason=external_step`). Fix round 2 (the
// coordinator's ruling after the independent review): nor is it a startup package or ladder rung,
// nor a recognition maintenance package (`reason=external_step`, the reader problem
// `external_step`); an external step runs only in the run's own package.
//
// Every expected value comes from those lines and the package values below, never from the code.
// The packages are synthetic `neutral` packages admitted by the kernel's whole admission
// (`PreparedContainedTask::load`, the declaration gate included). A frame is 1 x 1, its pixel
// naming the page (home, list, done, end). The path taps from home into the list (`open`), runs
// the runner `stage_runner` from the list to done (`run`) and taps from done to the end (`close`).
// The runs play scripted frames on the kernel's scripted clock (EXEC-I4): the device shows
// `screens[n]` after `n` effects, an external step it was asked to run counting as one, and
// answers each external step as the test scripts it.

use super::tests::admission_deadline;
use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::*;
use crate::codes::{ExternalHandshakeFailure, ExternalRunStage};
use actingcommand_contract::outcome::FileState;
use actingcommand_contract::{
    BundleIndex, BundleIndexVersion, BundleMaintenance, BundlePack, MaintenanceUse, ReaderProblem,
    package_edge_holds,
};
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const LINEAR_INVALID: &str = ExecutionKernelCode::ContainedTaskLinearInvalid.as_str();
const OPERATION_INVALID: &str = ExecutionKernelCode::ContainedTaskOperationInvalid.as_str();
const EXTERNAL_UNSUPPORTED: &str =
    ExecutionKernelCode::ContainedTaskLinearExternalUnsupported.as_str();
const EXTERNAL_UNCONFIRMED: &str =
    ExecutionKernelCode::ContainedTaskLinearExternalUnconfirmed.as_str();
const RUNNER_UNKNOWN: &str = SharedCode::ExternalRunnerUnknown.as_str();
const SPAWN_FAILED: &str = ExecutionKernelCode::ExternalRunSpawnFailed.as_str();
const HANDSHAKE_FAILED: &str = ExecutionKernelCode::ExternalRunHandshakeFailed.as_str();
const TIMED_OUT: &str = ExecutionKernelCode::ExternalRunTimedOut.as_str();
const EXIT_NONZERO: &str = ExecutionKernelCode::ExternalRunExitNonzero.as_str();
const PREREQUISITE_INCOMPATIBLE: &str = SharedCode::ContainedTaskPrerequisiteIncompatible.as_str();
const ENTRY_RECOVERY_INCOMPATIBLE: &str =
    SharedCode::ContainedTaskHomeRecoveryPackageIncompatible.as_str();

const STEP_MS: u64 = 5_000;
const ARRIVAL_MS: u64 = 1_000;
const TASK_MS: u64 = 120_000;
// The external step's limit.
const MAX_MS: u64 = 30_000;
// The runner the package names and the device's configuration names.
const RUNNER: &str = "stage_runner";
// The base path's package id, and the id of a dependent package it would run before as a layer.
const LAYER: &str = "neutral.linear.external";
const DEPENDENT: &str = "neutral.linear.dependent";
// The package's one variable, which an argument names.
const VARIABLE: &str = "stage";
// The detector pages.
const LIST_PAGE: &str = "neutral/list";
const DONE_PAGE: &str = "neutral/done";
const END_PAGE: &str = "neutral/end";
const UNRECOGNIZED: &str = "<unrecognized>";
// The detail every end of `run` names: its operation and its runner.
const RUN_DETAIL: &str = "operation=run runner=stage_runner";
// The `package` revision a package with an external step needs (contracts/component-interfaces.md,
// the `package` row 47).
const EXTERNAL_REVISION: u64 = 47;
// The declaration this build copies into its manifests.
const OWN_DECLARATION: &str =
    include_str!("../../../../distribution/windows/component-interfaces.json");

const HOME: [u8; 3] = [255, 0, 255];
const LIST: [u8; 3] = [255, 0, 0];
const DONE: [u8; 3] = [255, 255, 0];
const END: [u8; 3] = [0, 0, 255];

type RunResult = Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>;

// A screen of the page `page`.
fn screen(page: [u8; 3]) -> ScriptedFrame {
    ScriptedFrame::rgb(1, 1, &[page])
}

// The base path's screens: home, the list, done, then the end.
fn path_screens() -> Vec<Vec<ScriptedFrame>> {
    [HOME, LIST, DONE, END]
        .into_iter()
        .map(|page| vec![screen(page)])
        .collect()
}

// The linear control of a path of `max_steps` operations, with the variable `stage`.
fn control(max_steps: usize) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": LAYER,
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 1, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 50,
        "step_timeout_ms": STEP_MS,
        "timeout_ms": TASK_MS,
        "max_steps": max_steps,
        "variables": [{"name": VARIABLE, "type": "choice", "title": {"en": "Stage"},
                       "options": [{"value": "stage_a", "title": {"en": "A"}},
                                   {"value": "stage_b", "title": {"en": "B"}}],
                       "default": "stage_a"},
                      // Workflow #501 S4: a switch, which no argument takes.
                      {"name": "fast", "type": "switch", "title": {"en": "Fast"},
                       "default": false}]
    })
}

// A trusted tap `id` from `from` to `to`, expected within the arrival budget.
fn tap(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "from": from, "to": to,
           "click": {"kind": "point", "x": 0, "y": 0},
           "unguarded_trusted_coordinate": true,
           "expect_after": {"page_id": to, "timeout_ms": ARRIVAL_MS}})
}

// The arguments the package writes: every placeholder of the closed set, then two literals.
fn written_arguments() -> Value {
    json!([
        "{adb_path}",
        "{device_address}",
        "{work_dir}",
        "{var:stage}",
        "--mode",
        "fast"
    ])
}

// The same arguments as admission reads them.
fn read_arguments() -> Vec<ExternalArgument> {
    vec![
        ExternalArgument::AdbPath,
        ExternalArgument::DeviceAddress,
        ExternalArgument::WorkDir,
        ExternalArgument::Variable(VARIABLE.to_owned()),
        ExternalArgument::Literal("--mode".to_owned()),
        ExternalArgument::Literal("fast".to_owned()),
    ]
}

// The external step `run` from `from` to `to` with the arguments `args`: the runner `stage_runner`
// for at most `MAX_MS`, its destination expected within the arrival budget.
fn external_with(from: &str, to: &str, args: Value) -> Value {
    json!({"id": "run", "from": from, "to": to,
           "external": {"runner": RUNNER, "args": args, "max_ms": MAX_MS},
           "expect_after": {"page_id": to, "timeout_ms": ARRIVAL_MS}})
}

// The external step `run` from the list to done, with the written arguments.
fn external_step() -> Value {
    external_with("list", "done", written_arguments())
}

// A task from `entry` to `target` over `operations`.
fn task(entry: &str, target: &str, operations: Vec<Value>) -> Value {
    let max_steps = operations.len();
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": 1, "height": 1},
        "entry_page": entry,
        "target_page": target,
        "max_steps": max_steps,
        "operations": operations
    })
}

// The base path: `open` from home into the list, `run`, then `close` from done to the end.
fn path_task(run: Value) -> Value {
    task(
        "home",
        "end",
        vec![
            tap("open", "home", "list"),
            run,
            tap("close", "done", "end"),
        ],
    )
}

// The page set: home, list, done and end told by the pixel.
fn pages() -> Value {
    let pages = ["home", "list", "done", "end"].map(|page| {
        json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
               "optional": [], "forbidden": []})
    });
    json!({"schema_version": "0.3", "pages": pages})
}

// The recognition pack: the pages' colours on the pixel.
fn pack() -> Value {
    let colour = |id: &str, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 1, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/home", HOME),
            colour("page/list", LIST),
            colour("page/done", DONE),
            colour("page/end", END)
        ]
    })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

// The package of `task` under `control`.
fn package(control: &Value, task: &Value) -> Vec<u8> {
    package_of(control, task, &pack())
}

// The package of `task` under `control`, with the recognition pack `pack`.
fn package_of(control: &Value, task: &Value, pack: &Value) -> Vec<u8> {
    let entries = [
        ("control.json", bytes(control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(task)),
        ("resources/recognition/neutral.test.pack.json", bytes(pack)),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages()),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

// The package of `task` under `control` as contained task admission prepares it, or its refusal.
fn load_with(control: &Value, task: &Value) -> Result<PreparedContainedTask, ContainedTaskError> {
    PreparedContainedTask::load("neutral.instance", &package(control, task))
}

// The package of `task` under a linear control of as many steps as it has operations.
fn load(task: &Value) -> Result<PreparedContainedTask, ContainedTaskError> {
    let steps = task["operations"].as_array().map_or(0, Vec::len);
    load_with(&control(steps), task)
}

fn admitted(case: &str, task: &Value) -> PreparedContainedTask {
    load(task).unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// The detail of linear admission's refusal of `task`.
fn refusal(case: &str, task: &Value) -> String {
    let error = load(task)
        .err()
        .unwrap_or_else(|| panic!("{case}: admitted"));
    assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
    error.detail().unwrap_or_default().to_owned()
}

// The device of the base path, whose configuration names the runner and which answers the
// external steps with `answers`.
fn device(answers: Vec<ExternalStepAnswer>) -> ScriptedRuntime {
    ScriptedRuntime::new(path_screens())
        .with_external_runners(&[RUNNER])
        .with_external_answers(answers)
}

fn run(task: &PreparedContainedTask, mut device: ScriptedRuntime) -> (RunResult, ScriptedRuntime) {
    let result = task.run(&mut device);
    (result, device)
}

fn failed(case: &str, result: RunResult) -> ContainedTaskError {
    match result {
        Err(ContainedTaskRunError::Task(error)) => error,
        Err(other) => panic!("{case}: expected a task failure, got {other:?}"),
        Ok(outcome) => panic!("{case}: expected a task failure, the run ended {outcome:?}"),
    }
}

fn value(error: &ContainedTaskError, key: &str) -> Value {
    error.outcome().value(key).cloned().unwrap_or(Value::Null)
}

// The run's normal end on `page` after `executed_steps`, with no key of the kernel's.
fn completed(page: &str, executed_steps: u32) -> ContainedTaskOutcome {
    ContainedTaskOutcome {
        outcome: TaskOutcome::Success,
        final_page: Some(page.to_owned()),
        executed_steps,
        selected_scheduling_outcome: None,
        designated_effect_caps: Vec::new(),
    }
}

// Each `StepFinished`: its step index, its operation and its page.
fn finished(device: &ScriptedRuntime) -> Vec<(u32, &str, &str)> {
    device
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::StepFinished {
                step_index,
                operation_label,
                page_label,
                ..
            } => Some((*step_index, operation_label.as_str(), page_label.as_str())),
            _ => None,
        })
        .collect()
}

// The operation of each effect intent, in order.
fn intents(device: &ScriptedRuntime) -> Vec<&str> {
    device
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::EffectIntent {
                operation_label, ..
            } => Some(operation_label.as_str()),
            _ => None,
        })
        .collect()
}

// The records of `run`'s step, in order: its start, an effect intent, its effect completion and
// its end.
fn run_records(device: &ScriptedRuntime) -> Vec<&'static str> {
    device
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::StepStarted {
                operation_label, ..
            } if operation_label == "run" => Some("started"),
            ContainedTaskTrace::EffectIntent {
                operation_label, ..
            } if operation_label == "run" => Some("intent"),
            ContainedTaskTrace::EffectCompleted {
                operation_label, ..
            } if operation_label == "run" => Some("completed"),
            ContainedTaskTrace::StepFinished {
                operation_label, ..
            } if operation_label == "run" => Some("finished"),
            _ => None,
        })
        .collect()
}

fn timing(error: &ContainedTaskError) -> Option<(TaskTimingScope, TaskTimingStage, u64)> {
    error
        .timing()
        .map(|failure| (failure.scope, failure.stage, failure.limit_ms))
}

// What the base path asks the device to run at `run`.
fn run_request() -> ExternalStepRequest {
    ExternalStepRequest {
        operation_label: "run".to_owned(),
        runner: RUNNER.to_owned(),
        arguments: read_arguments(),
        max: Duration::from_millis(MAX_MS),
    }
}

// The base path in the source layout, the content table of a pack directory, an installed pack
// and a recorded package: the control declaration, the resource list and the one task, whose
// recognition the source parser derives from the task's colour probes and page rules.
fn source_entries() -> BTreeMap<String, Vec<u8>> {
    let probe = |id: &str, expected: [u8; 3]| {
        json!({"id": id,
               "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
               "expected": expected})
    };
    let mut task = path_task(external_step());
    task["locale"] = json!("en-US");
    task["goal"] = json!("S3 fixture");
    task["defaults"] = json!({"template_threshold": 0.9, "color_max_distance": 0.0});
    task["color_probes"] = json!([
        probe("page_home", HOME),
        probe("page_list", LIST),
        probe("page_done", DONE),
        probe("page_end", END)
    ]);
    task["page_rules"] = json!({
        "home": {"required": ["page_home"]},
        "list": {"required": ["page_list"]},
        "done": {"required": ["page_done"]},
        "end": {"required": ["page_end"]}
    });
    [
        ("control.json", control(3)),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ]
    .into_iter()
    .map(|(path, value)| (path.to_owned(), bytes(&value)))
    .collect()
}

// A device whose runner exited with `answer`: the run fails with the step's own code, its detail
// naming the operation and the runner, its values the step and the runner; the step started, no
// effect intent was written, the device was asked once and no step after `run` started. The effect
// completion is written only where `completes` (a process that exited by itself). The run's
// failure, for the caller's code.
fn assert_step_failed(
    case: &str,
    answer: ExternalStepAnswer,
    completes: bool,
) -> ContainedTaskError {
    let prepared = admitted(case, &path_task(external_step()));
    let (result, device) = run(&prepared, device(vec![answer]));
    let error = failed(case, result);
    assert_eq!(value(&error, "pack_operation_id"), json!("run"), "{case}");
    assert_eq!(value(&error, "external_runner"), json!(RUNNER), "{case}");
    assert_eq!(device.external_requests(), [run_request()], "{case}");
    let records: &[&str] = if completes {
        &["started", "completed"]
    } else {
        &["started"]
    };
    assert_eq!(run_records(&device), records, "{case}");
    assert_eq!(finished(&device), [(0, "open", LIST_PAGE)], "{case}");
    assert_eq!(intents(&device), ["open"], "{case}");
    error
}

// E4: the runner's process exits by itself with 0: the step's effect completion is written, done
// comes and `close` taps on it, so the run is Completed on the end after three steps. The device
// was asked once whether its configuration names the runner, then once to run the step, with the
// step's id, the runner, the arguments in their order (each placeholder of the closed set, then the
// literals) and its limit. The step wrote no effect intent and the device took no input of it:
// `run`'s records are its start, its effect completion and its end on done. The same path in the
// source layout (a pack directory, an installed pack, a recorded package), loaded by the product's
// entry, is admitted and run the same way.
#[test]
fn s3_an_exit_with_0_whose_destination_passes_goes_on_to_the_next_step() {
    let prepared = admitted("an external step", &path_task(external_step()));
    let source = PreparedContainedTask::load_content_entries(
        "neutral.instance",
        source_entries(),
        None,
        admission_deadline(),
    )
    .unwrap_or_else(|error| panic!("the source package: refused: {error}"));

    for (case, prepared) in [("the zip", prepared), ("the source layout", source)] {
        let (result, device) = run(
            &prepared,
            device(vec![ExternalStepAnswer::Exited { exit_code: 0 }]),
        );
        let outcome =
            result.unwrap_or_else(|error| panic!("{case}: expected a normal end, got {error:?}"));

        assert_eq!(outcome, completed(END_PAGE, 3), "{case}");
        assert_eq!(
            finished(&device),
            [
                (0, "open", LIST_PAGE),
                (1, "run", DONE_PAGE),
                (2, "close", END_PAGE)
            ],
            "{case}"
        );
        assert_eq!(device.external_runner_asks(), [RUNNER], "{case}");
        assert_eq!(device.external_requests(), [run_request()], "{case}");
        assert_eq!(
            run_records(&device),
            ["started", "completed", "finished"],
            "{case}"
        );
        assert_eq!(intents(&device), ["open", "close"], "{case}");
        assert_eq!(device.inputs().len(), 2, "{case}: {:?}", device.inputs());
    }
}

// E4: the process exits by itself with 0 and the list stays: the effect completion is written, the
// arrival on done runs out and the run fails with the step's own code,
// `contained_task_linear_external_unconfirmed`, detail `operation=run runner=stage_runner
// attempts=1 transition=none intermediate_seen=false`, the postcondition timing of the arrival
// budget, its values naming the step and the runner; `run`'s `StepFinished` names no page, and
// `close` never starts.
#[test]
fn s3_an_exit_with_0_whose_destination_does_not_pass_ends_with_its_own_code() {
    let prepared = admitted("an external step", &path_task(external_step()));
    let (result, device) = run(
        &prepared,
        ScriptedRuntime::new(vec![vec![screen(HOME)], vec![screen(LIST)]])
            .with_external_runners(&[RUNNER])
            .with_external_answers(vec![ExternalStepAnswer::Exited { exit_code: 0 }]),
    );
    let error = failed("the list stays", result);

    assert_eq!(error.code().as_str(), EXTERNAL_UNCONFIRMED, "{error}");
    assert_eq!(
        error.detail(),
        Some(
            "operation=run runner=stage_runner attempts=1 transition=none intermediate_seen=false"
        ),
        "{error}"
    );
    assert_eq!(
        timing(&error),
        Some((
            TaskTimingScope::Postcondition,
            TaskTimingStage::Postcondition,
            ARRIVAL_MS
        )),
        "{error}"
    );
    assert_eq!(value(&error, "pack_operation_id"), json!("run"));
    assert_eq!(value(&error, "external_runner"), json!(RUNNER));
    assert_eq!(
        run_records(&device),
        ["started", "completed", "finished"],
        "{:?}",
        device.traces()
    );
    assert_eq!(
        finished(&device),
        [(0, "open", LIST_PAGE), (1, "run", UNRECOGNIZED)]
    );
    assert_eq!(device.inputs().len(), 1, "{:?}", device.inputs());
}

// E4: the process exits by itself with 2, and in another run with 3. Each run writes the step's
// effect completion and then fails with `external_run_exit_nonzero`, its detail naming the
// operation, the runner and the exit code (`operation=run runner=stage_runner exit_code=<code>`),
// the fragments a failure identity keeps, and its values the code too; no step after `run`
// starts. The two exit codes give two different details, so two different failure identities.
#[test]
fn s3_an_exit_with_another_code_fails_the_step_naming_the_runner_and_the_code() {
    let mut details = Vec::new();
    for exit_code in [2, 3] {
        let case = format!("exit code {exit_code}");
        let error = assert_step_failed(&case, ExternalStepAnswer::Exited { exit_code }, true);
        assert_eq!(error.code().as_str(), EXIT_NONZERO, "{case}: {error}");
        let detail = format!("{RUN_DETAIL} exit_code={exit_code}");
        assert_eq!(error.detail(), Some(detail.as_str()), "{case}");
        assert_eq!(value(&error, "exit_code"), json!(exit_code), "{case}");
        details.push(detail);
    }
    assert_ne!(details[0], details[1]);
}

// The process does not exit by itself within the step's limit: the run fails with
// `external_run_timed_out`, its values naming the limit (`timeout_ms`), and no effect completion.
#[test]
fn s3_a_process_that_runs_to_its_limit_ends_the_run_with_no_completion() {
    let error = assert_step_failed("the limit", ExternalStepAnswer::TimedOut, false);
    assert_eq!(error.code().as_str(), TIMED_OUT, "{error}");
    assert_eq!(error.detail(), Some(RUN_DETAIL), "{error}");
    assert_eq!(value(&error, "timeout_ms"), json!(MAX_MS));
}

// The process cannot be started: the run fails with `external_run_spawn_failed` and no effect
// completion. Workflow #501 S4 fix round 1: its values name where the start stopped and the
// system's error, its detail stays the step's and the runner's.
#[test]
fn s3_a_process_that_does_not_start_ends_the_run_with_no_completion() {
    let error = assert_step_failed(
        "no start",
        ExternalStepAnswer::SpawnFailed {
            stage: ExternalRunStage::Create,
            os_error: Some(193),
        },
        false,
    );
    assert_eq!(error.code().as_str(), SPAWN_FAILED, "{error}");
    assert_eq!(error.detail(), Some(RUN_DETAIL), "{error}");
    assert_eq!(value(&error, "external_run_stage"), json!("create"));
    assert_eq!(value(&error, "os_error"), json!(193));
}

// The process starts and does not answer the runtime's handshake as its rule says: the run fails
// with `external_run_handshake_failed` and no effect completion. Workflow #501 S4 fix round 1: its
// values name how the handshake failed and, for a process that exited first, its exit code.
#[test]
fn s3_a_process_that_fails_its_handshake_ends_the_run_with_no_completion() {
    let error = assert_step_failed(
        "no handshake",
        ExternalStepAnswer::HandshakeFailed {
            reason: ExternalHandshakeFailure::Exited,
            exit_code: Some(4),
        },
        false,
    );
    assert_eq!(error.code().as_str(), HANDSHAKE_FAILED, "{error}");
    assert_eq!(error.detail(), Some(RUN_DETAIL), "{error}");
    assert_eq!(value(&error, "external_handshake_failure"), json!("exited"));
    assert_eq!(value(&error, "exit_code"), json!(4));
}

// The runtime runs no external step (the default answer, given after the device's scripted list):
// the run fails with `contained_task_linear_external_unsupported` and no effect completion.
#[test]
fn s3_a_runtime_that_runs_no_external_step_ends_the_run_with_no_completion() {
    let error = assert_step_failed("unsupported", ExternalStepAnswer::Unsupported, false);
    assert_eq!(error.code().as_str(), EXTERNAL_UNSUPPORTED, "{error}");
    assert_eq!(error.detail(), Some(RUN_DETAIL), "{error}");
}

// K4: a device whose configuration names no runner refuses the run after `RunStarted` and before
// any capture, input or effect intent, with `external_runner_unknown` naming the step and the
// runner; it was asked once, for `stage_runner`, and was never asked to run anything. The offline
// simulation, which names no runner, refuses the package the same way before its first decision.
#[test]
fn s3_a_runner_the_configuration_does_not_name_refuses_the_run_before_any_capture() {
    let prepared = admitted("an external step", &path_task(external_step()));
    let (result, device) = run(&prepared, ScriptedRuntime::new(path_screens()));
    let error = failed("no runner", result);

    assert_eq!(error.code().as_str(), RUNNER_UNKNOWN, "{error}");
    assert_eq!(error.detail(), Some(RUN_DETAIL), "{error}");
    assert_eq!(value(&error, "pack_operation_id"), json!("run"));
    assert_eq!(value(&error, "external_runner"), json!(RUNNER));
    assert_eq!(device.external_runner_asks(), [RUNNER]);
    assert!(device.external_requests().is_empty());
    assert_eq!(device.captures(), 0);
    assert!(device.inputs().is_empty(), "{:?}", device.inputs());
    assert!(device.traces().contains(&ContainedTaskTrace::RunStarted));
    assert!(
        !device.traces().iter().any(|trace| matches!(
            trace,
            ContainedTaskTrace::CaptureCompleted { .. }
                | ContainedTaskTrace::StepStarted { .. }
                | ContainedTaskTrace::EffectIntent { .. }
                | ContainedTaskTrace::EffectCompleted { .. }
        )),
        "{:?}",
        device.traces()
    );

    let frame = Frame::from_pixels(
        1,
        1,
        HOME.to_vec(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame");
    let simulated = crate::simulate_contained_task(&prepared, vec![frame])
        .expect("the dry run simulates the frame");
    match &simulated.decision {
        crate::OfflineDecision::Refused { code, detail } => {
            assert_eq!(code.as_str(), RUNNER_UNKNOWN);
            assert_eq!(detail.as_deref(), Some(RUN_DETAIL));
        }
        other => panic!("expected the offline refusal, got {other:?}"),
    }
}

// K3, through the package's whole admission: each rule refuses with its own `reason`, naming `run`:
// a first step from any screen (`any_requires_application`), a retry (`external_retry`), an
// optional step (`external_optional`), an intermediate state (`external_transition`), a step of a
// loop's body (`loop_member`) or of an `again` block (`again_member`), a limit of 0, above 1800000
// or not below the task timeout (`external_max_ms`), a runner outside the configuration's form
// (`external_runner`: a capital, nothing, 33 bytes, a hyphen) and a click beside the step
// (`operation_effect`).
#[test]
fn s3_admission_refuses_each_rule_of_the_external_step() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut run = external_step();
        change(&mut run);
        path_task(run)
    };
    let from_any = task(
        "any",
        "end",
        vec![
            external_with("any", "done", written_arguments()),
            tap("close", "done", "end"),
        ],
    );
    let mut looped = task(
        "home",
        "end",
        vec![
            tap("open", "home", "list"),
            external_step(),
            tap("back", "done", "list"),
            tap("close", "list", "end"),
        ],
    );
    looped["loop"] = json!({"first": "run", "last": "back", "rounds": {"at_most": 3},
                            "round_ms": 10_000, "continue": {"present": "page/list"}});
    let mut again = path_task(external_step());
    again["again"] = json!({"first": "run", "last": "run", "at_most": 2, "settle_ms": 0});
    let cases = [
        ("from any screen", from_any, "any_requires_application"),
        (
            "a retry",
            with(&|run: &mut Value| {
                run["retryable"] = json!(true);
                run["max_attempts"] = json!(2);
                run["retry_interval_ms"] = json!(10);
            }),
            "external_retry",
        ),
        (
            "optional",
            with(&|run: &mut Value| run["optional"] = json!({"settle_ms": 100})),
            "external_optional",
        ),
        (
            "an intermediate state",
            with(&|run: &mut Value| {
                run["transition"] = json!({"kind": "window", "min_ms": 0, "max_ms": 100});
            }),
            "external_transition",
        ),
        ("a loop's body", looped, "loop_member"),
        ("an again block", again, "again_member"),
        (
            "a limit of 0",
            with(&|run: &mut Value| run["external"]["max_ms"] = json!(0)),
            "external_max_ms",
        ),
        (
            "a limit above 1800000",
            with(&|run: &mut Value| run["external"]["max_ms"] = json!(1_800_001)),
            "external_max_ms",
        ),
        (
            "a limit of the task timeout",
            with(&|run: &mut Value| run["external"]["max_ms"] = json!(TASK_MS)),
            "external_max_ms",
        ),
        (
            "a capital in the runner",
            with(&|run: &mut Value| run["external"]["runner"] = json!("Stage_runner")),
            "external_runner",
        ),
        (
            "no runner",
            with(&|run: &mut Value| run["external"]["runner"] = json!("")),
            "external_runner",
        ),
        (
            "a runner of 33 bytes",
            with(&|run: &mut Value| run["external"]["runner"] = json!("r".repeat(33))),
            "external_runner",
        ),
        (
            "a hyphen in the runner",
            with(&|run: &mut Value| run["external"]["runner"] = json!("stage-runner")),
            "external_runner",
        ),
        (
            "a click beside it",
            with(&|run: &mut Value| {
                run["click"] = json!({"kind": "point", "x": 0, "y": 0});
                run["unguarded_trusted_coordinate"] = json!(true);
            }),
            "operation_effect",
        ),
    ];
    for (case, refused, reason) in cases {
        assert_eq!(
            refusal(case, &refused),
            format!("reason={reason} operation=run"),
            "{case}"
        );
    }
    // A limit of 1 and a runner of 32 bytes are within the rules.
    admitted(
        "a limit of 1",
        &with(&|run: &mut Value| run["external"]["max_ms"] = json!(1)),
    );
    admitted(
        "a runner of 32 bytes",
        &with(&|run: &mut Value| run["external"]["runner"] = json!("r".repeat(32))),
    );
}

// K2: every placeholder of the closed set, literals and an empty literal are admitted; a
// placeholder outside the set (`{adb}`, a capital, a part of a literal) is `external_argument`, a
// variable the package does not declare `external_variable`, a file of the package
// `external_pack_file` (not built in this build), and `://` anywhere `external_url`.
#[test]
fn s3_arguments_take_the_closed_set_and_refuse_any_other_and_a_url() {
    admitted(
        "the closed set",
        &path_task(external_with(
            "list",
            "done",
            json!([
                "{adb_path}",
                "{device_address}",
                "{work_dir}",
                "{var:stage}",
                "-x",
                ""
            ]),
        )),
    );
    admitted(
        "no arguments",
        &path_task(external_with("list", "done", json!([]))),
    );
    for (argument, reason) in [
        ("{adb}", "external_argument"),
        ("{ADB_PATH}", "external_argument"),
        ("--serial={device_address}", "external_argument"),
        ("{var:nobody}", "external_variable"),
        // Workflow #501 S4: a switch's value has no one text an argument carries.
        ("{var:fast}", "external_variable_type"),
        ("{pack_file:data/stage.json}", "external_pack_file"),
        ("https://example.invalid/stage", "external_url"),
        ("{var:a://b}", "external_url"),
    ] {
        let refused = path_task(external_with(
            "list",
            "done",
            json!(["{work_dir}", argument]),
        ));
        assert_eq!(
            refusal(argument, &refused),
            format!("reason={reason} operation=run"),
            "{argument}"
        );
    }
}

// E2: a page-graph package (`navigable_route`) on the same path, whose `run` writes the step,
// passes the declaration gate, which reads no mode, and is refused at admission with
// `contained_task_operation_invalid`, `operation=run external requires linear_steps`.
#[test]
fn s3_a_page_graph_package_with_an_external_step_is_refused_at_admission() {
    let mut page_graph = control(3);
    page_graph["execution_mode"] = json!("navigable_route");
    let error = match load_with(&page_graph, &path_task(external_step())) {
        Ok(_) => panic!("a page graph with an external step: admitted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), OPERATION_INVALID, "{error}");
    assert_eq!(
        error.detail(),
        Some("operation=run external requires linear_steps"),
        "{error}"
    );
}

// The revision pair (contracts/component-interfaces.md, the `package` row 47): this build reads
// `package` up to 47 (48 since an OCR region between two templates, 49 since Workflow #522 S4b,
// a box's display anchor, 50 since Workflow #463 SELECT-STAY, a select step that stays on its
// page, 51 since Workflow #522 S4d, an input's own display anchor, 52 since a scan's drag whose
// pause is written as a range, 53 since Realtime S1, a game root's `realtime.json`, 54 since
// Workflow #522 BOOK-B2, a task's bookings, 55 since Workflow #522 S4e, a candidate layout's
// display anchor, 56 since Workflow #522 C2a, a game root's `display-calibration.json`, 57 since
// `unknown_screen` of `interrupts.json`, 58 since a color probe's `share`, 59 since Workflow #526
// standby, the maintenance use `standby` of a `bundle.json`, 60 since a `repeated_anchor` layout's
// `instance_suppress_iou_milli`), so at the installer's `package` edge (`package_edge_holds`) its
// range holds a bundle whose package has an external step, which declares [47, 47], and a range that
// ends at 46, every earlier build's, refuses it; a bundle without one keeps its revision ([3, 15])
// and both ranges hold it. This build admits both packages.
#[test]
fn s3_a_package_with_an_external_step_needs_revision_47_and_an_earlier_range_refuses_it() {
    let declared: Value =
        serde_json::from_str(OWN_DECLARATION).expect("the build's declaration is JSON");
    let own = match declared["speaks"]["package"].as_array().map(Vec::as_slice) {
        Some([min, max]) => [
            min.as_u64().expect("a minimum"),
            max.as_u64().expect("a maximum"),
        ],
        other => panic!("the build's package range: {other:?}"),
    };
    let earlier = [3, EXTERNAL_REVISION - 1];
    let with_external = [EXTERNAL_REVISION, EXTERNAL_REVISION];
    let without_external = [3, 15];

    assert_eq!(own, [3, EXTERNAL_REVISION + 13]);
    assert!(package_edge_holds(own, with_external));
    assert!(!package_edge_holds(earlier, with_external));
    assert!(package_edge_holds(own, without_external));
    assert!(package_edge_holds(earlier, without_external));
    admitted("an external step", &path_task(external_step()));
    admitted("no external step", &path_task(tap("run", "list", "done")));
}

// The base path with a tap `run` from the list to done in place of the external step, under the
// base path's package id.
fn tapped_layer() -> PreparedContainedTask {
    admitted("no external step", &path_task(tap("run", "list", "done")))
}

// The dependent package: the base path with a tap `run`, under its own id, declaring
// `prerequisite` as its prerequisite package where one is given.
fn dependent(prerequisite: Option<&str>) -> PreparedContainedTask {
    let mut control = control(3);
    control["package_id"] = json!(DEPENDENT);
    if let Some(prerequisite) = prerequisite {
        control["prerequisite_package_id"] = json!(prerequisite);
    }
    load_with(&control, &path_task(tap("run", "list", "done")))
        .unwrap_or_else(|error| panic!("the dependent package: refused: {error}"))
}

// The kernel's shared prerequisite-chain predicate on the first layer of `dependent`'s chain (the
// return-home package `return_home` where it declares none), admitting `layer` there: the link as
// `(package id, from the return-home configuration)`, and the layer's admission.
fn first_layer_admission(
    dependent: &PreparedContainedTask,
    return_home: Option<&str>,
    layer: &PreparedContainedTask,
) -> ((String, bool), Result<(), ContainedTaskError>) {
    let mut chain = crate::PrerequisiteChain::new(dependent.package_descriptor());
    let link = chain.next(return_home).expect("the chain's first layer");
    chain
        .begin(&link, true)
        .unwrap_or_else(|error| panic!("the first layer's begin: {error}"));
    let admission = chain.admit(&link, layer.package_descriptor());
    ((link.package_id, link.return_home), admission)
}

// Fix round 1 (the coordinator's ruling; contracts/linear-steps.md, "Prerequisite packages"): a
// package with an external step is no prerequisite package (`external_step`). A dependent package
// that declares it as its prerequisite package has the layer refused at its admission in the chain,
// `contained_task_prerequisite_incompatible`, detail `layer=1 package_id=neutral.linear.external
// reason=external_step`; run as a prerequisite package it is refused with the same code before any
// capture, the runtime never asked about its runner nor to run anything. The same path with a tap
// in place of the step is a prerequisite package, admitted by the same chain.
#[test]
fn s3_fix1_a_package_with_an_external_step_is_no_prerequisite_package() {
    let layer = admitted("an external step", &path_task(external_step()));
    assert_eq!(layer.prerequisite_incompatibility(), Some("external_step"));
    assert!(!layer.is_prerequisite_compatible());

    let declares = dependent(Some(LAYER));
    let (link, admission) = first_layer_admission(&declares, None, &layer);
    assert_eq!(link, (LAYER.to_owned(), false));
    let error = admission.expect_err("a prerequisite package with an external step: admitted");
    assert_eq!(error.code().as_str(), PREREQUISITE_INCOMPATIBLE, "{error}");
    assert_eq!(
        error.detail(),
        Some("layer=1 package_id=neutral.linear.external reason=external_step"),
        "{error}"
    );

    let mut runtime = device(vec![ExternalStepAnswer::Exited { exit_code: 0 }]);
    let error = failed("as a prerequisite", layer.run_as_prerequisite(&mut runtime));
    assert_eq!(error.code().as_str(), PREREQUISITE_INCOMPATIBLE, "{error}");
    assert_eq!(runtime.captures(), 0);
    assert!(runtime.external_runner_asks().is_empty());
    assert!(runtime.external_requests().is_empty());
    assert!(runtime.inputs().is_empty(), "{:?}", runtime.inputs());

    let tapped = tapped_layer();
    assert_eq!(tapped.prerequisite_incompatibility(), None);
    assert!(tapped.is_prerequisite_compatible());
    let (link, admission) = first_layer_admission(&declares, None, &tapped);
    assert_eq!(link, (LAYER.to_owned(), false));
    admission.unwrap_or_else(|error| panic!("a prerequisite package with a tap: refused: {error}"));
}

// Fix round 1 (contracts/linear-steps.md, "Return-home fallback"): nor is it a return-home package,
// configured or not, nor a request's entry recovery package (`external_step`). A dependent package
// that declares no prerequisite package falls back to it as its return-home layer, refused at its
// admission in the chain, `contained_task_prerequisite_incompatible`, detail `layer=1
// package_id=neutral.linear.external reason=external_step source=return_home`; its return-home use
// answers `external_step`; run as an entry recovery package it is refused
// `contained_task_home_recovery_package_incompatible` before any capture, the runtime never asked
// about its runner nor to run anything. The same path with a tap in place of the step is each.
#[test]
fn s3_fix1_a_package_with_an_external_step_is_no_return_home_package() {
    let layer = admitted("an external step", &path_task(external_step()));
    let descriptor = layer.package_descriptor();
    for configured_return_home in [false, true] {
        assert_eq!(
            descriptor.prerequisite_incompatibility_with(
                "neutral",
                "test",
                (1, 1),
                configured_return_home
            ),
            Some("external_step"),
            "configured return home {configured_return_home}"
        );
    }
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::ReturnHome),
        Some("external_step")
    );
    assert!(!layer.is_entry_recovery_compatible());

    let falls_back = dependent(None);
    let (link, admission) = first_layer_admission(&falls_back, Some(LAYER), &layer);
    assert_eq!(link, (LAYER.to_owned(), true));
    let error = admission.expect_err("a return-home package with an external step: admitted");
    assert_eq!(error.code().as_str(), PREREQUISITE_INCOMPATIBLE, "{error}");
    assert_eq!(
        error.detail(),
        Some("layer=1 package_id=neutral.linear.external reason=external_step source=return_home"),
        "{error}"
    );

    let mut runtime = device(vec![ExternalStepAnswer::Exited { exit_code: 0 }]);
    let error = failed(
        "as an entry recovery package",
        layer.run_entry_recovery(&mut runtime),
    );
    assert_eq!(
        error.code().as_str(),
        ENTRY_RECOVERY_INCOMPATIBLE,
        "{error}"
    );
    assert_eq!(runtime.captures(), 0);
    assert!(runtime.external_runner_asks().is_empty());
    assert!(runtime.external_requests().is_empty());
    assert!(runtime.inputs().is_empty(), "{:?}", runtime.inputs());

    let tapped = tapped_layer();
    assert_eq!(
        tapped
            .package_descriptor()
            .use_incompatibility(MaintenanceUse::ReturnHome),
        None
    );
    assert!(tapped.is_entry_recovery_compatible());
    let (link, admission) = first_layer_admission(&falls_back, Some(LAYER), &tapped);
    assert_eq!(link, (LAYER.to_owned(), true));
    admission.unwrap_or_else(|error| panic!("a return-home package with a tap: refused: {error}"));
}

const BUNDLE_MAINTENANCE_INVALID: &str = ExecutionKernelCode::BundleMaintenanceInvalid.as_str();
// The OCR target a reader's reading mark reads, on the frame's one pixel, and its model's identity.
const TEXT: &str = "text/stock";
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

// Reads no text: a reader's OCR target is only declared, for its reading mark's admission.
#[derive(Debug)]
struct Unread;

impl VisionProvider for Unread {
    fn require_ocr_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Ok(())
    }

    fn require_nn_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }

    fn read_text(
        &self,
        _request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: String::new(),
            blocks: Vec::new(),
            confidence: None,
            detection: None,
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }
}

// The base path as a reader: `run` as its step, a reading mark on the end page that the OCR target
// `text/stock` reads, and a scheduling outcome that ends there with no designated effect, admitted
// with the pack and that target by a provider that reads no text.
fn reader(case: &str, run: Value) -> PreparedContainedTask {
    let mut task = path_task(run);
    task["resource_readings"] = json!([{
        "id": "stock", "fact_key": "resource.external_stock", "page_id": "end",
        "target_id": TEXT, "trim": "whitespace_v1",
        "value": {"type": "unsigned_integer", "min": 0, "max": 100000},
        "minimum_confidence_milli": 900, "valid_for_ms": 60000
    }]);
    task["scheduling_outcome"] = json!({"mappings": [{"outcome_key": "task_done",
                                                      "effect": "no_designated_effect",
                                                      "terminal_pages": ["end"]}]});
    let mut pack = pack();
    pack["targets"]
        .as_array_mut()
        .expect("the pack's targets")
        .push(json!({"type": "ocr", "id": TEXT,
                     "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                     "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
                     "expected": ["0"], "case_sensitive": false, "minimum_confidence": 0.9,
                     "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256}));
    PreparedContainedTask::load_with_vision_provider(
        "neutral.instance",
        &package_of(&control(3), &task, &pack),
        Arc::new(Unread),
    )
    .unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// A bundle index of game `neutral` whose one pack is the base path's package, on server `test`,
// declared as that server's `purpose` package.
fn bundle_declaring(purpose: MaintenanceUse) -> BundleIndex {
    BundleIndex {
        schema_version: BundleIndexVersion::V4,
        game: "neutral".to_owned(),
        source: None,
        packs: vec![BundlePack {
            package_id: LAYER.to_owned(),
            server: "test".to_owned(),
            entry_task_id: "task".to_owned(),
            path: format!("packs/{LAYER}"),
            file_count: 3,
            byte_count: 64,
        }],
        maintenance: Some(vec![BundleMaintenance {
            package_id: LAYER.to_owned(),
            server: "test".to_owned(),
            uses: vec![purpose],
        }]),
        tables: None,
    }
}

// The kernel's bundle maintenance check of `bundle_declaring(purpose)` over the package `package`.
fn bundle_check(
    purpose: MaintenanceUse,
    package: &PreparedContainedTask,
) -> Result<(), ContainedTaskError> {
    crate::validate_bundle_maintenance(&bundle_declaring(purpose), &[package.package_descriptor()])
}

// Fix round 2 (the coordinator's ruling; contracts/linear-steps.md, "External steps"; contracts/
// package-reference.md, "Maintenance declarations"): a package with an external step is no startup
// package or ladder rung (`external_step`), as a package with a loop is none. Its startup
// incompatibility, which the host reads before the lease of every run it starts itself (a startup
// run, a ladder rung's, an idle rest's), and its startup use answer `external_step`, and a bundle
// that declares it its server's startup package is refused at the bundle maintenance check,
// `bundle_maintenance_invalid`, detail `package_id=neutral.linear.external use=Startup
// reason=external_step`. The same path with a tap in place of the step is a startup package, and
// the same bundle passes.
#[test]
fn s3_fix2_a_package_with_an_external_step_is_no_startup_package_or_ladder_rung() {
    let with = admitted("an external step", &path_task(external_step()));
    assert_eq!(with.startup_incompatibility(), Some("external_step"));
    assert_eq!(
        with.package_descriptor()
            .use_incompatibility(MaintenanceUse::Startup),
        Some("external_step")
    );
    let error = bundle_check(MaintenanceUse::Startup, &with)
        .expect_err("a startup package with an external step: admitted");
    assert_eq!(error.code().as_str(), BUNDLE_MAINTENANCE_INVALID, "{error}");
    assert_eq!(
        error.detail(),
        Some("package_id=neutral.linear.external use=Startup reason=external_step"),
        "{error}"
    );

    let tapped = tapped_layer();
    assert_eq!(tapped.startup_incompatibility(), None);
    assert_eq!(
        tapped
            .package_descriptor()
            .use_incompatibility(MaintenanceUse::Startup),
        None
    );
    bundle_check(MaintenanceUse::Startup, &tapped)
        .unwrap_or_else(|error| panic!("a startup package with a tap: refused: {error}"));
}

// Fix round 2 (contracts/linear-steps.md, "External steps"; contracts/resource-readings.md,
// "Recognition maintenance packages"): nor is it a recognition maintenance package. The base path
// as a reader, its step the external step, has the reader problem `external_step`: its descriptor
// answers it to the binding checks (`check-config`'s of an instance's `recognition_package`, a fact
// refresh's at its dispatch) and its recognition use answers `external_step`, and a bundle that
// declares it its server's recognition package is refused at the bundle maintenance check, detail
// `package_id=neutral.linear.external use=Recognition reason=external_step`. The same reader with a
// tap in place of the step is a reader, and the same bundle passes.
#[test]
fn s3_fix2_a_package_with_an_external_step_is_no_recognition_package() {
    let with = reader("a reader with an external step", external_step());
    assert_eq!(
        with.recognition_incompatibility(),
        Some(ReaderProblem::ExternalStep)
    );
    let descriptor = with.package_descriptor();
    assert_eq!(
        descriptor.recognition_problem(),
        Some(ReaderProblem::ExternalStep)
    );
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::Recognition),
        Some("external_step")
    );
    let error = bundle_check(MaintenanceUse::Recognition, &with)
        .expect_err("a recognition package with an external step: admitted");
    assert_eq!(error.code().as_str(), BUNDLE_MAINTENANCE_INVALID, "{error}");
    assert_eq!(
        error.detail(),
        Some("package_id=neutral.linear.external use=Recognition reason=external_step"),
        "{error}"
    );

    let tapped = reader("a reader with a tap", tap("run", "list", "done"));
    assert_eq!(tapped.recognition_incompatibility(), None);
    let descriptor = tapped.package_descriptor();
    assert_eq!(descriptor.recognition_problem(), None);
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::Recognition),
        None
    );
    bundle_check(MaintenanceUse::Recognition, &tapped)
        .unwrap_or_else(|error| panic!("a recognition package with a tap: refused: {error}"));
}

// Workflow #501 P2 (the coordinator's second item; contracts/linear-steps.md, "External steps"):
// a `proxy` runner on an instance whose backend that form does not serve. The runtime answers
// before anything starts; the run fails with `external_proxy_backend_unsupported`, its detail the
// step's and the runner's and its values naming both, and no effect completion.
#[test]
fn p2_a_proxy_runner_on_a_backend_that_form_does_not_serve_ends_the_run_with_its_own_code() {
    let error = assert_step_failed(
        "a proxy runner on a handset",
        ExternalStepAnswer::ProxyBackendUnsupported,
        false,
    );
    assert_eq!(
        error.code().as_str(),
        "external_proxy_backend_unsupported",
        "{error}"
    );
    assert_eq!(error.detail(), Some(RUN_DETAIL), "{error}");
}

// Workflow #501 P2 (the coordinator's fifth item; contracts/external-proxy.md, "Frames and
// coordinates"): a `proxy` process's input that named another frame than the last one handed to
// it. The runtime answered it `refused` and ended the process; the run fails with
// `external_proxy_input_frame_stale`, the step's detail and values, and no effect completion.
#[test]
fn p2_a_proxy_input_on_another_frame_ends_the_run_with_its_own_code() {
    let error = assert_step_failed(
        "an input on another frame",
        ExternalStepAnswer::InputFrameStale,
        false,
    );
    assert_eq!(
        error.code().as_str(),
        "external_proxy_input_frame_stale",
        "{error}"
    );
    assert_eq!(error.detail(), Some(RUN_DETAIL), "{error}");
}

// Since 0.12.194 (contracts/linear-steps.md, "External steps", "The adb guard"): a device whose adb
// guard is not there answers so when it is asked about the runner. The host's question before any
// layer of the run ends the run there with `external_run_spawn_failed`, its stage `adb_guard` and
// the guard's state beside the step and the runner, the device having recorded nothing; the run's
// own question after `RunStarted` ends it the same way. Nothing is captured or sent, and the
// device is never asked to run the step.
#[test]
fn a_missing_adb_guard_refuses_the_run_before_any_capture() {
    let prepared = admitted("an external step", &path_task(external_step()));
    let mut device = ScriptedRuntime::new(path_screens())
        .with_external_runners(&[RUNNER])
        .with_adb_guard_unready(FileState::Missing);
    let early = match prepared.refuse_unready_runners(&mut device) {
        Err(ContainedTaskRunError::Task(error)) => error,
        other => panic!("expected the run refused before its layers, got {other:?}"),
    };
    assert!(device.traces().is_empty(), "{:?}", device.traces());
    let (result, device) = run(&prepared, device);
    let late = failed("no adb guard", result);
    for error in [&early, &late] {
        assert_eq!(error.code().as_str(), SPAWN_FAILED, "{error}");
        assert_eq!(error.detail(), Some(RUN_DETAIL), "{error}");
        assert_eq!(value(error, "pack_operation_id"), json!("run"), "{error}");
        assert_eq!(value(error, "external_runner"), json!(RUNNER), "{error}");
        assert_eq!(
            value(error, "external_run_stage"),
            json!(ExternalRunStage::AdbGuard.as_str()),
            "{error}"
        );
        assert_eq!(value(error, "state"), json!("missing"), "{error}");
    }
    assert!(device.external_requests().is_empty());
    assert_eq!(device.captures(), 0);
    assert!(device.inputs().is_empty(), "{:?}", device.inputs());
}

// Workflow #501 P2 fix round 1 (the review's second finding; contracts/linear-steps.md, "External
// steps", "The runner"): a handset whose configuration's runner is a `proxy` one answers so when
// it is asked whether its configuration names the runner. The host's question before any layer of
// the run (`refuse_unready_runners`) ends the run there with `external_proxy_backend_unsupported`,
// naming the step and the runner, the device having recorded nothing; the run's own question
// after `RunStarted` ends it the same way before any capture, input or effect intent. The device
// is never asked to run the step.
#[test]
fn p2_fix1_a_proxy_runner_on_a_handset_refuses_the_run_before_any_capture() {
    let prepared = admitted("an external step", &path_task(external_step()));
    let mut device = ScriptedRuntime::new(path_screens())
        .with_external_runners(&[RUNNER])
        .with_proxy_runners_on_a_handset();
    let early = match prepared.refuse_unready_runners(&mut device) {
        Err(ContainedTaskRunError::Task(error)) => error,
        other => panic!("expected the run refused before its layers, got {other:?}"),
    };
    assert!(device.traces().is_empty(), "{:?}", device.traces());
    let (result, device) = run(&prepared, device);
    let late = failed("a proxy runner on a handset", result);
    for error in [&early, &late] {
        assert_eq!(
            error.code().as_str(),
            "external_proxy_backend_unsupported",
            "{error}"
        );
        assert_eq!(error.detail(), Some(RUN_DETAIL), "{error}");
        assert_eq!(value(error, "pack_operation_id"), json!("run"), "{error}");
        assert_eq!(value(error, "external_runner"), json!(RUNNER), "{error}");
    }
    assert_eq!(device.external_runner_asks(), [RUNNER, RUNNER]);
    assert!(device.external_requests().is_empty());
    assert_eq!(device.captures(), 0);
    assert!(device.inputs().is_empty(), "{:?}", device.inputs());
    assert!(device.traces().contains(&ContainedTaskTrace::RunStarted));
    assert!(
        !device.traces().iter().any(|trace| matches!(
            trace,
            ContainedTaskTrace::CaptureCompleted { .. }
                | ContainedTaskTrace::StepStarted { .. }
                | ContainedTaskTrace::EffectIntent { .. }
                | ContainedTaskTrace::EffectCompleted { .. }
        )),
        "{:?}",
        device.traces()
    );
}
