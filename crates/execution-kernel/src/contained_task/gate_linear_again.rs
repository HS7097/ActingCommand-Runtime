// SPDX-License-Identifier: AGPL-3.0-only

// LINEAR-AGAIN (contracts/linear-steps.md, "Going again"; the coordinator's rulings A1 to A7 and its
// tests 1 to 7, not the owner's words): the entry task of a `linear_steps` package may declare
// `again`, a block of its operations from `first` to `last` whose round did not take when the
// screen is back on the block's page P, `first`'s page. A step of the block that leaves another
// page awaits P after its own candidates; one that leaves P makes one again decision after a missed
// arrival, its gate first and P after it. A round that did not take writes one info row
// (`contained_task_again_round_not_taken`), waits `settle_ms`, awaits P within the step timeout as
// the entry is awaited (fix round 1: frames of another page waited through, none of P within it
// `contained_task_page_unknown`) and goes through the block again from `first` on the frame P passed
// on; once `at_most` rounds did not take, the run fails with `contained_task_again_rounds_exhausted`.
// Fix round 1 also holds `settle_ms` below the task timeout (`again_settle`).
//
// Every expected value comes from those rulings and the package values below, never from the code.
// The packages are synthetic `neutral` packages admitted by the kernel's whole admission
// (`PreparedContainedTask::load_with_vision_provider`, the declaration gate included), or by linear
// admission alone for its reasons. A frame is 3 x 1: pixel 0 names the page (home, list, detail,
// result, extra, done), pixel 1 is a green mark a guard reads, pixel 2 a text an OCR target reads.
// The path taps from the list into the detail page (`start`, the block's first, leaving P), from
// the detail page into the result (`confirm`, the block's last, leaving another page) and from the
// result to done (`close`). The runs play scripted frames on the kernel's scripted clock (EXEC-I4):
// the device shows `screens[n]` after `n` inputs, one frame per capture, each segment's last frame
// repeating; the runtime around it keeps every row of a round of `again` it is told.

use super::tests::scripted::{ScriptedEvent, ScriptedFrame, ScriptedRuntime};
use super::*;
use actingcommand_contract::outcome::{Category, LadderClass};
use actingcommand_contract::{MaintenanceUse, ReaderProblem, ResourceDeclarationReason};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const LINEAR_INVALID: &str = ExecutionKernelCode::ContainedTaskLinearInvalid.as_str();
const NOT_TAKEN: &str = ExecutionKernelCode::ContainedTaskAgainRoundNotTaken.as_str();
const EXHAUSTED: &str = ExecutionKernelCode::ContainedTaskAgainRoundsExhausted.as_str();

const WIDTH: u32 = 3;
const STEP_MS: u64 = 5_000;
const ARRIVAL_MS: u64 = 1_000;
const TASK_MS: u64 = 60_000;
const INSTANCE: &str = "neutral.instance";
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
// The detector pages.
const LIST_PAGE: &str = "neutral/list";
const DETAIL_PAGE: &str = "neutral/detail";
const RESULT_PAGE: &str = "neutral/result";
const DONE_PAGE: &str = "neutral/done";
// The mark a guard reads, and the text a reading mark reads.
const MARK: &str = "mark/ready";
const TEXT: &str = "text/stock";

const HOME: [u8; 3] = [255, 0, 255];
const LIST: [u8; 3] = [255, 0, 0];
const DETAIL: [u8; 3] = [0, 0, 255];
const RESULT: [u8; 3] = [0, 255, 255];
const EXTRA: [u8; 3] = [128, 128, 0];
const DONE: [u8; 3] = [255, 255, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLACK: [u8; 3] = [0, 0, 0];

type RunResult = Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>;
// One step of a run's records: its operation, the page it starts on and the page it finishes on
// after its tap.
type Step = (&'static str, &'static str, &'static str);

const START: Step = ("start", LIST_PAGE, DETAIL_PAGE);
const START_BACK: Step = ("start", LIST_PAGE, LIST_PAGE);
const CONFIRM: Step = ("confirm", DETAIL_PAGE, RESULT_PAGE);
const CONFIRM_BACK: Step = ("confirm", DETAIL_PAGE, LIST_PAGE);
const CLOSE: Step = ("close", RESULT_PAGE, DONE_PAGE);

// Reads no text: the fixture's OCR target is only declared, for a reading mark's admission.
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

// A screen of `page`, the mark shown or not.
fn screen(page: [u8; 3], mark: bool) -> ScriptedFrame {
    ScriptedFrame::rgb(
        WIDTH,
        1,
        &[page, if mark { GREEN } else { BLACK }, [0, 0, 0]],
    )
}

// A screen of `page` with nothing else on it.
fn plain(page: [u8; 3]) -> ScriptedFrame {
    screen(page, false)
}

// One segment of a script: `page` alone.
fn shows(page: [u8; 3]) -> Vec<ScriptedFrame> {
    vec![plain(page)]
}

// The linear control of a path of `max_steps` operations.
fn control(max_steps: usize) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.linear.again",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 50,
        "step_timeout_ms": STEP_MS,
        "timeout_ms": TASK_MS,
        "max_steps": max_steps
    })
}

// A trusted tap `id` at pixel 0 from `from` to `to`, expected within the arrival budget.
fn tap(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "from": from, "to": to,
           "click": {"kind": "point", "x": 0, "y": 0},
           "unguarded_trusted_coordinate": true,
           "expect_after": {"page_id": to, "timeout_ms": ARRIVAL_MS}})
}

// A tap `id` at pixel 1 from `from` to `to`, guarded by the mark there.
fn guarded(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "from": from, "to": to,
           "click": {"kind": "point", "x": 1, "y": 0},
           "guard": {"page_id": from, "target_id": MARK,
                     "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                     "color_probe": MARK},
           "expect_after": {"page_id": to, "timeout_ms": ARRIVAL_MS}})
}

// `again` from `first` to `last`, `at_most` rounds, waiting `settle_ms`.
fn again_of((first, last): (&str, &str), at_most: u32, settle_ms: u64) -> Value {
    json!({"first": first, "last": last, "at_most": at_most, "settle_ms": settle_ms})
}

// A task from `entry` to `target` over `operations`, with `again` as its member where given.
fn task_of(entry: &str, target: &str, operations: Vec<Value>, again: Option<Value>) -> Value {
    let max_steps = operations.len();
    let mut task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": 1},
        "entry_page": entry,
        "target_page": target,
        "max_steps": max_steps,
        "operations": operations
    });
    if let Some(declared) = again {
        task["again"] = declared;
    }
    task
}

// The path `start`, `confirm`, `close` from the list to done.
fn path() -> Vec<Value> {
    vec![
        tap("start", "list", "detail"),
        tap("confirm", "detail", "result"),
        tap("close", "result", "done"),
    ]
}

// The path with its block from `start` to `confirm`, `at_most` rounds, waiting `settle_ms`.
fn again_task(at_most: u32, settle_ms: u64) -> Value {
    task_of(
        "list",
        "done",
        path(),
        Some(again_of(("start", "confirm"), at_most, settle_ms)),
    )
}

// The page set: home, list, detail, result, extra and done, each told by pixel 0.
fn pages() -> Value {
    let pages = ["home", "list", "detail", "result", "extra", "done"].map(|page| {
        json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
               "optional": [], "forbidden": []})
    });
    json!({"schema_version": "0.3", "pages": pages})
}

// The recognition pack: the pages' colours on pixel 0, the mark on pixel 1 and the text on pixel 2.
fn pack() -> Value {
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/home", 0, HOME),
            colour("page/list", 0, LIST),
            colour("page/detail", 0, DETAIL),
            colour("page/result", 0, RESULT),
            colour("page/extra", 0, EXTRA),
            colour("page/done", 0, DONE),
            colour(MARK, 1, GREEN),
            {"type": "ocr", "id": TEXT, "region": {"x": 2, "y": 0, "width": 1, "height": 1},
             "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
             "expected": ["0"], "case_sensitive": false, "minimum_confidence": 0.9,
             "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256}
        ]
    })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

// The package of `task` under `control`.
fn package(control: &Value, task: &Value) -> Vec<u8> {
    let entries = [
        ("control.json", bytes(control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(task)),
        (
            "resources/recognition/neutral.test.pack.json",
            bytes(&pack()),
        ),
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

// The package as contained task admission prepares it, or its refusal.
fn load(control: &Value, task: &Value) -> Result<PreparedContainedTask, ContainedTaskError> {
    PreparedContainedTask::load_with_vision_provider(
        INSTANCE,
        &package(control, task),
        Arc::new(Unread),
    )
}

fn admitted(case: &str, task: &Value) -> PreparedContainedTask {
    let operations = task["operations"].as_array().map_or(0, Vec::len);
    load(&control(operations), task).unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// The step plan of `task` as linear admission reads it: its refusal, if any.
fn linear_admission(task: &Value) -> Result<(), ContainedTaskError> {
    linear_admission_within(task, TASK_MS)
}

// The step plan of `task` as linear admission reads it under the task timeout `timeout_ms`: its
// refusal, if any.
fn linear_admission_within(task: &Value, timeout_ms: u64) -> Result<(), ContainedTaskError> {
    let operations = task["operations"].as_array().map_or(0, Vec::len);
    let mut declared = control(operations);
    declared["timeout_ms"] = json!(timeout_ms);
    let control = parse_task_control_declaration(declared).expect("a valid control");
    let program: TaskProgram = serde_json::from_value(task.clone()).expect("a task program");
    let page_set: PageSet = serde_json::from_value(pages()).expect("page set");
    let detector = PageDetector::new(page_set).expect("page detector");
    program.validate_linear(&control, &detector).map(drop)
}

fn failed(case: &str, result: RunResult) -> ContainedTaskError {
    match result {
        Err(ContainedTaskRunError::Task(error)) => error,
        Err(other) => panic!("{case}: expected a task failure, got {other:?}"),
        Ok(outcome) => panic!("{case}: expected a task failure, the run ended {outcome:?}"),
    }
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

// The scripted device behind a runtime that keeps every row of a round of `again` it is told, and
// counts the ends of a loop it is told (none: no package here declares a loop).
struct Device {
    script: ScriptedRuntime,
    rows: Vec<Outcome>,
    loop_ends: usize,
}

impl Device {
    fn new(screens: Vec<Vec<ScriptedFrame>>) -> Self {
        Self {
            script: ScriptedRuntime::new(screens),
            rows: Vec::new(),
            loop_ends: 0,
        }
    }

    // Each row of a round of `again`: its code and its values.
    fn rows(&self) -> Vec<(String, Value)> {
        self.rows
            .iter()
            .map(|outcome| {
                (
                    outcome.code().as_str().to_owned(),
                    Value::Object(outcome.values().clone()),
                )
            })
            .collect()
    }
}

impl ContainedTaskRuntime for Device {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        self.script.capture()
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.script.input(action, frame)
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        self.script.record(trace)
    }

    fn sampling_supported(&self) -> bool {
        self.script.sampling_supported()
    }

    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        self.script.step_pacing()
    }

    fn step_action_gap(&mut self) -> Result<Duration, Self::Error> {
        self.script.step_action_gap()
    }

    fn is_bookkeeping_failure(error: &Self::Error) -> bool {
        <ScriptedRuntime as ContainedTaskRuntime>::is_bookkeeping_failure(error)
    }

    fn monotonic_now(&mut self) -> Instant {
        self.script.monotonic_now()
    }

    fn pause(&mut self, duration: Duration) {
        self.script.pause(duration);
    }

    fn run_time_left(&mut self) -> Option<Duration> {
        self.script.run_time_left()
    }

    fn record_loop_exit(&mut self, _outcome: Outcome) -> Result<(), Self::Error> {
        self.loop_ends += 1;
        Ok(())
    }

    fn record_again_round(&mut self, outcome: Outcome) -> Result<(), Self::Error> {
        self.rows.push(outcome);
        Ok(())
    }
}

// What the run's records show of its steps, one line each in order: a step's start (its index, its
// operation and its page), each effect intent, each effect completion, and a step's end on the page
// it finished on.
fn step_lines(device: &Device) -> Vec<String> {
    device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::StepStarted {
                step_index,
                operation_label,
                from_page,
                ..
            } => Some(format!(
                "step_started {step_index} {operation_label} {from_page}"
            )),
            ContainedTaskTrace::EffectIntent {
                step_index,
                operation_label,
                action,
                ..
            } => Some(format!(
                "effect_intent {step_index} {operation_label} {}",
                serde_json::to_string(action).expect("the input as JSON")
            )),
            ContainedTaskTrace::EffectCompleted {
                step_index,
                operation_label,
            } => Some(format!("effect_completed {step_index} {operation_label}")),
            ContainedTaskTrace::StepFinished {
                step_index,
                operation_label,
                page_label,
                ..
            } => Some(format!(
                "step_finished {step_index} {operation_label} {page_label}"
            )),
            _ => None,
        })
        .collect()
}

// The lines of `steps`, step `n` the `n`-th of them: a trusted tap at pixel 0 from its page and its
// end on the page it finished on.
fn lines_of(steps: &[Step]) -> Vec<String> {
    let mut lines = Vec::new();
    for (index, (operation, from, to)) in steps.iter().enumerate() {
        lines.push(format!("step_started {index} {operation} {from}"));
        lines.push(format!(
            r#"effect_intent {index} {operation} {{"kind":"tap","x":0,"y":0}}"#
        ));
        lines.push(format!("effect_completed {index} {operation}"));
        lines.push(format!("step_finished {index} {operation} {to}"));
    }
    lines
}

// A row of a round that did not take, or the values of the run's end: the step after which the list
// passed, the list, the round's number or the rounds made, and `at_most`.
fn values(operation: &str, round: u32, at_most: u32) -> Value {
    json!({"pack_operation_id": operation, "page_id": LIST_PAGE, "count": round,
           "limit_count": at_most})
}

// Ruling test 1 (rulings A2 and A3): `start` leaves the list, the block's page. Its first tap is
// swallowed: the list stays, its arrival on the detail page misses, and the again decision, the
// detail page first and the list after it, sees the list: the round did not take. `start` is counted
// and finishes on the list, one row says so (`start`, the list, round 1 of 3), and the run goes
// through the block again from `start` on a fresh frame of the list: the second tap reaches the
// detail page, `confirm` the result and `close` done. Completed after four steps and four taps.
#[test]
fn again_1_a_swallowed_tap_on_the_blocks_page_goes_again_and_the_second_round_takes() {
    let prepared = admitted("the block", &again_task(3, 0));
    let mut device = Device::new(vec![
        shows(LIST),
        shows(LIST),
        shows(DETAIL),
        shows(RESULT),
        shows(DONE),
    ]);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 4));
    assert_eq!(
        step_lines(&device),
        lines_of(&[START_BACK, START, CONFIRM, CLOSE])
    );
    assert_eq!(device.script.inputs().len(), 4);
    assert_eq!(
        device.rows(),
        [(NOT_TAKEN.to_owned(), values("start", 1, 3))]
    );
    assert_eq!(device.loop_ends, 0);
}

// Ruling test 2 (ruling A2): `confirm` leaves the detail page, another page than the block's. After
// its first tap the screen is back on the list, which `confirm` awaits after the result: the round
// did not take. `confirm` is counted and finishes on the list, one row says so (`confirm`, the list,
// round 1 of 3), and the run goes through the block again from `start`: the second round takes.
// Completed after five steps and five taps.
#[test]
fn again_2_sent_back_to_the_blocks_page_from_another_page_goes_again_and_the_second_round_takes() {
    let prepared = admitted("the block", &again_task(3, 0));
    let mut device = Device::new(vec![
        shows(LIST),
        shows(DETAIL),
        shows(LIST),
        shows(DETAIL),
        shows(RESULT),
        shows(DONE),
    ]);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 5));
    assert_eq!(
        step_lines(&device),
        lines_of(&[START, CONFIRM_BACK, START, CONFIRM, CLOSE])
    );
    assert_eq!(device.script.inputs().len(), 5);
    assert_eq!(
        device.rows(),
        [(NOT_TAKEN.to_owned(), values("confirm", 1, 3))]
    );
}

// Ruling test 3 (ruling A4): every tap of `start` is swallowed, the list showing all along. Rounds 1
// and 2 do not take, one row each; the third does not take either, and the run fails with
// `contained_task_again_rounds_exhausted` (a warning of class `none`, so no recovery ladder),
// detail `operation=start`, values `start`, the list, three rounds of three. Three taps, nothing
// after the block.
#[test]
fn again_3_every_round_back_on_the_blocks_page_fails_with_its_own_code_of_class_none() {
    let prepared = admitted("the block", &again_task(3, 0));
    let mut device = Device::new(vec![shows(LIST)]);

    let error = failed("every round back", prepared.run(&mut device));

    assert_eq!(error.code().as_str(), EXHAUSTED, "{error}");
    assert_eq!(error.detail(), Some("operation=start"));
    assert_eq!(
        Value::Object(error.outcome().values().clone()),
        values("start", 3, 3)
    );
    assert_eq!(error.outcome().category(), Category::Warning);
    assert_eq!(
        ExecutionKernelCode::ContainedTaskAgainRoundsExhausted.ladder_class(),
        LadderClass::NotApplicable
    );
    assert_eq!(
        ExecutionKernelCode::ContainedTaskAgainRoundNotTaken.ladder_class(),
        LadderClass::NotApplicable
    );
    assert_eq!(
        device.rows(),
        [
            (NOT_TAKEN.to_owned(), values("start", 1, 3)),
            (NOT_TAKEN.to_owned(), values("start", 2, 3))
        ]
    );
    assert_eq!(
        step_lines(&device),
        lines_of(&[START_BACK, START_BACK, START_BACK])
    );
    assert_eq!(device.script.inputs().len(), 3);
}

// Ruling test 4 (ruling A3, `settle_ms`): `start` is guarded by the mark. After `confirm` the screen
// is back on the list, at first without the mark (a passing notice over it), then with it. The list
// passes on the first frame after `confirm`'s tap, the one without the mark: the run waits
// `settle_ms` (2 s) and only then awaits the list again (fix round 1: as the entry is awaited),
// which passes at once on the second frame, on which `start`'s guard is judged and holds. Judged
// on the frame the list passed on, the guard would refuse and the run fail. Completed after five
// steps, the one pause of 2 s between the recognitions of those two frames, nothing captured
// between them.
#[test]
fn again_4_the_settle_is_waited_before_the_fresh_frame_on_which_the_first_steps_guard_is_judged() {
    let guarded_path = vec![
        guarded("start", "list", "detail"),
        tap("confirm", "detail", "result"),
        tap("close", "result", "done"),
    ];
    let task = task_of(
        "list",
        "done",
        guarded_path,
        Some(again_of(("start", "confirm"), 3, 2_000)),
    );
    let prepared = admitted("a guarded block", &task);
    let mut device = Device::new(vec![
        vec![screen(LIST, true)],
        shows(DETAIL),
        vec![screen(LIST, false), screen(LIST, true)],
        shows(DETAIL),
        shows(RESULT),
        shows(DONE),
    ]);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 5));
    assert_eq!(device.script.inputs().len(), 5);
    assert_eq!(
        device.rows(),
        [(NOT_TAKEN.to_owned(), values("confirm", 1, 3))]
    );
    let settle = Duration::from_millis(2_000);
    assert_eq!(
        device
            .script
            .pauses()
            .iter()
            .filter(|pause| **pause == settle)
            .count(),
        1,
        "{:?}",
        device.script.pauses()
    );
    let window = [
        ScriptedEvent::Recognized,
        ScriptedEvent::Paused(settle),
        ScriptedEvent::Recognized,
    ];
    assert!(
        device
            .script
            .events()
            .windows(3)
            .any(|events| events == window),
        "{:?}",
        device.script.events()
    );
    assert_eq!(
        device.script.captures_after(2),
        2,
        "the frame the list passed on, then the fresh one"
    );
}

// Ruling test 5 (ruling A2): once `last`'s destination passed, the round took and nothing after it
// awaits the list. A step after the block that reaches the list as its own destination (`back`)
// finishes there and the run goes on: Completed after four steps, no row. And a step after the
// block whose screen goes back to the list instead of its destination (`claim`) fails as any step
// does, `page_confirmation_failed`: the list is no page it awaits, and no row is written.
#[test]
fn again_5_the_list_after_the_blocks_last_arrival_is_no_round_that_did_not_take() {
    let back = task_of(
        "list",
        "done",
        vec![
            tap("start", "list", "detail"),
            tap("confirm", "detail", "result"),
            tap("back", "result", "list"),
            tap("close", "list", "done"),
        ],
        Some(again_of(("start", "confirm"), 3, 0)),
    );
    let prepared = admitted("a step back to the list after the block", &back);
    let mut device = Device::new(vec![
        shows(LIST),
        shows(DETAIL),
        shows(RESULT),
        shows(LIST),
        shows(DONE),
    ]);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 4));
    assert_eq!(
        step_lines(&device),
        lines_of(&[
            START,
            CONFIRM,
            ("back", RESULT_PAGE, LIST_PAGE),
            ("close", LIST_PAGE, DONE_PAGE)
        ])
    );
    assert!(device.rows().is_empty());

    let claim = task_of(
        "list",
        "done",
        vec![
            tap("start", "list", "detail"),
            tap("confirm", "detail", "result"),
            tap("claim", "result", "done"),
        ],
        Some(again_of(("start", "confirm"), 3, 0)),
    );
    let prepared = admitted("a step after the block", &claim);
    let mut device = Device::new(vec![shows(LIST), shows(DETAIL), shows(RESULT), shows(LIST)]);

    let error = failed("the list after the block", prepared.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::PageConfirmationFailed.as_str(),
        "{error}"
    );
    assert!(device.rows().is_empty());
    assert_eq!(device.script.inputs().len(), 3);
}

// Ruling test 6 (ruling A5): linear admission refuses `again` by each rule with its reason
// (`contained_task_linear_invalid`) and, where one is at fault, the operation; the block itself is
// admitted, and so is a resource adjustment of its `last`.
#[test]
fn again_6_linear_admission_refuses_again_by_each_rule_with_its_reason() {
    linear_admission(&again_task(3, 0)).expect("the block is admitted");
    let with_adjustment = |operation: &str| {
        let mut task = again_task(3, 0);
        task["resource_adjustments"] = json!([{"id": "spent", "fact_key": "resource.again_spent",
                                               "operation_id": operation}]);
        task
    };
    linear_admission(&with_adjustment("confirm")).expect("an adjustment of the block's last");
    let blocked = |declared: Value| task_of("list", "done", path(), Some(declared));
    let mut retried = path();
    retried[0]["retryable"] = json!(true);
    retried[0]["max_attempts"] = json!(2);
    retried[0]["retry_interval_ms"] = json!(5);
    let mut intermediate = path();
    intermediate[1]["transition"] = json!({"kind": "page", "page_id": "extra"});
    let mut loading = path();
    loading[1]["expect_after"]["loading"] = json!({"add": ["list"]});
    let mut optional = tap("show", "extra", "detail");
    optional["optional"] = json!({"settle_ms": 100});
    let mut optional_after = tap("show", "result", "extra");
    optional_after["optional"] = json!({"settle_ms": 100});
    let mut long = Vec::new();
    for index in 0..101 {
        long.push(if index % 2 == 0 {
            tap(&format!("op_{index}"), "list", "detail")
        } else {
            tap(&format!("op_{index}"), "detail", "list")
        });
    }
    let mut looped = task_of(
        "home",
        "done",
        vec![
            tap("open", "home", "list"),
            tap("buy", "list", "detail"),
            tap("ok", "detail", "list"),
            tap("close", "list", "done"),
        ],
        Some(again_of(("open", "open"), 3, 0)),
    );
    looped["loop"] = json!({"first": "buy", "last": "ok", "rounds": {"at_most": 3},
                            "round_ms": 1000, "continue": {"present": MARK}});
    let cases: Vec<(&str, Value, &str)> = vec![
        (
            "a first that names no operation",
            blocked(again_of(("nothing", "confirm"), 3, 0)),
            "reason=again_bounds",
        ),
        (
            "a first after the last",
            blocked(again_of(("confirm", "start"), 3, 0)),
            "reason=again_bounds",
        ),
        (
            "a block whose page is the target page",
            task_of(
                "list",
                "list",
                vec![
                    tap("start", "list", "detail"),
                    tap("confirm", "detail", "result"),
                    tap("back", "result", "list"),
                ],
                Some(again_of(("start", "confirm"), 3, 0)),
            ),
            "reason=again_page operation=start",
        ),
        (
            "a block that starts from any screen",
            task_of(
                "any",
                "done",
                vec![
                    json!({"id": "launch", "from": "any", "to": "home",
                           "application": {"action": "launch"}}),
                    tap("open", "home", "list"),
                    tap("close", "list", "done"),
                ],
                Some(again_of(("launch", "open"), 3, 0)),
            ),
            "reason=again_page operation=launch",
        ),
        (
            "a last that arrives on the block's page",
            task_of(
                "list",
                "done",
                vec![
                    tap("start", "list", "detail"),
                    tap("ok", "detail", "list"),
                    tap("close", "list", "done"),
                ],
                Some(again_of(("start", "ok"), 3, 0)),
            ),
            "reason=again_last operation=ok",
        ),
        (
            "an application step in the block",
            task_of(
                "list",
                "done",
                vec![
                    tap("start", "list", "detail"),
                    json!({"id": "restart", "from": "detail", "to": "home",
                           "application": {"action": "restart"}}),
                    tap("close", "home", "done"),
                ],
                Some(again_of(("start", "restart"), 3, 0)),
            ),
            "reason=again_member operation=restart",
        ),
        (
            "an optional step in the block",
            task_of(
                "list",
                "done",
                vec![
                    tap("start", "list", "extra"),
                    optional,
                    tap("confirm", "detail", "result"),
                    tap("close", "result", "done"),
                ],
                Some(again_of(("start", "confirm"), 3, 0)),
            ),
            "reason=again_optional operation=show",
        ),
        (
            "an optional step right after the last",
            task_of(
                "list",
                "done",
                vec![
                    tap("start", "list", "detail"),
                    tap("confirm", "detail", "result"),
                    optional_after,
                    tap("close", "extra", "done"),
                ],
                Some(again_of(("start", "confirm"), 3, 0)),
            ),
            "reason=again_optional operation=show",
        ),
        (
            "a step leaving the block's page that declares a retry",
            task_of(
                "list",
                "done",
                retried,
                Some(again_of(("start", "confirm"), 3, 0)),
            ),
            "reason=again_retry operation=start",
        ),
        (
            "a step leaving another page with an intermediate page",
            task_of(
                "list",
                "done",
                intermediate,
                Some(again_of(("start", "confirm"), 3, 0)),
            ),
            "reason=again_transition operation=confirm",
        ),
        (
            "a step leaving another page that names the block's page as a loading page",
            task_of(
                "list",
                "done",
                loading,
                Some(again_of(("start", "confirm"), 3, 0)),
            ),
            "reason=again_loading operation=confirm",
        ),
        (
            "an adjustment of a step of the block before its last",
            with_adjustment("start"),
            "reason=again_spend operation=start",
        ),
        ("a loop beside it", looped, "reason=again_loop"),
        (
            "one round",
            blocked(again_of(("start", "confirm"), 1, 0)),
            "reason=again_rounds",
        ),
        (
            "eleven rounds",
            blocked(again_of(("start", "confirm"), 11, 0)),
            "reason=again_rounds",
        ),
        (
            "more than 1000 steps",
            task_of(
                "list",
                "detail",
                long,
                Some(again_of(("op_0", "op_100"), 10, 0)),
            ),
            "reason=again_rounds",
        ),
        (
            "a settle above a minute",
            blocked(again_of(("start", "confirm"), 3, 60_001)),
            "reason=again_settle",
        ),
    ];
    for (case, task, detail) in cases {
        let error = linear_admission(&task).expect_err(case);
        assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
        assert_eq!(error.detail(), Some(detail), "{case}");
    }
}

// Ruling test 6 (rulings A1 and A5), the whole admission: the declaration gate refuses a malformed
// `again` at its pointer (`resource_declaration_invalid`): an unknown member (`UnknownField`), a
// missing `settle_ms` (`MissingField`), a `first` that is no string (`InvalidType`), `at_most` 1
// and 11 and `settle_ms` 60001 (`InvalidValue`); a page-graph task that declares it is refused at
// admission (`contained_task_program_invalid`, `again requires linear_steps`). A package with
// `again` is no prerequisite, return-home, entry recovery or startup package (`linear_again`), and,
// with a reading mark, no recognition package (`reader_problem` `linear_again`); its most executed
// steps are the operations and the block again in each round after the first. The same path
// without it is each, and executes its three steps at most.
#[test]
fn again_6_the_declaration_gate_and_the_uses_refuse_a_package_with_again() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut task = again_task(3, 0);
        change(&mut task);
        task
    };
    let cases: Vec<(&str, Value, &str, ResourceDeclarationReason)> = vec![
        (
            "an unknown member",
            with(&|task: &mut Value| task["again"]["rounds"] = json!(3)),
            "/again/rounds",
            ResourceDeclarationReason::UnknownField,
        ),
        (
            "no settle",
            with(&|task: &mut Value| {
                task["again"]
                    .as_object_mut()
                    .expect("again")
                    .remove("settle_ms");
            }),
            "/again/settle_ms",
            ResourceDeclarationReason::MissingField,
        ),
        (
            "a first that is no string",
            with(&|task: &mut Value| task["again"]["first"] = json!(1)),
            "/again/first",
            ResourceDeclarationReason::InvalidType,
        ),
        (
            "one round",
            with(&|task: &mut Value| task["again"]["at_most"] = json!(1)),
            "/again/at_most",
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "eleven rounds",
            with(&|task: &mut Value| task["again"]["at_most"] = json!(11)),
            "/again/at_most",
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "a settle above a minute",
            with(&|task: &mut Value| task["again"]["settle_ms"] = json!(60_001)),
            "/again/settle_ms",
            ResourceDeclarationReason::InvalidValue,
        ),
    ];
    for (case, task, pointer, reason) in cases {
        let error = match load(&control(3), &task) {
            Ok(_) => panic!("{case}: admitted"),
            Err(error) => error,
        };
        assert_eq!(
            error.code().as_str(),
            SharedCode::ResourceDeclarationInvalid.as_str(),
            "{case}: {error}"
        );
        let issue = error
            .declaration_issue()
            .unwrap_or_else(|| panic!("{case}: the declaration issue"));
        assert_eq!(issue.field_path, pointer, "{case}");
        assert_eq!(issue.reason, reason, "{case}");
    }

    let mut page_graph = control(3);
    page_graph["execution_mode"] = json!("navigable_route");
    let error = match load(&page_graph, &again_task(3, 0)) {
        Ok(_) => panic!("a page graph with again: admitted"),
        Err(error) => error,
    };
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::ContainedTaskProgramInvalid.as_str(),
        "{error}"
    );
    assert_eq!(error.detail(), Some("again requires linear_steps"));

    let with_again = admitted("with again", &again_task(3, 0));
    assert_eq!(
        with_again.prerequisite_incompatibility(),
        Some("linear_again")
    );
    assert!(!with_again.is_entry_recovery_compatible());
    assert_eq!(with_again.startup_incompatibility(), Some("linear_again"));
    let descriptor = with_again.package_descriptor();
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::ReturnHome),
        Some("linear_again")
    );
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::Startup),
        Some("linear_again")
    );
    assert_eq!(with_again.maximum_executed_steps(), 7);

    let mark = json!([{
        "id": "stock", "fact_key": "resource.again_stock", "page_id": "list",
        "target_id": TEXT, "trim": "whitespace_v1",
        "value": {"type": "unsigned_integer", "min": 0, "max": 100000},
        "minimum_confidence_milli": 900, "valid_for_ms": 60000
    }]);
    let mappings = json!({"mappings": [{"outcome_key": "task_done",
                                        "effect": "no_designated_effect",
                                        "terminal_pages": ["done"]}]});
    let mut reader = again_task(3, 0);
    reader["resource_readings"] = mark.clone();
    reader["scheduling_outcome"] = mappings.clone();
    let reader = admitted("a reader with again", &reader);
    assert_eq!(
        reader.recognition_incompatibility(),
        Some(ReaderProblem::LinearAgain)
    );
    assert_eq!(
        reader
            .package_descriptor()
            .use_incompatibility(MaintenanceUse::Recognition),
        Some("linear_again")
    );

    let mut plain_reader = task_of("list", "done", path(), None);
    plain_reader["resource_readings"] = mark;
    plain_reader["scheduling_outcome"] = mappings;
    let plain_reader = admitted("a reader without again", &plain_reader);
    assert_eq!(plain_reader.recognition_incompatibility(), None);
    let without = admitted("without again", &task_of("list", "done", path(), None));
    assert_eq!(without.prerequisite_incompatibility(), None);
    assert!(without.is_entry_recovery_compatible());
    assert_eq!(without.startup_incompatibility(), None);
    assert_eq!(without.maximum_executed_steps(), 3);
}

// Ruling test 7: a package without `again` runs and records as a step plan ran before it. On the
// screens of a round that takes, the path without `again` and the path with it make the same three
// steps and the same three taps, with the same lines, and neither writes a row. On the screens of
// test 2 (the screen back on the list after `confirm`'s tap) the path without `again` fails as
// before: `page_confirmation_failed`, its detail naming `confirm` and one attempt with no list of
// awaited pages, the list being no page it awaits; the run makes no round again and writes no row.
#[test]
fn again_7_a_package_without_again_runs_and_records_as_before() {
    let without = admitted("without again", &task_of("list", "done", path(), None));
    let with_again = admitted("with again", &again_task(3, 0));
    let taking = || vec![shows(LIST), shows(DETAIL), shows(RESULT), shows(DONE)];
    let mut plain = Device::new(taking());
    let mut blocked = Device::new(taking());

    let plain_outcome = without
        .run(&mut plain)
        .unwrap_or_else(|error| panic!("without again: {error:?}"));
    let blocked_outcome = with_again
        .run(&mut blocked)
        .unwrap_or_else(|error| panic!("with again: {error:?}"));

    assert_eq!(plain_outcome, completed(DONE_PAGE, 3));
    assert_eq!(blocked_outcome, plain_outcome);
    assert_eq!(step_lines(&plain), lines_of(&[START, CONFIRM, CLOSE]));
    assert_eq!(step_lines(&blocked), step_lines(&plain));
    assert_eq!(plain.script.inputs(), blocked.script.inputs());
    assert!(plain.rows().is_empty() && blocked.rows().is_empty());

    let mut device = Device::new(vec![
        shows(LIST),
        shows(DETAIL),
        shows(LIST),
        shows(DETAIL),
        shows(RESULT),
        shows(DONE),
    ]);
    let error = failed("back on the list without again", without.run(&mut device));
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::PageConfirmationFailed.as_str(),
        "{error}"
    );
    assert_eq!(
        error.detail(),
        Some(
            "operation=confirm attempts=1 after_page=<unrecognized> hit_error_page=false \
             transition=none"
        )
    );
    assert_eq!(device.script.inputs().len(), 2);
    assert!(device.rows().is_empty());
}

// Fix round 1, test 1 (the review's first point): after the settle the run awaits the block's page
// within the step timeout, as the entry is awaited, and not on one frame. `confirm` sends the
// screen back to the list, which passes on the first frame after its tap: the round did not take.
// The run waits `settle_ms` (1 s); the first frame after it shows another page (`extra`, a dialog
// over the list, say), on which the list does not pass, and the next one the list again. The run
// goes through the block again from that frame and the second round takes: Completed after five
// steps and five taps, one row (`confirm`, round 1 of 3), the one pause of 1 s, and three frames
// after `confirm`'s tap (the list, the other page, the list).
#[test]
fn again_fix1_1_another_page_after_the_settle_is_waited_through_and_the_round_goes_again() {
    let prepared = admitted("the block", &again_task(3, 1_000));
    let mut device = Device::new(vec![
        shows(LIST),
        shows(DETAIL),
        vec![plain(LIST), plain(EXTRA), plain(LIST)],
        shows(DETAIL),
        shows(RESULT),
        shows(DONE),
    ]);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 5));
    assert_eq!(
        step_lines(&device),
        lines_of(&[START, CONFIRM_BACK, START, CONFIRM, CLOSE])
    );
    assert_eq!(device.script.inputs().len(), 5);
    assert_eq!(
        device.rows(),
        [(NOT_TAKEN.to_owned(), values("confirm", 1, 3))]
    );
    let settle = Duration::from_millis(1_000);
    assert_eq!(
        device
            .script
            .pauses()
            .iter()
            .filter(|pause| **pause == settle)
            .count(),
        1,
        "{:?}",
        device.script.pauses()
    );
    assert_eq!(
        device.script.captures_after(2),
        3,
        "the frame the list passed on, the other page's after the settle, then the list"
    );
}

// Fix round 1, test 2 (the review's first point): after the settle the block's page does not come
// back within the step timeout. The screen after `confirm`'s tap shows the list once (the round
// did not take), then another page on every frame. The run waits `settle_ms` (1 s), awaits the
// list through frame after frame of the other page for the step timeout (5 s), and ends with
// `contained_task_page_unknown`, detail `page=neutral/list`: no step after `confirm` starts, two
// taps, the one row of the round (`confirm`, round 1 of 3), and more than one frame after the
// settle.
#[test]
fn again_fix1_2_the_blocks_page_not_back_within_the_step_timeout_ends_with_page_unknown() {
    let prepared = admitted("the block", &again_task(3, 1_000));
    let mut device = Device::new(vec![
        shows(LIST),
        shows(DETAIL),
        vec![plain(LIST), plain(EXTRA)],
    ]);

    let error = failed("the list not back", prepared.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        SharedCode::ContainedTaskPageUnknown.as_str(),
        "{error}"
    );
    let detail = format!("page={LIST_PAGE}");
    assert_eq!(error.detail(), Some(detail.as_str()));
    assert_eq!(step_lines(&device), lines_of(&[START, CONFIRM_BACK]));
    assert_eq!(device.script.inputs().len(), 2);
    assert_eq!(
        device.rows(),
        [(NOT_TAKEN.to_owned(), values("confirm", 1, 3))]
    );
    assert!(
        device.script.captures_after(2) > 2,
        "the other page's frames awaited through: {}",
        device.script.captures_after(2)
    );
}

// Fix round 1, test 3 (the review's second point): linear admission holds `settle_ms` below the
// task timeout, as a retry's interval is held to it. Under a task timeout of 10 s a settle of 10 s
// is refused (`contained_task_linear_invalid`, `reason=again_settle`), and so is one above it; one
// of 9.999 s is admitted.
#[test]
fn again_fix1_3_a_settle_not_below_the_task_timeout_is_refused() {
    let timeout_ms = 10_000;
    linear_admission_within(&again_task(3, timeout_ms - 1), timeout_ms)
        .expect("a settle below the task timeout");
    for settle_ms in [timeout_ms, timeout_ms + 1] {
        let error = linear_admission_within(&again_task(3, settle_ms), timeout_ms)
            .expect_err("a settle not below the task timeout");
        assert_eq!(
            error.code().as_str(),
            LINEAR_INVALID,
            "{settle_ms}: {error}"
        );
        assert_eq!(error.detail(), Some("reason=again_settle"), "{settle_ms}");
    }
}
