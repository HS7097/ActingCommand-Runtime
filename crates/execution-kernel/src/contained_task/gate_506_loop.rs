// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S1 (0.12.106; register §1.564; contracts/linear-steps.md, "A bounded loop"; the
// coordinator's rulings 1 to 10 in the work order of board #506, not the owner's words): the entry
// task of a `linear_steps` package may declare one `loop` over a contiguous body of its operations,
// `first` to `last`, which leaves the loop page and comes back to it. Its rounds in effect are
// decided once, before the first capture: a policy dispatch that carries `run_cap` makes the lesser
// of it and `at_most`, one whose `spend_bounded` is false `at_most`, any other policy dispatch one
// round, a run without a dispatch `at_most`. Each round is decided on its own frame: before a round
// after the first, a task budget below `round_ms` ends the loop; then `continue` on the frame the
// first operation decides on, then a select `first`'s own decision. A condition read and not
// holding ends the loop; one that cannot be judged fails the run before the round's first input.
// Every end goes to the operation after `last`, on the frame it was decided on, and is told to the
// runtime as an info outcome (`contained_task_loop_*`).
//
// Every expected value comes from those rulings and the package values below, never from the code.
// The packages are synthetic `neutral` packages admitted by the kernel's whole admission
// (`PreparedContainedTask::load_with_vision_provider`, the declaration gate included), or by linear
// admission alone for its reasons. A frame is 7 x 1: pixel 0 names the page (home, list, detail,
// extra, done), pixel 1 is the "can buy" mark (green) and the select step's guard, pixel 2 a text
// code an OCR target reads, pixels 3-4 and 5-6 two cards (a name code and an open mark), K1's
// fixed slots (`gate_463_k1`). A scripted OCR provider reads the text of the code in the pixel its
// region starts on, and fails for one code. The click path taps from home into the list (`open`),
// from the list into the detail page (`buy`, the loop's first), back to the list (`ok`, its last)
// and from the list to done (`close`). The runs play scripted frames on the kernel's scripted clock
// (EXEC-I4): the device shows `screens[n]` after `n` inputs, each segment's last frame repeating;
// the runtime around it answers the run's fact snapshot as the host does, says whether a policy
// dispatched the run, and keeps every end of the loop it is told.
//
// Workflow #506 S2 (0.12.108; register §1.570; contracts/linear-steps.md, "What a round reads"; the
// coordinator's rulings 1 to 7 in the work order of board #506), at the end of this file: a loop
// whose select `first` names the list's balance mark in `reads` decides each round, and every
// select of its body, by the balance read on the frame that select's layout is projected on, in
// place of the store's record of the key; a mark that gives no reading makes the key unknown. The
// provider reads a code past its words as its own number, a balance or a card's price.

use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::*;
use actingcommand_contract::{
    FactContent, FactRecord, FactScope, FactValue, InstanceFactContext, InstanceFactSnapshot,
    MaintenanceUse, ReaderProblem, ResourceDeclarationReason, TaskSelectionOutcome,
};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrExecutionProviderKind, OcrProviderObservation,
    OcrProviderRequest, OcrProviderResult, OcrProviderTextBlock, VisionProviderError,
    VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

// Workflow #522 BOOK-B4b-1: how a package makes the turns its run is told to make, on this file's
// device, pack and paths.
#[path = "gate_522_book_b4b1.rs"]
mod gate_522_book_b4b1;

const LINEAR_INVALID: &str = ExecutionKernelCode::ContainedTaskLinearInvalid.as_str();
const NOT_MET: &str = ExecutionKernelCode::ContainedTaskLoopConditionNotMet.as_str();
const REACHED: &str = ExecutionKernelCode::ContainedTaskLoopRoundsReached.as_str();
const TIME_SHORT: &str = ExecutionKernelCode::ContainedTaskLoopTimeShort.as_str();
const UNRESOLVED: &str = ExecutionKernelCode::ContainedTaskLoopConditionUnresolved.as_str();
// Workflow #506 S2, fix round 1: the row of a round's readings.
const ROUND_READ: &str = ExecutionKernelCode::ContainedTaskLoopRoundRead.as_str();

const WIDTH: u32 = 7;
const STEP_MS: u64 = 5_000;
const ARRIVAL_MS: u64 = 1_000;
const TASK_MS: u64 = 60_000;
const ROUND_MS: u64 = 1_000;
const NOW_UNIX_MS: u64 = 1_000_000;
const INSTANCE: &str = "neutral.instance";
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
// The schedule values a policy dispatch hands its run (SS-6; and slice S3's, which this build only
// reads).
const RUN_CAP: &str = "run_cap";
const SPEND_BOUNDED: &str = "spend_bounded";
const RUN_CAP_KEY: &str = "session.dispatch.schedule.run_cap";
// The detector pages.
const HOME_PAGE: &str = "neutral/home";
const LIST_PAGE: &str = "neutral/list";
const DETAIL_PAGE: &str = "neutral/detail";
const EXTRA_PAGE: &str = "neutral/extra";
const DONE_PAGE: &str = "neutral/done";
// The targets a loop's `continue` names: the mark (a colour) and the text code (an OCR read).
const MARK: &str = "mark/can_buy";
const TEXT: &str = "text/can_buy";

const HOME: [u8; 3] = [255, 0, 255];
const LIST: [u8; 3] = [255, 0, 0];
const DETAIL: [u8; 3] = [0, 0, 255];
const EXTRA: [u8; 3] = [0, 255, 255];
const DONE: [u8; 3] = [255, 255, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLACK: [u8; 3] = [0, 0, 0];
// The codes a name or text pixel shows, and the text each one reads as; `FAILING` makes the
// provider fail.
const UNREAD: u8 = 0;
const ALPHA: u8 = 1;
const BRAVO: u8 = 2;
const YES: u8 = 3;
// Workflow #506 S2, fix round 1: a balance and its capacity, as a `current_capacity` text.
const THIRTY_OF_FIFTY: u8 = 4;
const FAILING: u8 = 9;
const TEXTS: [&str; 5] = ["", "alpha", "bravo", "yes", "30/50"];

type RunResult = Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>;
// One step of a run's records: its operation, the page it starts on and the page it finishes on
// after its tap, or `None` where it made no input and finished on the page it started on.
type Step = (&'static str, &'static str, Option<&'static str>);

const OPEN: Step = ("open", HOME_PAGE, Some(LIST_PAGE));
const BUY: Step = ("buy", LIST_PAGE, Some(DETAIL_PAGE));
const OK: Step = ("ok", DETAIL_PAGE, Some(LIST_PAGE));
const BUY_NOT_MET: Step = ("buy", LIST_PAGE, None);
const CLOSE: Step = ("close", LIST_PAGE, Some(DONE_PAGE));

// Reads the text of the code in the pixel its region starts on, at confidence 0.99 (an unread code
// gives no text and no confidence); `FAILING` fails as a provider that is unavailable does.
#[derive(Debug)]
struct Shown;

impl VisionProvider for Shown {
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
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        let pixel = usize::try_from(request.region.x).expect("a region on the frame") * 3;
        let code = request.frame.rgb8_pixels[pixel];
        if code == FAILING {
            return Err(VisionProviderError::new(
                VisionProviderErrorCode::Unavailable,
                "the scripted provider fails on this code",
            ));
        }
        // Workflow #506 S2: a code past the words reads as its own number.
        let text = TEXTS
            .get(usize::from(code))
            .map_or_else(|| code.to_string(), |word| (*word).to_owned());
        let (blocks, confidence) = if text.is_empty() {
            (Vec::new(), None)
        } else {
            (
                vec![OcrProviderTextBlock {
                    text: text.clone(),
                    rect: request.region,
                    confidence: Some(0.99),
                }],
                Some(0.99),
            )
        };
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text,
            blocks,
            confidence,
            detection: None,
        })
    }

    // Workflow #506 S2, fix round 2: a reading mark's target is read with the evidence of the
    // read (`RecognitionEvaluator::evaluate_ocr_observation`, which the round and the run's end
    // both judge by, refuses an observation without it, and `judge_resource_reading` then gives
    // `provider_failed`): the same answer as `read_text`, with the evidence of one CPU read of the
    // request's model, as the reading gates' providers give it (`gate_390_read1`'s
    // `ShownFractions`, `gate_384_d2s2`'s `PageNumbers`).
    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderObservation, VisionProviderError> {
        let result = self.read_text(request)?;
        Ok(OcrProviderObservation {
            result,
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: "reading-ocr".to_owned(),
                session_id: "reading-session".to_owned(),
                session_generation: 1,
                requested_provider: OcrExecutionProviderKind::Cpu,
                resolved_provider: OcrExecutionProviderKind::Cpu,
                requested_cuda_ordinal: None,
                requested_cuda_identity: None,
                resolved_cuda_ordinal: None,
                resolved_cuda_identity: None,
                provider_implementation: "fixture-ocr".to_owned(),
                provider_binary_sha256: "b".repeat(64),
                runtime_version: "fixture-runtime".to_owned(),
                model_ref: request.model_ref.to_owned(),
                model_sha256: request.model_sha256.to_owned(),
                cpu_ep_registered: true,
                cpu_fallback_disabled: false,
                fallback_forbidden: true,
                fallback_observed: None,
                complete: true,
            }),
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

// One screen: the page's colour, the mark shown or not, the text code, then each card's name code
// and open mark.
fn screen(
    page: [u8; 3],
    (mark, text): (bool, u8),
    first: (u8, bool),
    second: (u8, bool),
) -> ScriptedFrame {
    let lit = |shown: bool| if shown { GREEN } else { BLACK };
    ScriptedFrame::rgb(
        WIDTH,
        1,
        &[
            page,
            lit(mark),
            [text, 0, 0],
            [first.0, 0, 0],
            lit(first.1),
            [second.0, 0, 0],
            lit(second.1),
        ],
    )
}

// A screen of `page` with nothing else on it.
fn plain(page: [u8; 3]) -> ScriptedFrame {
    screen(page, (false, UNREAD), (UNREAD, false), (UNREAD, false))
}

// The list (the loop page) with the mark shown or not, its text reading `yes`.
fn shop(mark: bool) -> ScriptedFrame {
    screen(LIST, (mark, YES), (UNREAD, false), (UNREAD, false))
}

// The list with its two cards, the mark shown (the select step's guard).
fn cards(first: (u8, bool), second: (u8, bool)) -> ScriptedFrame {
    screen(LIST, (true, YES), first, second)
}

// The click path's screens: home, then `rounds` times the list with the mark and the detail page,
// then `last` (the list the next round starts on), then done.
fn bought(rounds: usize, last: ScriptedFrame) -> Vec<Vec<ScriptedFrame>> {
    let mut screens = vec![vec![plain(HOME)]];
    for _ in 0..rounds {
        screens.push(vec![shop(true)]);
        screens.push(vec![plain(DETAIL)]);
    }
    screens.push(vec![last]);
    screens.push(vec![plain(DONE)]);
    screens
}

// The linear control of a path of `max_steps` operations.
fn control(max_steps: usize) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.linear.loop",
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

// The loop from `first` to `last`, `at_most` rounds of `round_ms`, with `continue` `present` of
// `condition` where one is given.
fn loop_of(
    (first, last): (&str, &str),
    at_most: u32,
    round_ms: u64,
    condition: Option<&str>,
) -> Value {
    let mut declared = json!({"first": first, "last": last,
                              "rounds": {"at_most": at_most}, "round_ms": round_ms});
    if let Some(target) = condition {
        declared["continue"] = json!({"present": target});
    }
    declared
}

// A task from home to `target` over `operations`, with `linear_loop` as its `loop` where given.
fn task(target: &str, operations: Vec<Value>, linear_loop: Option<Value>) -> Value {
    let max_steps = operations.len();
    let mut task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": 1},
        "entry_page": "home",
        "target_page": target,
        "max_steps": max_steps,
        "operations": operations
    });
    if let Some(declared) = linear_loop {
        task["loop"] = declared;
    }
    task
}

// The click path: `open`, `buy`, `ok`, `close`.
fn click_path() -> Vec<Value> {
    vec![
        tap("open", "home", "list"),
        tap("buy", "list", "detail"),
        tap("ok", "detail", "list"),
        tap("close", "list", "done"),
    ]
}

// The click path with its loop from `buy` to `ok`, `at_most` rounds of `round_ms`, while
// `condition` is present.
fn click_task(at_most: u32, round_ms: u64, condition: &str) -> Value {
    task(
        "done",
        click_path(),
        Some(loop_of(("buy", "ok"), at_most, round_ms, Some(condition))),
    )
}

// The list's two cards as fixed slots (K1's), each reading the business identity `member` of its
// name and whether it is `open`.
fn cards_layout() -> Value {
    let slot = |x: u32, name: &str, open: &str| {
        json!({"rect": {"x": x, "y": 0, "width": 2, "height": 1},
               "click": {"x": x, "y": 0, "width": 2, "height": 1},
               "targets": {"member": name, "open": open}})
    };
    json!({
        "id": "layout/cards", "page_id": LIST_PAGE, "kind": "fixed_slots",
        "features": [
            {"name": "member", "value": "identity", "identity": {
                "entries": [{"id": "member-a", "aliases": ["alpha"]},
                            {"id": "member-b", "aliases": ["bravo"]}],
                "recognition": {"kind": "ocr_aliases", "max_distance": 1, "minimum_margin": 1,
                                "minimum_confidence_milli": 800}}},
            {"name": "open", "value": "passed"}
        ],
        "slots": [slot(3, "card/first_name", "card/first_open"),
                  slot(5, "card/second_name", "card/second_open")]
    })
}

// K1's member set over the cards: every open card is a member, of equal score, `none_allowed`, the
// lowest candidate ID first.
fn member_policy() -> Value {
    json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "cards",
        "applies_to": {
            "candidate_layout_id": "layout/cards",
            "outcome_keys": {"selected": "card_selected", "empty": "card_empty",
                             "insufficient": "card_insufficient",
                             "ambiguous": "card_ambiguous", "unknown": "card_unknown"}
        },
        "fields": [
            {"name": "member",
             "value_type": {"type": "enum_string", "allowed": ["member-a", "member-b"]}},
            {"name": "open", "value_type": {"type": "boolean"}}
        ],
        "facts": [],
        "gates": [{"gate_id": "open",
                   "predicate": {"kind": "boolean_equals",
                                 "value": {"source": "field", "field": "open"},
                                 "expected": true},
                   "on_unknown": {"kind": "drop_candidate"}}],
        "scoring": [],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    })
}

// The select step `pick` (K1's): from the list, guarded by the mark, it taps the chosen card into
// the detail page.
fn pick() -> Value {
    json!({
        "id": "pick", "from": "list", "to": "detail",
        "expect_after": {"page_id": "detail", "timeout_ms": ARRIVAL_MS},
        "guard": {"page_id": "list", "target_id": MARK,
                  "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                  "color_probe": MARK},
        "select": {"layout_id": "layout/cards", "policy": {"path": "policies/select.json"}}
    })
}

// The select path, `open`, `pick`, `ok`, `close`, with its loop from `pick` to `ok`, `at_most`
// rounds and no `continue`: the select step's decision is the round's condition.
fn select_task(at_most: u32) -> Value {
    let mut task = task(
        "done",
        vec![
            tap("open", "home", "list"),
            pick(),
            tap("ok", "detail", "list"),
            tap("close", "list", "done"),
        ],
        Some(loop_of(("pick", "ok"), at_most, ROUND_MS, None)),
    );
    task["candidate_layouts"] = json!([cards_layout()]);
    task
}

// The page set: home, list, detail, extra and done, each told by pixel 0.
fn pages() -> Value {
    let pages = ["home", "list", "detail", "extra", "done"].map(|page| {
        json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
               "optional": [], "forbidden": []})
    });
    json!({"schema_version": "0.3", "pages": pages})
}

// The recognition pack: the pages' colours on pixel 0, the mark on pixel 1, the text on pixel 2,
// each card's name (OCR) and open mark, and the task's candidate layouts where it declares some.
fn pack(layouts: Option<&Value>) -> Value {
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let text = |id: &str, x: u32, expected: &str, minimum: f64| {
        json!({"type": "ocr", "id": id, "region": {"x": x, "y": 0, "width": 1, "height": 1},
               "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
               "expected": [expected], "case_sensitive": false, "minimum_confidence": minimum,
               "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256})
    };
    let mut pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/home", 0, HOME),
            colour("page/list", 0, LIST),
            colour("page/detail", 0, DETAIL),
            colour("page/extra", 0, EXTRA),
            colour("page/done", 0, DONE),
            colour(MARK, 1, GREEN),
            text(TEXT, 2, "yes", 0.9),
            text("card/first_name", 3, "0", 0.0),
            colour("card/first_open", 4, GREEN),
            text("card/second_name", 5, "0", 0.0),
            colour("card/second_open", 6, GREEN)
        ]
    });
    if let Some(layouts) = layouts {
        pack["candidate_layouts"] = layouts.clone();
    }
    pack
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

// The package of `task` under `control`, with K1's member policy where the task declares
// candidate layouts.
fn package(control: &Value, task: &Value) -> Vec<u8> {
    package_with(control, task, &member_policy())
}

// The package of `task` under `control`, with `policy` as its select step's policy where the task
// declares candidate layouts (fix round 1).
fn package_with(control: &Value, task: &Value, policy: &Value) -> Vec<u8> {
    package_with_policies(control, task, &[("select", policy)])
}

// Workflow #506 S2: the package of `task` under `control`, with each of `policies` as the document
// `policies/<name>.json` of its task where the task declares candidate layouts.
fn package_with_policies(control: &Value, task: &Value, policies: &[(&str, &Value)]) -> Vec<u8> {
    let layouts = task.get("candidate_layouts");
    let mut entries = vec![
        ("control.json".to_owned(), bytes(control)),
        (
            "resources/manifest.json".to_owned(),
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        (
            "resources/operations/task/task.json".to_owned(),
            bytes(task),
        ),
        (
            "resources/recognition/neutral.test.pack.json".to_owned(),
            bytes(&pack(layouts)),
        ),
        (
            "resources/recognition/neutral.test.pages.json".to_owned(),
            bytes(&pages()),
        ),
    ];
    if layouts.is_some() {
        for (name, policy) in policies {
            entries.push((
                format!("resources/operations/task/policies/{name}.json"),
                bytes(policy),
            ));
        }
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

// The package as contained task admission prepares it, with the scripted OCR provider, or its
// refusal.
fn load(control: &Value, task: &Value) -> Result<PreparedContainedTask, ContainedTaskError> {
    PreparedContainedTask::load_with_vision_provider(
        INSTANCE,
        &package(control, task),
        Arc::new(Shown),
    )
}

fn admitted(case: &str, task: &Value) -> PreparedContainedTask {
    let operations = task["operations"].as_array().map_or(0, Vec::len);
    load(&control(operations), task).unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// The step plan of `task` as linear admission reads it: its refusal, if any.
fn linear_admission(task: &Value) -> Result<(), ContainedTaskError> {
    let operations = task["operations"].as_array().map_or(0, Vec::len);
    let control = parse_task_control_declaration(control(operations)).expect("a valid control");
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

// The records of the run's fact snapshot as the host overlays a policy dispatch's schedule values
// `schedule` on the instance's records (`RunParameters::overlay`), here on none.
fn dispatched(
    package: &PreparedContainedTask,
    schedule: Vec<(&str, FactValue)>,
) -> Vec<FactRecord> {
    let mut snapshot = InstanceFactSnapshot {
        snapshot_id: "snapshot:506".to_owned(),
        ledger_position: 1,
        context: InstanceFactContext {
            instance_id: INSTANCE.to_owned(),
            server_id: "test".to_owned(),
            game_id: "neutral".to_owned(),
        },
        records: Vec::new(),
    };
    package
        .dispatched_run_parameters(Vec::new(), NOW_UNIX_MS - 1_000)
        .with_dispatch_schedule(
            schedule
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
            NOW_UNIX_MS - 1_000,
        )
        .overlay(&mut snapshot, NOW_UNIX_MS);
    snapshot.records
}

// The scripted device behind a runtime that answers the run's fact snapshot as the host does
// (`records` on the run's instance at `NOW_UNIX_MS`), says whether a policy dispatched the run
// (`policy`), counts how often the snapshot was asked for and keeps each end of the loop it is told.
// Workflow #506 S2, fix round 1: and each row of a round's readings it is told, with the number of
// inputs made when it was told.
// Workflow #506 S4: and, for each input it is sent, how many effect intents the run had recorded by
// then.
struct Device {
    script: ScriptedRuntime,
    policy: bool,
    records: Vec<FactRecord>,
    fact_reads: usize,
    exits: Vec<Outcome>,
    rounds: Vec<(usize, Outcome)>,
    intents_at_input: Vec<usize>,
}

impl Device {
    // A run without a dispatch.
    fn direct(screens: Vec<Vec<ScriptedFrame>>) -> Self {
        Self {
            script: ScriptedRuntime::new(screens),
            policy: false,
            records: Vec::new(),
            fact_reads: 0,
            exits: Vec::new(),
            rounds: Vec::new(),
            intents_at_input: Vec::new(),
        }
    }

    // A policy dispatch's run, its snapshot holding `records`.
    fn dispatched(screens: Vec<Vec<ScriptedFrame>>, records: Vec<FactRecord>) -> Self {
        Self {
            policy: true,
            records,
            ..Self::direct(screens)
        }
    }

    // Each end of the loop: its code and its values.
    fn ends(&self) -> Vec<(String, Value)> {
        self.exits
            .iter()
            .map(|outcome| {
                (
                    outcome.code().as_str().to_owned(),
                    Value::Object(outcome.values().clone()),
                )
            })
            .collect()
    }

    // Each decision record of a select step: its step index and its result.
    fn decisions(&self) -> Vec<(u32, TaskSelectionOutcome)> {
        self.script
            .traces()
            .iter()
            .filter_map(|trace| match trace {
                ContainedTaskTrace::SelectionEvaluated {
                    step_index,
                    selection,
                    ..
                } => Some((*step_index, selection.selection_result.clone())),
                _ => None,
            })
            .collect()
    }

    // Each `StepFinished`: its step index, its operation and its page.
    fn finished(&self) -> Vec<(u32, &str, &str)> {
        self.script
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
}

impl ContainedTaskRuntime for Device {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        self.script.capture()
    }

    fn selection_state(
        &mut self,
        request: SelectionStateRequest,
    ) -> Result<SelectionState, Self::Error> {
        self.fact_reads += 1;
        Ok(SelectionState::Snapshot {
            snapshot: InstanceFactSnapshot {
                snapshot_id: "snapshot:506".to_owned(),
                ledger_position: 1,
                context: InstanceFactContext {
                    instance_id: INSTANCE.to_owned(),
                    server_id: request.server,
                    game_id: request.game,
                },
                records: self.records.clone(),
            },
            now_unix_ms: NOW_UNIX_MS,
        })
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        // Workflow #506 S4: the effect intents on record when this input is sent.
        let intents = self
            .script
            .traces()
            .iter()
            .filter(|trace| matches!(trace, ContainedTaskTrace::EffectIntent { .. }))
            .count();
        self.intents_at_input.push(intents);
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

    fn policy_dispatch(&self) -> bool {
        self.policy
    }

    fn record_loop_exit(&mut self, outcome: Outcome) -> Result<(), Self::Error> {
        self.exits.push(outcome);
        Ok(())
    }

    // Workflow #506 S2, fix round 1: a round's row, with the inputs the run had made by then.
    fn record_loop_round(&mut self, outcome: Outcome) -> Result<(), Self::Error> {
        self.rounds.push((self.script.inputs().len(), outcome));
        Ok(())
    }

    // Fix round 1: the run's own time left, as the scripted runtime is given it (none unless a
    // test gives one).
    fn run_time_left(&mut self) -> Option<Duration> {
        self.script.run_time_left()
    }
}

// What the run's records show of its steps, by the members the step and effect records carry, one
// line each in order (LR-1's lines): a step's start (its index, its operation and its page), each
// effect intent (the input as its JSON, whether it was drawn, the guard it was decided under), each
// effect completion, and a step's end on the page that passed.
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
                sampling,
                guard,
            } => Some(format!(
                "effect_intent {step_index} {operation_label} {} sampling={} guard={}",
                serde_json::to_string(action).expect("the input as JSON"),
                if sampling.is_some() { "drawn" } else { "none" },
                if matches!(guard, ContainedTaskGuardOutcome::TrustedCoordinate) {
                    "trusted_coordinate"
                } else {
                    "evaluated"
                }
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

// The lines of `steps`, step `n` the `n`-th of them: a trusted tap at pixel 0 from its page and
// its end on the page it reached, or its end on its own page with no input.
fn lines_of(steps: &[Step]) -> Vec<String> {
    let mut lines = Vec::new();
    for (index, (operation, from, to)) in steps.iter().enumerate() {
        lines.push(format!("step_started {index} {operation} {from}"));
        match to {
            Some(to) => {
                lines.push(format!(
                    r#"effect_intent {index} {operation} {{"kind":"tap","x":0,"y":0}} sampling=none guard=trusted_coordinate"#
                ));
                lines.push(format!("effect_completed {index} {operation}"));
                lines.push(format!("step_finished {index} {operation} {to}"));
            }
            None => lines.push(format!("step_finished {index} {operation} {from}")),
        }
    }
    lines
}

// The steps of the click path that made `rounds` rounds and then ended its loop at the start of
// the next one, with no input (`not_met`) or before it.
fn click_steps(rounds: usize, not_met: bool) -> Vec<Step> {
    let mut steps = vec![OPEN];
    for _ in 0..rounds {
        steps.extend([BUY, OK]);
    }
    if not_met {
        steps.push(BUY_NOT_MET);
    }
    steps.push(CLOSE);
    steps
}

// An end of the loop: its code and the values each end carries.
fn end(code: &str, made: u32, limit: u32, source: &str) -> (String, Value) {
    (
        code.to_owned(),
        json!({"pack_operation_id": "buy", "page_id": LIST_PAGE, "count": made,
               "limit_count": limit, "rounds_source": source}),
    )
}

// Rulings 2, 3 (a run without a dispatch), 5 and 6, records per round: a direct run of the click
// path with `at_most` 5 buys three rounds while the mark shows. On the list the fourth round starts
// on, the mark is gone: `buy` starts there, judges `continue` on that frame, makes no input and
// finishes on the list; the loop ends with `contained_task_loop_condition_not_met` (three rounds
// made of five, `requested`) and `close` decides on that frame. Every operation of every round has
// its own step index, start, effect intent and completion and end, the steps of every round
// counted: Completed on done after nine steps and eight inputs, no fact read.
#[test]
fn loop_three_rounds_then_the_condition_not_met_ends_the_loop_and_every_round_is_recorded() {
    let prepared = admitted("the click loop", &click_task(5, ROUND_MS, MARK));
    let mut device = Device::direct(bought(3, shop(false)));

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 9));
    assert_eq!(step_lines(&device), lines_of(&click_steps(3, true)));
    assert_eq!(
        device.script.inputs().len(),
        8,
        "{:?}",
        device.script.inputs()
    );
    assert_eq!(device.ends(), [end(NOT_MET, 3, 5, "requested")]);
    assert_eq!(device.fact_reads, 0);
}

// Ruling 3, the row `run_cap`: a policy dispatch that hands `run_cap` 2 makes two of the five rounds
// asked for, the mark showing all along: after the second round the loop ends with
// `contained_task_loop_rounds_reached` (2 of 2, `run_cap`) before any step of a third, and `close`
// runs: six steps, six inputs, one fact read.
#[test]
fn loop_a_run_cap_below_at_most_makes_that_many_rounds() {
    let prepared = admitted("the click loop", &click_task(5, ROUND_MS, MARK));
    let records = dispatched(&prepared, vec![(RUN_CAP, FactValue::Integer(2))]);
    let mut device = Device::dispatched(bought(2, shop(true)), records);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 6));
    assert_eq!(step_lines(&device), lines_of(&click_steps(2, false)));
    assert_eq!(device.script.inputs().len(), 6);
    assert_eq!(device.ends(), [end(REACHED, 2, 2, "run_cap")]);
    assert_eq!(device.fact_reads, 1);
}

// Ruling 3, the row `run_cap` at 0: no round is made; the loop ends before `buy` ever starts, and
// `close` decides on the frame `open` arrived on: two steps, two inputs.
#[test]
fn loop_a_run_cap_of_zero_makes_no_round() {
    let prepared = admitted("the click loop", &click_task(5, ROUND_MS, MARK));
    let records = dispatched(&prepared, vec![(RUN_CAP, FactValue::Integer(0))]);
    let mut device = Device::dispatched(bought(0, shop(true)), records);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 2));
    assert_eq!(step_lines(&device), lines_of(&[OPEN, CLOSE]));
    assert_eq!(device.script.inputs().len(), 2);
    assert_eq!(device.ends(), [end(REACHED, 0, 0, "run_cap")]);
}

// Ruling 3, the row `one_run`: a policy dispatch that carries neither `run_cap` nor
// `spend_bounded` makes one round, whatever `at_most` asks: four steps, `one_run`.
#[test]
fn loop_a_dispatch_without_run_cap_makes_one_round() {
    let prepared = admitted("the click loop", &click_task(5, ROUND_MS, MARK));
    let mut device = Device::dispatched(bought(1, shop(true)), Vec::new());

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 4));
    assert_eq!(step_lines(&device), lines_of(&click_steps(1, false)));
    assert_eq!(device.ends(), [end(REACHED, 1, 1, "one_run")]);
    assert_eq!(device.fact_reads, 1);
}

// Ruling 4, the row `requested`: a run without a dispatch makes `at_most` rounds, three, the mark
// showing all along, and reads no fact: eight steps, `requested`.
#[test]
fn loop_a_run_without_a_dispatch_makes_at_most_rounds() {
    let prepared = admitted("the click loop", &click_task(3, ROUND_MS, MARK));
    let mut device = Device::direct(bought(3, shop(true)));

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 8));
    assert_eq!(step_lines(&device), lines_of(&click_steps(3, false)));
    assert_eq!(device.ends(), [end(REACHED, 3, 3, "requested")]);
    assert_eq!(device.fact_reads, 0);
}

// Ruling 3, the row `unbounded`: a policy dispatch whose snapshot holds `spend_bounded` false and no
// `run_cap` makes `at_most` rounds (`unbounded`); one that holds it true makes one round, as one
// that holds nothing (`one_run`): the value changes nothing there.
#[test]
fn loop_spend_bounded_false_makes_at_most_rounds_and_true_changes_nothing() {
    let prepared = admitted("the click loop", &click_task(3, ROUND_MS, MARK));
    for (bounded, rounds, source) in [(false, 3, "unbounded"), (true, 1, "one_run")] {
        let records = dispatched(
            &prepared,
            vec![(SPEND_BOUNDED, FactValue::Boolean(bounded))],
        );
        let mut device = Device::dispatched(bought(rounds, shop(true)), records);

        let outcome = prepared.run(&mut device).unwrap_or_else(|error| {
            panic!("spend_bounded {bounded}: expected a normal end, got {error:?}")
        });

        let made = u32::try_from(rounds).expect("rounds");
        assert_eq!(
            outcome,
            completed(DONE_PAGE, 2 + 2 * made),
            "spend_bounded {bounded}"
        );
        assert_eq!(
            step_lines(&device),
            lines_of(&click_steps(rounds, false)),
            "spend_bounded {bounded}"
        );
        assert_eq!(
            device.ends(),
            [end(REACHED, made, made, source)],
            "spend_bounded {bounded}"
        );
    }
}

// Ruling 2: `continue` names the OCR text, which reads `yes` on the list of the first round; on the
// list of the second, the provider fails. `buy` starts there and the run fails with
// `contained_task_loop_condition_unresolved` before the round's effect intent, naming `buy`, the
// list, one round made of five, `requested` and the target's reason
// (`contained_task_vision_provider_failed`): three inputs, the first round's alone after `open`.
#[test]
fn loop_an_unresolved_condition_fails_the_run_before_the_rounds_first_input() {
    let prepared = admitted("the text loop", &click_task(5, ROUND_MS, TEXT));
    let failing = screen(LIST, (true, FAILING), (UNREAD, false), (UNREAD, false));
    let mut device = Device::direct(bought(1, failing));

    let error = failed("an unread condition", prepared.run(&mut device));

    assert_eq!(error.code().as_str(), UNRESOLVED, "{error}");
    assert_eq!(
        Value::Object(error.outcome().values().clone()),
        json!({"pack_operation_id": "buy", "page_id": LIST_PAGE, "count": 1, "limit_count": 5,
               "rounds_source": "requested",
               "failure_code": ExecutionKernelCode::ContainedTaskVisionProviderFailed.as_str()})
    );
    // The lines of `open`, `buy` and `ok`, then the start of the second round's `buy` alone.
    let mut lines = lines_of(&[OPEN, BUY, OK]);
    lines.push("step_started 3 buy neutral/list".to_owned());
    assert_eq!(step_lines(&device), lines);
    assert_eq!(device.script.inputs().len(), 3);
    assert!(device.ends().is_empty());
}

// Ruling 5 (`round_ms`): `round_ms` is the task's whole timeout and `ok` waits 10 ms after its tap,
// so after the first round the task's time left is below `round_ms`: the loop ends with
// `contained_task_loop_time_short` (one round made of five, `requested`, `required_ms` 60000 and
// the time left, under it) before a second round, and `close` runs.
#[test]
fn loop_too_little_time_for_another_round_ends_the_loop_time_short() {
    let mut task = click_task(5, TASK_MS, MARK);
    task["operations"][2]["post_delay_ms"] = json!(10);
    let prepared = admitted("a round of the whole timeout", &task);
    let mut device = Device::direct(bought(1, shop(true)));

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 4));
    assert_eq!(step_lines(&device), lines_of(&click_steps(1, false)));
    let ends = device.ends();
    let [(code, values)] = ends.as_slice() else {
        panic!("one end of the loop: {ends:?}");
    };
    assert_eq!(code, TIME_SHORT);
    let remaining = values["remaining_ms"].as_u64().expect("remaining_ms");
    assert!(remaining < TASK_MS, "{values}");
    let (_, mut expected) = end(TIME_SHORT, 1, 5, "requested");
    expected["required_ms"] = json!(TASK_MS);
    expected["remaining_ms"] = json!(remaining);
    assert_eq!(values, &expected);
}

// Rulings 2 and 8: a select step opens each round. The first two rounds' lists show the first card
// open: `pick` decides `selected`, confirms and taps it, and `ok` brings the list back. On the third
// round's list both cards are closed, both read: the policy decides `empty` with nothing unknown,
// which is the loop's exit: `pick` taps nothing and finishes on the list, the loop ends
// `contained_task_loop_condition_not_met` (two rounds made of five) and `close` runs. A decision
// record per round, at its own step index. Where the second round's list shows a card open whose
// name reads nothing, its identity unknown, the `empty` decision does not stand: the run fails
// `selection_result_blocked`, nothing tapped in that round. Re-pinned by EMPTY-CONFIRM
// (`contracts/selection-graph.md`, "Confirming a one-frame end"): the exit is confirmed on the next
// frame of the list, whose decision is recorded too, so the third round's step has two records.
#[test]
fn loop_a_select_first_that_decides_empty_ends_the_loop_and_an_unknown_card_blocks_it() {
    let prepared = admitted("the select loop", &select_task(5));
    let open = || cards((ALPHA, true), (BRAVO, false));
    let screens = vec![
        vec![plain(HOME)],
        vec![open()],
        vec![plain(DETAIL)],
        vec![open()],
        vec![plain(DETAIL)],
        vec![cards((ALPHA, false), (BRAVO, false))],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 7));
    assert_eq!(
        device.decisions(),
        [
            (1, TaskSelectionOutcome::Selected { count: 1 }),
            (3, TaskSelectionOutcome::Selected { count: 1 }),
            (5, TaskSelectionOutcome::Empty),
            (5, TaskSelectionOutcome::Empty)
        ]
    );
    assert_eq!(
        device.finished(),
        [
            (0, "open", LIST_PAGE),
            (1, "pick", DETAIL_PAGE),
            (2, "ok", LIST_PAGE),
            (3, "pick", DETAIL_PAGE),
            (4, "ok", LIST_PAGE),
            (5, "pick", LIST_PAGE),
            (6, "close", DONE_PAGE)
        ]
    );
    assert_eq!(device.script.inputs().len(), 6);
    let (_, mut values) = end(NOT_MET, 2, 5, "requested");
    values["pack_operation_id"] = json!("pick");
    assert_eq!(device.ends(), [(NOT_MET.to_owned(), values)]);

    let blocked = vec![
        vec![plain(HOME)],
        vec![open()],
        vec![plain(DETAIL)],
        vec![cards((ALPHA, false), (UNREAD, true))],
    ];
    let mut device = Device::direct(blocked);

    let error = failed("an unknown card", prepared.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionResultBlocked.as_str(),
        "{error}"
    );
    assert_eq!(
        device.decisions(),
        [
            (1, TaskSelectionOutcome::Selected { count: 1 }),
            (3, TaskSelectionOutcome::Empty)
        ]
    );
    assert_eq!(device.script.inputs().len(), 3);
    assert!(device.ends().is_empty());
}

// The work order's case: an optional step inside the body. `buy` leads to the extra page, where the
// optional `show` runs, in the first round; in the second the detail page comes at once and `show`
// is skipped. Two rounds of two asked for, then `close`: seven steps.
#[test]
fn loop_an_optional_step_of_the_body_taken_in_one_round_is_skipped_in_the_next() {
    let mut show = tap("show", "extra", "detail");
    show["optional"] = json!({"settle_ms": 100});
    let looped = task(
        "done",
        vec![
            tap("open", "home", "list"),
            tap("buy", "list", "extra"),
            show,
            tap("ok", "detail", "list"),
            tap("close", "list", "done"),
        ],
        Some(loop_of(("buy", "ok"), 2, ROUND_MS, Some(MARK))),
    );
    let prepared = admitted("an optional step in the body", &looped);
    let screens = vec![
        vec![plain(HOME)],
        vec![shop(true)],
        vec![plain(EXTRA)],
        vec![plain(DETAIL)],
        vec![shop(true)],
        vec![plain(DETAIL)],
        vec![shop(true)],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 7));
    assert_eq!(
        step_lines(&device),
        lines_of(&[
            OPEN,
            ("buy", LIST_PAGE, Some(EXTRA_PAGE)),
            ("show", EXTRA_PAGE, Some(DETAIL_PAGE)),
            OK,
            ("buy", LIST_PAGE, Some(DETAIL_PAGE)),
            OK,
            CLOSE
        ])
    );
    assert_eq!(device.ends(), [end(REACHED, 2, 2, "requested")]);
}

// Ruling 7: linear admission refuses a loop by each rule with its reason
// (`contained_task_linear_invalid`) and, where one is at fault, the operation; the click loop
// itself is admitted.
#[test]
fn loop_linear_admission_refuses_a_loop_by_each_rule_with_its_reason() {
    linear_admission(&click_task(3, ROUND_MS, MARK)).expect("the click loop is admitted");
    let looped = |declared: Value| task("done", click_path(), Some(declared));
    let mut press = tap("plus", "detail", "detail");
    press["click"]["x"] = json!(1);
    press["presses"] = json!({"fact_key": RUN_CAP_KEY});
    let mut optional_after = tap("show", "list", "extra");
    optional_after["optional"] = json!({"settle_ms": 100});
    // Workflow #482 LOOP-EMPTY took out the case of a select first that declares `on_empty`
    // (`loop_select_on_empty`): such a first is admitted now, its page held to the select steps'
    // rules (`loop_empty_admission_holds_the_loop_page_to_one_mapping_of_the_on_empty_key`).
    let cases: Vec<(&str, Value, &str)> = vec![
        (
            "a first that names no operation",
            looped(loop_of(("nothing", "ok"), 3, ROUND_MS, Some(MARK))),
            "reason=loop_bounds",
        ),
        (
            "a first after the last",
            looped(loop_of(("ok", "buy"), 3, ROUND_MS, Some(MARK))),
            "reason=loop_bounds",
        ),
        (
            "a last that arrives on another page",
            looped(loop_of(("buy", "buy"), 3, ROUND_MS, Some(MARK))),
            "reason=loop_page operation=buy",
        ),
        (
            "no operation after the last",
            task(
                "list",
                vec![
                    tap("open", "home", "list"),
                    tap("buy", "list", "detail"),
                    tap("ok", "detail", "list"),
                ],
                Some(loop_of(("buy", "ok"), 3, ROUND_MS, Some(MARK))),
            ),
            "reason=loop_last operation=ok",
        ),
        (
            "no round",
            looped(loop_of(("buy", "ok"), 0, ROUND_MS, Some(MARK))),
            "reason=loop_rounds",
        ),
        (
            "a round of no time",
            looped(loop_of(("buy", "ok"), 3, 0, Some(MARK))),
            "reason=loop_round_ms",
        ),
        (
            "a round longer than the task",
            looped(loop_of(("buy", "ok"), 3, TASK_MS + 1, Some(MARK))),
            "reason=loop_round_ms",
        ),
        (
            "a click first without continue",
            looped(loop_of(("buy", "ok"), 3, ROUND_MS, None)),
            "reason=loop_condition operation=buy",
        ),
        (
            "a press step reading a fact in the body",
            task(
                "done",
                vec![
                    tap("open", "home", "list"),
                    tap("buy", "list", "detail"),
                    press,
                    tap("ok", "detail", "list"),
                    tap("close", "list", "done"),
                ],
                Some(loop_of(("buy", "ok"), 3, ROUND_MS, Some(MARK))),
            ),
            "reason=loop_member operation=plus",
        ),
        (
            "an optional operation after the last",
            task(
                "done",
                vec![
                    tap("open", "home", "list"),
                    tap("buy", "list", "detail"),
                    tap("ok", "detail", "list"),
                    optional_after,
                    tap("close", "extra", "done"),
                ],
                Some(loop_of(("buy", "ok"), 3, ROUND_MS, Some(MARK))),
            ),
            "reason=loop_optional operation=show",
        ),
    ];
    for (case, task, detail) in cases {
        let error = linear_admission(&task).expect_err(case);
        assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
        assert_eq!(error.detail(), Some(detail), "{case}");
    }
}

// Ruling 6 (the step budget): every operation once and the body again in each round after the
// first stays within the 1000 steps a run may execute: four operations and a body of two admit 499
// rounds (1000 steps, the package's most executed steps) and refuse 500 (1002) with `loop_rounds`.
#[test]
fn loop_the_step_bound_admits_1000_steps_and_refuses_more() {
    let prepared = admitted("1000 steps", &click_task(499, ROUND_MS, MARK));
    assert_eq!(prepared.maximum_executed_steps(), 1000);
    let error =
        linear_admission(&click_task(500, ROUND_MS, MARK)).expect_err("1002 steps are refused");
    assert_eq!(error.code().as_str(), LINEAR_INVALID, "{error}");
    assert_eq!(error.detail(), Some("reason=loop_rounds"));
}

// Rulings 1 and 7, the whole admission: the declaration gate refuses a malformed loop at its
// pointer (`resource_declaration_invalid`): (Workflow #506 S2, which takes `reads` into the loop,
// adapted it from `reads` itself, then unknown) a `reads` of no entry (`InvalidValue`), any
// unknown member (`UnknownField`), a missing `last` (`MissingField`), a `first` that is no string
// (`InvalidType`), `at_most` 0 and 1001, `round_ms` 0 and a `continue` of both forms
// (`InvalidValue`); a task member the gate does not know is refused the same way (`UnknownField` at
// `/loops`), which is what every build before this one does with `/loop`. A `continue` whose target
// the pack does not have is refused by linear admission (`reason=loop_continue`), and a page-graph
// task that declares a loop at admission (`contained_task_program_invalid`, `loop requires
// linear_steps`).
#[test]
fn loop_the_declaration_gate_and_admission_refuse_a_malformed_loop_at_its_place() {
    let base = || click_task(3, ROUND_MS, MARK);
    let with = |change: &dyn Fn(&mut Value)| {
        let mut task = base();
        change(&mut task);
        task
    };
    let cases: Vec<(&str, Value, &str, ResourceDeclarationReason)> = vec![
        (
            "a reads of no entry",
            with(&|task: &mut Value| task["loop"]["reads"] = json!([])),
            "/loop/reads",
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "an unknown member",
            with(&|task: &mut Value| task["loop"]["again"] = json!(true)),
            "/loop/again",
            ResourceDeclarationReason::UnknownField,
        ),
        (
            "no last",
            with(&|task: &mut Value| {
                task["loop"]
                    .as_object_mut()
                    .expect("the loop")
                    .remove("last");
            }),
            "/loop/last",
            ResourceDeclarationReason::MissingField,
        ),
        (
            "a first that is no string",
            with(&|task: &mut Value| task["loop"]["first"] = json!(1)),
            "/loop/first",
            ResourceDeclarationReason::InvalidType,
        ),
        (
            "no round",
            with(&|task: &mut Value| task["loop"]["rounds"]["at_most"] = json!(0)),
            "/loop/rounds/at_most",
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "1001 rounds",
            with(&|task: &mut Value| task["loop"]["rounds"]["at_most"] = json!(1001)),
            "/loop/rounds/at_most",
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "a round of no time",
            with(&|task: &mut Value| task["loop"]["round_ms"] = json!(0)),
            "/loop/round_ms",
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "a continue of both forms",
            with(&|task: &mut Value| {
                task["loop"]["continue"] = json!({"present": MARK, "absent": TEXT})
            }),
            "/loop/continue",
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "a task member the gate does not know",
            with(&|task: &mut Value| task["loops"] = json!({})),
            "/loops",
            ResourceDeclarationReason::UnknownField,
        ),
    ];
    for (case, task, pointer, reason) in cases {
        let error = match load(&control(4), &task) {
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

    let unknown_target =
        with(&|task: &mut Value| task["loop"]["continue"] = json!({"present": "nothing"}));
    let error = match load(&control(4), &unknown_target) {
        Ok(_) => panic!("a continue of no target: admitted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), LINEAR_INVALID, "{error}");
    assert_eq!(error.detail(), Some("reason=loop_continue"));

    let mut page_graph = control(4);
    page_graph["execution_mode"] = json!("navigable_route");
    let error = match load(&page_graph, &base()) {
        Ok(_) => panic!("a page graph with a loop: admitted"),
        Err(error) => error,
    };
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::ContainedTaskProgramInvalid.as_str(),
        "{error}"
    );
    assert_eq!(error.detail(), Some("loop requires linear_steps"));
}

// Ruling 7: a package with a loop is no prerequisite, return-home, entry recovery or startup
// package (`linear_loop`), and, with a reading mark, no recognition package (`linear_loop`); the
// same path without its loop is each.
#[test]
fn loop_a_package_with_a_loop_is_no_layer_startup_or_reader_package() {
    let with = admitted("with a loop", &click_task(3, ROUND_MS, MARK));
    assert_eq!(with.prerequisite_incompatibility(), Some("linear_loop"));
    assert!(!with.is_entry_recovery_compatible());
    assert_eq!(with.startup_incompatibility(), Some("linear_loop"));
    let descriptor = with.package_descriptor();
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::ReturnHome),
        Some("linear_loop")
    );
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::Startup),
        Some("linear_loop")
    );

    let mark = json!([{
        "id": "stock", "fact_key": "resource.loop_stock", "page_id": "list",
        "target_id": TEXT, "trim": "whitespace_v1",
        "value": {"type": "unsigned_integer", "min": 0, "max": 100000},
        "minimum_confidence_milli": 900, "valid_for_ms": 60000
    }]);
    let mappings = json!({"mappings": [{"outcome_key": "task_done",
                                        "effect": "no_designated_effect",
                                        "terminal_pages": ["done"]}]});
    let mut reader = click_task(3, ROUND_MS, MARK);
    reader["resource_readings"] = mark.clone();
    reader["scheduling_outcome"] = mappings.clone();
    let reader = admitted("a reader with a loop", &reader);
    assert_eq!(
        reader.recognition_incompatibility(),
        Some(ReaderProblem::LinearLoop)
    );
    assert_eq!(
        reader
            .package_descriptor()
            .use_incompatibility(MaintenanceUse::Recognition),
        Some("linear_loop")
    );

    let mut plain_reader = task("done", click_path(), None);
    plain_reader["resource_readings"] = mark;
    plain_reader["scheduling_outcome"] = mappings;
    let plain_reader = admitted("a reader without a loop", &plain_reader);
    assert_eq!(plain_reader.recognition_incompatibility(), None);
    let without = admitted("without a loop", &task("done", click_path(), None));
    assert_eq!(without.prerequisite_incompatibility(), None);
    assert!(without.is_entry_recovery_compatible());
    assert_eq!(without.startup_incompatibility(), None);
    assert_eq!(without.maximum_executed_steps(), 4);
}

// The work order's "byte for byte": the click path without its loop runs as a step plan ran before
// it: each operation once, in order, four steps and four inputs, no end of a loop told and no fact
// read, its step and effect records the lines of a plain run.
#[test]
fn loop_a_package_without_a_loop_runs_and_records_as_before() {
    let prepared = admitted("without a loop", &task("done", click_path(), None));
    let mut device = Device::direct(bought(1, shop(true)));

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 4));
    assert_eq!(step_lines(&device), lines_of(&click_steps(1, false)));
    assert_eq!(device.script.inputs().len(), 4);
    assert!(device.ends().is_empty());
    assert_eq!(device.fact_reads, 0);
}

// Fix round 1 (the coordinator's ruling 7: the review found it unproven): with a step gap (ACT-2)
// `buy`, as each step does, waits its gap and takes a fresh frame of the list before it decides, so
// the round's condition and its input judge one frame, the fresh one. The list `ok` brings back
// after the first round shows the mark on the frame it arrives on and not on the fresh frame after
// the gap: the second round's `buy` makes no input and finishes on the list, the loop ends with
// `contained_task_loop_condition_not_met` (one round made of five, `requested`) and `close`
// decides on that fresh frame: five steps, four inputs. Judged on the arrival frame, the condition
// would have held and a second purchase been pressed.
#[test]
fn loop_with_a_step_gap_the_condition_is_judged_on_the_fresh_frame() {
    let prepared = admitted("the click loop", &click_task(5, ROUND_MS, MARK));
    let screens = vec![
        vec![plain(HOME)],
        vec![shop(true)],
        vec![plain(DETAIL)],
        vec![shop(true), shop(false)],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);
    device.script = device.script.with_action_gap(Duration::from_millis(300));

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 5));
    assert_eq!(step_lines(&device), lines_of(&click_steps(1, true)));
    assert_eq!(device.script.inputs().len(), 4);
    assert_eq!(device.ends(), [end(NOT_MET, 1, 5, "requested")]);
}

// Fix round 1 (ruling 5): before a round after the first, the time left is the lesser of the
// task's own budget and the run's time left where the run has one (its host deadline or the end of
// its admitted runtime budget). The task's budget holds a minute, the run has 500 ms left, below
// `round_ms` (1000 ms): after the first round the loop ends with `contained_task_loop_time_short`
// (one round made of five, `requested`, `required_ms` 1000, `remaining_ms` 500) and `close` runs.
#[test]
fn loop_a_run_with_less_time_left_than_a_round_starts_no_further_round() {
    let prepared = admitted("the click loop", &click_task(5, ROUND_MS, MARK));
    let mut device = Device::direct(bought(1, shop(true)));
    device.script = device.script.with_time_left(Duration::from_millis(500));

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 4));
    assert_eq!(step_lines(&device), lines_of(&click_steps(1, false)));
    let (_, mut expected) = end(TIME_SHORT, 1, 5, "requested");
    expected["required_ms"] = json!(ROUND_MS);
    expected["remaining_ms"] = json!(500);
    assert_eq!(device.ends(), [(TIME_SHORT.to_owned(), expected)]);
}

// Fix round 1, rulings 1, 3 and 4: the loop's new refusals (`contained_task_linear_invalid`).
// - Ruling 3: a `first` that declares a retry (`loop_first_retry`): the round's condition is judged
//   on the first attempt, so a second would press on a new frame without it.
// - Ruling 4: `continue: absent` beside a click `first` without a guard (`loop_condition`): a
//   condition that holds where its target is not seen holds too where nothing could be read. Beside
//   a guard on `first` it is admitted, and beside a select `first`, whose decision reads the frame,
//   by the whole admission.
// - Ruling 1: a select `first` whose policy declares a stored fact (`loop_select_fact`, refused by
//   the select steps' admission): from the second round on its value would be the one from before
//   the run. One whose policy declares a value of the dispatch's own overlay
//   (`session.dispatch.schedule.daily_remaining`) is admitted.
#[test]
fn loop_admission_refuses_a_retried_first_an_unread_absent_and_a_select_on_a_stored_fact() {
    let absent = |declared: &mut Value| declared["loop"]["continue"] = json!({"absent": TEXT});
    let mut retried = click_task(3, ROUND_MS, MARK);
    retried["operations"][1]["retryable"] = json!(true);
    retried["operations"][1]["max_attempts"] = json!(2);
    retried["operations"][1]["retry_interval_ms"] = json!(100);
    let mut unguarded = click_task(3, ROUND_MS, MARK);
    absent(&mut unguarded);
    let cases = [
        (
            "a first that declares a retry",
            retried,
            "reason=loop_first_retry operation=buy",
        ),
        (
            "absent beside a click first without a guard",
            unguarded,
            "reason=loop_condition operation=buy",
        ),
    ];
    for (case, task, detail) in cases {
        let error = linear_admission(&task).expect_err(case);
        assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
        assert_eq!(error.detail(), Some(detail), "{case}");
    }

    let mut guarded = click_task(3, ROUND_MS, MARK);
    absent(&mut guarded);
    guarded["operations"][1] = json!({
        "id": "buy", "from": "list", "to": "detail",
        "click": {"kind": "point", "x": 0, "y": 0},
        "guard": {"page_id": "list", "target_id": MARK,
                  "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                  "color_probe": MARK},
        "expect_after": {"page_id": "detail", "timeout_ms": ARRIVAL_MS}
    });
    linear_admission(&guarded).expect("absent beside a guarded click first is admitted");
    let mut selected = select_task(3);
    absent(&mut selected);
    admitted("absent beside a select first", &selected);

    let declaring = |fact_key: &str| {
        let mut policy = member_policy();
        policy["facts"] = json!([{"fact_key": fact_key, "value_type": {"type": "integer"},
                                  "max_age_ms": 60_000, "minimum_confidence_milli": 900}]);
        PreparedContainedTask::load_with_vision_provider(
            INSTANCE,
            &package_with(&control(4), &select_task(3), &policy),
            Arc::new(Shown),
        )
    };
    let error = match declaring("resource.loop_balance") {
        Ok(_) => panic!("a select first on a stored fact: admitted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), LINEAR_INVALID, "{error}");
    assert_eq!(
        error.detail(),
        Some("reason=loop_select_fact operation=pick")
    );
    if let Err(error) = declaring("session.dispatch.schedule.daily_remaining") {
        panic!("a select first on a value of the dispatch: refused: {error}");
    }
}

// ---- Workflow #506 S2: a round reads its own numbers, and the selects of the round judge by them.

// The key the list's balance mark publishes, and a stored key no mark publishes.
const BALANCE_KEY: &str = "resource.loop_balance";
const OTHER_KEY: &str = "resource.loop_other";
// Fix round 1: the capacity key of a `current_capacity` balance mark.
const CAPACITY_KEY: &str = "resource.loop_capacity";
// Codes the provider reads as their own numbers: two cards' prices.
const DEAR: u8 = 20;
const CHEAP: u8 = 12;

// The reading mark `balance` on `page`: the text code's number, as `BALANCE_KEY`.
fn balance_mark(page: &str) -> Value {
    json!({"id": "balance", "fact_key": BALANCE_KEY, "page_id": page, "target_id": TEXT,
           "trim": "whitespace_v1",
           "value": {"type": "unsigned_integer", "min": 0, "max": 100000},
           "minimum_confidence_milli": 900, "valid_for_ms": 60000})
}

// A layout `id` of fixed slots on `page`, one per entry of `slots` (the x of its pixels), each
// reading the price of its name code and whether it is open.
fn priced_layout(id: &str, page: &str, slots: &[(u32, &str, &str)]) -> Value {
    let slots = slots
        .iter()
        .map(|(x, price, open)| {
            json!({"rect": {"x": x, "y": 0, "width": 2, "height": 1},
                   "click": {"x": x, "y": 0, "width": 2, "height": 1},
                   "targets": {"price": price, "open": open}})
        })
        .collect::<Vec<_>>();
    json!({
        "id": id, "page_id": page, "kind": "fixed_slots",
        "features": [
            {"name": "price", "value": "ocr_integer",
             "integer": {"min": 0, "max": 1000, "minimum_confidence_milli": 800}},
            {"name": "open", "value": "passed"}
        ],
        "slots": slots
    })
}

// A policy over the layout `layout`: every open card whose price is at most the fact `fact_key`,
// an unknown of either dropping the card, `none_allowed`, the lowest candidate ID first.
fn priced_policy(layout: &str, fact_key: &str) -> Value {
    json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "priced",
        "applies_to": {
            "candidate_layout_id": layout,
            "outcome_keys": {"selected": "card_selected", "empty": "card_empty",
                             "insufficient": "card_insufficient",
                             "ambiguous": "card_ambiguous", "unknown": "card_unknown"}
        },
        "fields": [
            {"name": "price", "value_type": {"type": "integer"}},
            {"name": "open", "value_type": {"type": "boolean"}}
        ],
        "facts": [{"fact_key": fact_key, "value_type": {"type": "integer"},
                   "max_age_ms": 60_000, "minimum_confidence_milli": 900}],
        "gates": [
            {"gate_id": "open",
             "predicate": {"kind": "boolean_equals",
                           "value": {"source": "field", "field": "open"}, "expected": true},
             "on_unknown": {"kind": "drop_candidate"}},
            {"gate_id": "affordable",
             "predicate": {"kind": "integer_compare",
                           "left": {"source": "field", "field": "price"}, "op": "le",
                           "right": {"source": "fact", "fact_key": fact_key}},
             "on_unknown": {"kind": "drop_candidate"}}
        ],
        "scoring": [],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    })
}

// The list's two cards, priced (K1's slots).
fn list_cards() -> Value {
    priced_layout(
        "layout/prices",
        LIST_PAGE,
        &[
            (3, "card/first_name", "card/first_open"),
            (5, "card/second_name", "card/second_open"),
        ],
    )
}

// The select step `pick` over the list's priced cards (K1's `pick`, its layout `layout/prices`).
fn priced_pick() -> Value {
    let mut step = pick();
    step["select"]["layout_id"] = json!("layout/prices");
    step
}

// The select step `confirm`: from the detail page, guarded by the mark, it taps the detail page's
// one priced card (`layout/offer`, its policy `policies/offer.json`) into the extra page.
fn confirm() -> Value {
    json!({
        "id": "confirm", "from": "detail", "to": "extra",
        "expect_after": {"page_id": "extra", "timeout_ms": ARRIVAL_MS},
        "guard": {"page_id": "detail", "target_id": MARK,
                  "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                  "color_probe": MARK},
        "select": {"layout_id": "layout/offer", "policy": {"path": "policies/offer.json"}}
    })
}

// Fix round 1 (the first build: the declaration gate refuses a task that declares reading marks
// and no `scheduling_outcome`, `MissingField` at `/scheduling_outcome`): the one mapping a task
// with reading marks declares, its end on `done` with no designated effect, as S1's reader with a
// loop declares it (`loop_a_package_with_a_loop_is_no_layer_startup_or_reader_package`).
fn reader_outcomes() -> Value {
    json!({"mappings": [{"outcome_key": "task_done", "effect": "no_designated_effect",
                         "terminal_pages": ["done"]}]})
}

// The priced path `open`, `pick`, `ok`, `close` with its loop from `pick` to `ok`, `at_most`
// rounds, `reads` as the loop's where given, and the mark `balance` on the list (fix round 1: with
// the mapping a task with reading marks declares).
fn priced_task(at_most: u32, reads: Option<Value>) -> Value {
    let mut declared = loop_of(("pick", "ok"), at_most, ROUND_MS, None);
    if let Some(reads) = reads {
        declared["reads"] = reads;
    }
    let mut task = task(
        "done",
        vec![
            tap("open", "home", "list"),
            priced_pick(),
            tap("ok", "detail", "list"),
            tap("close", "list", "done"),
        ],
        Some(declared),
    );
    task["candidate_layouts"] = json!([list_cards()]);
    task["resource_readings"] = json!([balance_mark("list")]);
    task["scheduling_outcome"] = reader_outcomes();
    task
}

// The path with a second select in the body: `open`, `pick` (the list to the detail page),
// `confirm` (the detail page to the extra page), `ok` (the extra page to the list), `close`; the
// loop from `pick` to `ok`, at most five rounds, reading the balance (fix round 1: with the mapping a
// task with reading marks declares).
fn offered_task() -> Value {
    let mut task = task(
        "done",
        vec![
            tap("open", "home", "list"),
            priced_pick(),
            confirm(),
            tap("ok", "extra", "list"),
            tap("close", "list", "done"),
        ],
        Some(loop_of(("pick", "ok"), 5, ROUND_MS, None)),
    );
    let offer = priced_layout(
        "layout/offer",
        DETAIL_PAGE,
        &[(3, "card/first_name", "card/first_open")],
    );
    task["loop"]["reads"] = json!(["balance"]);
    task["candidate_layouts"] = json!([list_cards(), offer]);
    task["resource_readings"] = json!([balance_mark("list")]);
    task["scheduling_outcome"] = reader_outcomes();
    task
}

// The package of `task` with `pick`'s policy reading `pick_key` and, where given, `confirm`'s
// reading `confirm_key`, as the whole admission prepares it, or its refusal.
fn load_priced(
    task: &Value,
    pick_key: &str,
    confirm_key: Option<&str>,
) -> Result<PreparedContainedTask, ContainedTaskError> {
    let operations = task["operations"].as_array().map_or(0, Vec::len);
    let select = priced_policy("layout/prices", pick_key);
    let offer = confirm_key.map(|key| priced_policy("layout/offer", key));
    let mut policies = vec![("select", &select)];
    if let Some(offer) = &offer {
        policies.push(("offer", offer));
    }
    PreparedContainedTask::load_with_vision_provider(
        INSTANCE,
        &package_with_policies(&control(operations), task, &policies),
        Arc::new(Shown),
    )
}

fn admitted_priced(
    case: &str,
    task: &Value,
    pick_key: &str,
    confirm_key: Option<&str>,
) -> PreparedContainedTask {
    load_priced(task, pick_key, confirm_key)
        .unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// The list showing the balance code `balance` and the two cards' prices, both open, the mark shown.
fn priced(balance: u8, first: u8, second: u8) -> ScriptedFrame {
    screen(LIST, (true, balance), (first, true), (second, true))
}

// The store's record of the balance before the run: `value`, observed a second before the
// snapshot's instant, with no expiry, at full confidence.
fn stored_balance(value: i64) -> FactRecord {
    FactRecord {
        scope: FactScope::Instance {
            instance_id: INSTANCE.to_owned(),
        },
        key: BALANCE_KEY.to_owned(),
        content: FactContent::Inline {
            value: FactValue::Integer(value),
        },
        observed_at_unix_ms: NOW_UNIX_MS - 1_000,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: "fixture.before".to_owned(),
        source_snapshot_id: "snapshot:before".to_owned(),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "0".repeat(64),
        invalidate_on: Vec::new(),
    }
}

// The x of each tap the run made, in order.
fn tapped_x(device: &Device) -> Vec<i32> {
    device
        .script
        .inputs()
        .iter()
        .map(|action| match action {
            InputAction::Tap { x, .. } => *x,
            other => panic!("a tap: {other:?}"),
        })
        .collect()
}

// What the run's end joined of its marks: each handed-off frame's readings' values, in hand-off
// order, and the number of frames handed off.
fn joined_readings(device: &Device) -> (Vec<u64>, usize) {
    let traces = device.script.traces();
    let values: Vec<u64> = traces
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::ResourceReadings { readings, .. } => Some(readings),
            _ => None,
        })
        .flat_map(|readings| readings.iter().map(|reading| reading.value))
        .collect();
    let handed_off = traces
        .iter()
        .filter(|trace| matches!(trace, ContainedTaskTrace::ResourceReadingFrame { .. }))
        .count();
    (values, handed_off)
}

// The end of the priced loop: its code, `pick` on the list, `made` rounds of `limit`, `requested`.
fn pick_end(code: &str, made: u32, limit: u32) -> (String, Value) {
    let (ended, mut values) = end(code, made, limit, "requested");
    values["pack_operation_id"] = json!("pick");
    (ended, values)
}

// Fix round 1 (ruling 2): each row of a round's readings the run told, in order, each
// `contained_task_loop_round_read` of `pick` on the list: the inputs the run had made when it told
// it, the round's number and its records.
fn rounds_told(device: &Device) -> Vec<(usize, u64, Value)> {
    device
        .rounds
        .iter()
        .map(|(inputs, outcome)| {
            assert_eq!(outcome.code().as_str(), ROUND_READ, "{outcome:?}");
            assert_eq!(
                outcome.value("pack_operation_id"),
                Some(&json!("pick")),
                "{outcome:?}"
            );
            assert_eq!(
                outcome.value("page_id"),
                Some(&json!(LIST_PAGE)),
                "{outcome:?}"
            );
            let round = outcome
                .value("count")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| panic!("the round's number: {outcome:?}"));
            let readings = outcome
                .value("round_readings")
                .cloned()
                .unwrap_or_else(|| panic!("the round's readings: {outcome:?}"));
            (*inputs, round, readings)
        })
        .collect()
}

// The record of a round's row for the key `fact_key` of the mark `balance` read as `value`, at
// the scripted provider's confidence: the value a policy is given, as its canonical JSON.
fn held(fact_key: &str, value: u64) -> Value {
    json!({"reading_id": "balance", "fact_key": fact_key,
           "reading_value": format!("{{\"type\":\"integer\",\"value\":{value}}}"),
           "score_milli": actingcommand_contract::ocr_confidence_milli(Some(0.99))})
}

// The record of a round's row for the balance the mark gave no reading of, unknown for `reason`.
fn unknown(reason: &str) -> Value {
    json!({"reading_id": "balance", "fact_key": BALANCE_KEY, "unknown_reason": reason})
}

// The capture time in Unix ms of each row of a round's readings, and of each frame the run handed
// to recognition for its marks, in order.
fn capture_times(device: &Device) -> (Vec<Option<u64>>, Vec<Option<u64>>) {
    let unix_ms = |at: &std::time::SystemTime| {
        at.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|since| u64::try_from(since.as_millis()).ok())
    };
    let rows = device
        .rounds
        .iter()
        .map(|(_, outcome)| outcome.value("observed_at_unix_ms").and_then(Value::as_u64))
        .collect();
    let handed_off = device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::ResourceReadingFrame { captured_at, .. } => {
                Some(unix_ms(captured_at))
            }
            _ => None,
        })
        .collect();
    (rows, handed_off)
}

// Rulings 2 and 4, the work order's first case: the store holds the balance 100. The list of the
// first round reads 30 and both cards (20 and 12) are affordable: `pick` taps the first. The second
// round's list reads 15: the dearer card is no longer chosen and `pick` taps the cheaper one; held
// to the store's 100, it would have tapped the dearer again. The third round's list reads 10:
// nothing is affordable, `pick` decides `empty` with nothing unknown and the loop ends
// `contained_task_loop_condition_not_met` (two rounds of five), `close` running: seven steps, six
// taps. The round's readings are never stored: the run's end joins the mark's readings of the
// three frames it reached the list on, 30, 15 and 10, the last last, and no other frame is handed
// off. Fix round 1 (ruling 2): what each round judged by is on record before its first input: one
// row per round, told after 1, 3 and 5 inputs (before `pick`'s tap of rounds 1 and 2, and before
// the exit of round 3), its number, and the balance with its confidence; each row's capture time is
// that of the list frame the round judged, the frame handed off on that arrival. Re-pinned by
// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): the third round's
// exit is confirmed on the next frame of the list, decided with the round's readings and recorded
// too; that frame is handed to no reading.
#[test]
fn s2_a_round_reads_its_balance_and_a_dearer_card_is_no_longer_chosen() {
    let prepared = admitted_priced(
        "the priced loop",
        &priced_task(5, Some(json!(["balance"]))),
        BALANCE_KEY,
        None,
    );
    let screens = vec![
        vec![plain(HOME)],
        vec![priced(30, DEAR, CHEAP)],
        vec![plain(DETAIL)],
        vec![priced(15, DEAR, CHEAP)],
        vec![plain(DETAIL)],
        vec![priced(10, DEAR, CHEAP)],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);
    device.records = vec![stored_balance(100)];

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 7));
    assert_eq!(
        device.decisions(),
        [
            (1, TaskSelectionOutcome::Selected { count: 1 }),
            (3, TaskSelectionOutcome::Selected { count: 1 }),
            (5, TaskSelectionOutcome::Empty),
            (5, TaskSelectionOutcome::Empty)
        ]
    );
    let taps = tapped_x(&device);
    assert_eq!(taps.len(), 6, "{taps:?}");
    assert!(
        (3..=4).contains(&taps[1]),
        "round 1 taps the dearer card: {taps:?}"
    );
    assert!(
        (5..=6).contains(&taps[3]),
        "round 2 taps the cheaper card: {taps:?}"
    );
    assert_eq!(device.ends(), [pick_end(NOT_MET, 2, 5)]);
    assert_eq!(joined_readings(&device), (vec![30, 15, 10], 3));
    assert_eq!(
        rounds_told(&device),
        [
            (1, 1, json!([held(BALANCE_KEY, 30)])),
            (3, 2, json!([held(BALANCE_KEY, 15)])),
            (5, 3, json!([held(BALANCE_KEY, 10)]))
        ]
    );
    let (rows, handed_off) = capture_times(&device);
    assert!(rows.iter().all(Option::is_some), "{rows:?}");
    assert_eq!(rows, handed_off);
}

// Ruling 3: the store holds the balance 100. The first round reads 30 and buys; on the second
// round's list the balance's code reads nothing, so the mark gives no reading: the key is unknown
// for the round, not the store's 100, under which both cards would have been affordable. Each card
// is dropped as unknown, the `empty` decision does not stand and the run fails
// `selection_result_blocked` before any input of that round: three taps, no end of the loop told,
// and the failed run joins no reading. Fix round 1 (ruling 2): the run that fails has told what
// each round judged by before that round's first input: round 1's 30 after one input, round 2's
// balance unknown (`fact_missing`) after three, the round that failed.
#[test]
fn s2_a_reading_missed_in_a_round_is_unknown_not_the_stores_older_value() {
    let prepared = admitted_priced(
        "the priced loop",
        &priced_task(5, Some(json!(["balance"]))),
        BALANCE_KEY,
        None,
    );
    let screens = vec![
        vec![plain(HOME)],
        vec![priced(30, DEAR, CHEAP)],
        vec![plain(DETAIL)],
        vec![priced(UNREAD, DEAR, CHEAP)],
    ];
    let mut device = Device::direct(screens);
    device.records = vec![stored_balance(100)];

    let error = failed("a missed balance", prepared.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionResultBlocked.as_str(),
        "{error}"
    );
    assert_eq!(
        device.decisions(),
        [
            (1, TaskSelectionOutcome::Selected { count: 1 }),
            (3, TaskSelectionOutcome::Empty)
        ]
    );
    assert_eq!(device.script.inputs().len(), 3);
    assert!(device.ends().is_empty());
    assert_eq!(joined_readings(&device).0, Vec::<u64>::new());
    assert_eq!(
        rounds_told(&device),
        [
            (1, 1, json!([held(BALANCE_KEY, 30)])),
            (3, 2, json!([unknown("fact_missing")]))
        ]
    );
}

// Ruling 4: the round's readings serve every select of the body. The store holds the balance 10.
// The first round's list reads 30: `pick` taps the card of 20 (the one of 40 is too dear). On the
// detail page `confirm` decides on the round's 30 too: its card of 25 is affordable and tapped;
// held to the store's 10, or to the 15 its own frame's code shows, it would not be. The second
// round's list reads 5, nothing is affordable and the loop ends (one round of five): six steps,
// five taps, `close` running. Fix round 1 (ruling 2): only the select that opens a round judges and
// writes a row: round 1's 30 after one input, round 2's 5 after four; `confirm` writes none.
// Re-pinned by EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): the
// second round's exit is confirmed on the next frame of the list and recorded too.
#[test]
fn s2_a_later_select_of_the_round_reads_the_rounds_readings() {
    let prepared = admitted_priced(
        "the offered loop",
        &offered_task(),
        BALANCE_KEY,
        Some(BALANCE_KEY),
    );
    let screens = vec![
        vec![plain(HOME)],
        vec![priced(30, DEAR, 40)],
        vec![screen(DETAIL, (true, 15), (25, true), (UNREAD, false))],
        vec![plain(EXTRA)],
        vec![priced(5, DEAR, 40)],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);
    device.records = vec![stored_balance(10)];

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 6));
    assert_eq!(
        device.decisions(),
        [
            (1, TaskSelectionOutcome::Selected { count: 1 }),
            (2, TaskSelectionOutcome::Selected { count: 1 }),
            (4, TaskSelectionOutcome::Empty),
            (4, TaskSelectionOutcome::Empty)
        ]
    );
    let taps = tapped_x(&device);
    assert_eq!(taps.len(), 5, "{taps:?}");
    assert!((3..=4).contains(&taps[1]), "{taps:?}");
    assert!((3..=4).contains(&taps[2]), "{taps:?}");
    assert_eq!(device.ends(), [pick_end(NOT_MET, 1, 5)]);
    assert_eq!(
        rounds_told(&device),
        [
            (1, 1, json!([held(BALANCE_KEY, 30)])),
            (4, 2, json!([held(BALANCE_KEY, 5)]))
        ]
    );
}

// Ruling 5, linear admission: `reads` beside a click `first` (`loop_reads_first`, naming it), an
// entry named twice (`loop_reads_duplicate`), one that names no mark and one whose mark lies on
// another page (`loop_reads_mark`), and one whose mark declares an agreement of frames
// (`loop_reads_agreement`), each `contained_task_linear_invalid`. Adapted by fix round 1 (the
// coordinator's ruling 4): each of the last three names the entry it refuses (`reading_id`).
#[test]
fn s2_admission_refuses_reads_by_each_rule_with_its_reason() {
    let mut beside_a_click = click_task(3, ROUND_MS, MARK);
    beside_a_click["loop"]["reads"] = json!(["balance"]);
    beside_a_click["resource_readings"] = json!([balance_mark("list")]);
    let mut elsewhere = priced_task(3, Some(json!(["balance"])));
    elsewhere["resource_readings"] = json!([balance_mark("detail")]);
    let mut agreed = priced_task(3, Some(json!(["balance"])));
    agreed["resource_readings"][0]["agreement"] = json!({"frames": 2, "interval_ms": 100});
    let cases = [
        (
            "reads beside a click first",
            beside_a_click,
            "reason=loop_reads_first operation=buy",
        ),
        (
            "an entry named twice",
            priced_task(3, Some(json!(["balance", "balance"]))),
            "reason=loop_reads_duplicate reading_id=balance",
        ),
        (
            "an entry that names no mark",
            priced_task(3, Some(json!(["balance", "nothing"]))),
            "reason=loop_reads_mark reading_id=nothing",
        ),
        (
            "a mark of another page",
            elsewhere,
            "reason=loop_reads_mark reading_id=balance",
        ),
        (
            "a mark with an agreement",
            agreed,
            "reason=loop_reads_agreement reading_id=balance",
        ),
    ];
    for (case, task, detail) in cases {
        let error = linear_admission(&task).expect_err(case);
        assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
        assert_eq!(error.detail(), Some(detail), "{case}");
    }
}

// Ruling 5, the whole admission. The declaration gate holds `reads`' form at its pointer
// (`resource_declaration_invalid`): an entry that is no string and a member that is no array
// (`InvalidType`), 17 entries (`InvalidValue`). `loop_select_fact` refuses a select of the body
// whose policy declares a stored key that no mark of `reads` publishes: `pick` on another key
// beside `reads`, `pick` on the balance in a loop without `reads`, and `confirm`, a later select of
// the body, on another key; `pick` and `confirm` on the balance `reads` names are admitted.
#[test]
fn s2_the_gate_and_loop_select_fact_hold_reads_and_the_keys_it_publishes() {
    let with_reads = |reads: Value| priced_task(3, Some(reads));
    let gate_cases: Vec<(&str, Value, &str, ResourceDeclarationReason)> = vec![
        (
            "an entry that is no string",
            with_reads(json!([1])),
            "/loop/reads/0",
            ResourceDeclarationReason::InvalidType,
        ),
        (
            "a reads that is no array",
            with_reads(json!("balance")),
            "/loop/reads",
            ResourceDeclarationReason::InvalidType,
        ),
        (
            "17 entries",
            with_reads(json!(
                (0..17).map(|n| format!("mark{n}")).collect::<Vec<_>>()
            )),
            "/loop/reads",
            ResourceDeclarationReason::InvalidValue,
        ),
    ];
    for (case, task, pointer, reason) in gate_cases {
        let error = match load_priced(&task, BALANCE_KEY, None) {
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

    let fact_cases = [
        (
            "pick on a key no mark of reads publishes",
            with_reads(json!(["balance"])),
            OTHER_KEY,
            None,
            "reason=loop_select_fact operation=pick",
        ),
        (
            "pick on the balance without reads",
            priced_task(3, None),
            BALANCE_KEY,
            None,
            "reason=loop_select_fact operation=pick",
        ),
        (
            "confirm on a key no mark of reads publishes",
            offered_task(),
            BALANCE_KEY,
            Some(OTHER_KEY),
            "reason=loop_select_fact operation=confirm",
        ),
    ];
    for (case, task, pick_key, confirm_key, detail) in fact_cases {
        let error = match load_priced(&task, pick_key, confirm_key) {
            Ok(_) => panic!("{case}: admitted"),
            Err(error) => error,
        };
        assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
        assert_eq!(error.detail(), Some(detail), "{case}");
    }
    admitted_priced(
        "pick on the balance reads names",
        &with_reads(json!(["balance"])),
        BALANCE_KEY,
        None,
    );
    admitted_priced(
        "pick and confirm on the balance reads names",
        &offered_task(),
        BALANCE_KEY,
        Some(BALANCE_KEY),
    );
}

// ---- Workflow #506 S2, fix round 1 (the coordinator's rulings 1 to 7 on the review of the first
// round).

// Ruling 1: `reads: null` is no `reads`, in the kernel as at the declaration gate. Beside a click
// `first`, where a `reads` is refused (`loop_reads_first`), the whole admission admits it; beside
// the priced select `first`, whose policy reads the balance, `loop_select_fact` refuses it as it
// refuses that loop without `reads`.
#[test]
fn s2_fix1_reads_null_is_no_reads_at_admission() {
    let mut beside_a_click = click_task(3, ROUND_MS, MARK);
    beside_a_click["loop"]["reads"] = Value::Null;
    admitted("reads null beside a click first", &beside_a_click);

    let error = match load_priced(&priced_task(3, Some(Value::Null)), BALANCE_KEY, None) {
        Ok(_) => panic!("reads null and pick on the balance: admitted"),
        Err(error) => error,
    };
    assert_eq!(error.code().as_str(), LINEAR_INVALID, "{error}");
    assert_eq!(
        error.detail(),
        Some("reason=loop_select_fact operation=pick")
    );
}

// Rulings 2 and 7: the row is the judged frame's. With a step gap (ACT-2) `pick` takes a fresh
// frame of the list after its gap and judges the balance on it: round 1's list arrives showing 30
// and then shows 15, so the round decides on 15 (the card of 20 too dear, the one of 12 tapped) and
// its row says 15, told after one input, while the reading handed off on that arrival, joined at the
// run's end, says 30. Round 2's list shows 10, nothing is affordable and the loop ends (one round of
// five), its row told after three inputs: five steps, four taps.
#[test]
fn s2_fix1_with_a_step_gap_the_rounds_row_is_the_frame_it_judged() {
    let prepared = admitted_priced(
        "the priced loop",
        &priced_task(5, Some(json!(["balance"]))),
        BALANCE_KEY,
        None,
    );
    let screens = vec![
        vec![plain(HOME)],
        vec![priced(30, DEAR, CHEAP), priced(15, DEAR, CHEAP)],
        vec![plain(DETAIL)],
        vec![priced(10, DEAR, CHEAP)],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);
    device.script = device.script.with_action_gap(Duration::from_millis(300));
    device.records = vec![stored_balance(100)];

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 5));
    let taps = tapped_x(&device);
    assert_eq!(taps.len(), 4, "{taps:?}");
    assert!(
        (5..=6).contains(&taps[1]),
        "round 1 taps the cheaper card: {taps:?}"
    );
    assert_eq!(device.ends(), [pick_end(NOT_MET, 1, 5)]);
    assert_eq!(
        rounds_told(&device),
        [
            (1, 1, json!([held(BALANCE_KEY, 15)])),
            (3, 2, json!([held(BALANCE_KEY, 10)]))
        ]
    );
    assert_eq!(joined_readings(&device), (vec![30, 10], 2));
}

// Ruling 3: a select of the body may not turn an unknown reading of the round into a purchase.
// Admission refuses `pick` whose gate on the balance passes on unknown (`substitute_verdict` with
// `passes` true, the gate `funded`) and `pick` whose term reads the balance with a stated value on
// unknown (`substitute_milli`, the term `balance`), each `contained_task_linear_invalid` with
// `loop_reads_substitute` naming the rule; the gate that fails on unknown (`passes` false) is
// admitted. Fix round 2: the older rule of a select step's policy refuses every gate that passes on
// unknown over a layout with an identity, an `ocr_integer` or a consensus feature, the priced cards
// among them, before the loop's rule is reached (`contained_task_select_policy_mismatch`,
// unchanged); the loop's rule is asked of the gate over a layout the older rule admits, the list's
// two cards read only as open or not (`passed` alone), and of the term, which the older rule
// refuses only over a layout that ranks an unknown identity by its readable attributes.
#[test]
fn s2_fix1_a_rule_that_passes_an_unknown_reading_is_refused() {
    let with_policy = |task: &Value, policy: &Value| {
        PreparedContainedTask::load_with_vision_provider(
            INSTANCE,
            &package_with(&control(4), task, policy),
            Arc::new(Shown),
        )
    };
    let on_prices = priced_task(3, Some(json!(["balance"])));
    // Fix round 2: the same loop, `pick` choosing over the list's two cards by their open marks.
    let mut on_marks = on_prices.clone();
    let open_slot = |x: u32, open: &str| {
        json!({"rect": {"x": x, "y": 0, "width": 2, "height": 1},
               "click": {"x": x, "y": 0, "width": 2, "height": 1},
               "targets": {"open": open}})
    };
    on_marks["candidate_layouts"] = json!([{
        "id": "layout/open", "page_id": LIST_PAGE, "kind": "fixed_slots",
        "features": [{"name": "open", "value": "passed"}],
        "slots": [open_slot(3, "card/first_open"), open_slot(5, "card/second_open")]
    }]);
    on_marks["operations"][1]["select"]["layout_id"] = json!("layout/open");
    let mut funded = priced_policy("layout/open", BALANCE_KEY);
    funded["fields"] = json!([{"name": "open", "value_type": {"type": "boolean"}}]);
    funded["gates"][1] = json!({"gate_id": "funded",
                                "predicate": {"kind": "integer_at_least",
                                              "value": {"source": "fact", "fact_key": BALANCE_KEY},
                                              "threshold": 1},
                                "on_unknown": {"kind": "substitute_verdict", "passes": true}});
    let gate = |passes: bool| {
        let mut policy = priced_policy("layout/prices", BALANCE_KEY);
        policy["gates"][1]["on_unknown"] = json!({"kind": "substitute_verdict", "passes": passes});
        policy
    };
    let mut term = priced_policy("layout/prices", BALANCE_KEY);
    term["scoring"] = json!([{"term_id": "balance",
                              "value": {"source": "fact", "fact_key": BALANCE_KEY},
                              "transform": {"kind": "identity"}, "weight_milli": 1000,
                              "on_unknown": {"kind": "substitute_milli", "value_milli": 0}}]);
    let cases = [
        (
            "a gate that passes on unknown over the open marks",
            &on_marks,
            funded,
            "reason=loop_reads_substitute operation=pick rule=funded",
        ),
        (
            "a term with a stated value on unknown",
            &on_prices,
            term,
            "reason=loop_reads_substitute operation=pick rule=balance",
        ),
    ];
    for (case, task, policy, detail) in cases {
        let error = match with_policy(task, &policy) {
            Ok(_) => panic!("{case}: admitted"),
            Err(error) => error,
        };
        assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
        assert_eq!(error.detail(), Some(detail), "{case}");
    }
    let error = match with_policy(&on_prices, &gate(true)) {
        Ok(_) => panic!("a gate that passes on unknown over the prices: admitted"),
        Err(error) => error,
    };
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::ContainedTaskSelectPolicyMismatch.as_str(),
        "{error}"
    );
    if let Err(error) = with_policy(&on_prices, &gate(false)) {
        panic!("a gate that fails on unknown: refused: {error}");
    }
}

// Rulings 2 and 7 (the review found it unproven): a reading below its mark's floor is unknown for
// the round (`fact_low_confidence`), never the store's value. The mark's floor is 1000, above the
// scripted provider's confidence: on round 1's list both cards are dropped as unknown, the run fails
// `selection_result_blocked` before the round's first input (one tap, `open`'s), and the round's
// row, told after that one input, says the balance is unknown for that reason.
#[test]
fn s2_fix1_a_low_confidence_reading_is_unknown_and_on_record() {
    let mut task = priced_task(5, Some(json!(["balance"])));
    task["resource_readings"][0]["minimum_confidence_milli"] = json!(1000);
    let prepared = admitted_priced("the doubtful loop", &task, BALANCE_KEY, None);
    let screens = vec![vec![plain(HOME)], vec![priced(30, DEAR, CHEAP)]];
    let mut device = Device::direct(screens);
    device.records = vec![stored_balance(100)];

    let error = failed("a doubtful balance", prepared.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionResultBlocked.as_str(),
        "{error}"
    );
    assert_eq!(device.decisions(), [(1, TaskSelectionOutcome::Empty)]);
    assert_eq!(device.script.inputs().len(), 1);
    assert_eq!(
        rounds_told(&device),
        [(1, 1, json!([unknown("fact_low_confidence")]))]
    );
}

// Rulings 2 and 7 (the review found it unproven): a mark's capacity key is a key the round reads
// too. The mark `balance` reads `30/50` as its value and its capacity (`current_capacity`, the
// capacity under `resource.loop_capacity`), and `pick`'s policy takes a card whose price is at most
// the capacity. The store holds a capacity of 10, under which nothing is affordable; the round's 50
// makes the card of 20 affordable (the one of 60 is not), so `pick` taps it, and the loop of one
// round ends `contained_task_loop_rounds_reached`: four steps, four taps. The round's row names
// both keys of the mark, the balance 30 and the capacity 50.
#[test]
fn s2_fix1_a_marks_capacity_key_is_overlaid_for_the_round() {
    let mut task = priced_task(1, Some(json!(["balance"])));
    task["resource_readings"][0]["capacity_fact_key"] = json!(CAPACITY_KEY);
    task["resource_readings"][0]["value"]["format"] = json!("current_capacity");
    let prepared = admitted_priced("the capacity loop", &task, CAPACITY_KEY, None);
    let screens = vec![
        vec![plain(HOME)],
        vec![priced(THIRTY_OF_FIFTY, DEAR, 60)],
        vec![plain(DETAIL)],
        vec![priced(THIRTY_OF_FIFTY, DEAR, 60)],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);
    let mut capacity = stored_balance(10);
    capacity.key = CAPACITY_KEY.to_owned();
    device.records = vec![stored_balance(100), capacity];

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 4));
    let taps = tapped_x(&device);
    assert_eq!(taps.len(), 4, "{taps:?}");
    assert!((3..=4).contains(&taps[1]), "{taps:?}");
    assert_eq!(device.ends(), [pick_end(REACHED, 1, 1)]);
    assert_eq!(
        rounds_told(&device),
        [(1, 1, json!([held(BALANCE_KEY, 30), held(CAPACITY_KEY, 50)]))]
    );
}

// ---- Workflow #506 S4 (0.12.108; register §1.572; contracts/linear-steps.md, "The maximum"; the
// coordinator's rulings 1 to 9 in the work order of board #506): a press step may press the control
// that sets a dialog's quantity to its maximum, `{"maximum": true}`. The maximum path taps from home
// into the list (`open`), from the list into the detail page (`buy`), presses the maximum on the
// detail page (`max`, a trusted point at pixel 1 that stays there), taps back to the list (`ok`)
// and from the list to done (`close`); with a loop, the loop runs `buy` to `ok` while the list's
// mark shows. The maximum is pressed once in a run without a dispatch and in a policy dispatch told
// `spend_bounded` false, and every other policy dispatch is refused before its first capture.

const SPEND_REFUSED: &str = ExecutionKernelCode::ContainedTaskSpendUnboundedRefused.as_str();

// The press step `max` on the detail page, a trusted point at pixel 1 that stays there, pressing as
// `presses` says.
fn maximum_step(presses: Value) -> Value {
    json!({"id": "max", "from": "detail", "to": "detail",
           "click": {"kind": "point", "x": 1, "y": 0},
           "unguarded_trusted_coordinate": true,
           "expect_after": {"page_id": "detail", "timeout_ms": ARRIVAL_MS},
           "presses": presses})
}

// The maximum path, `max` pressing as `presses` says, with the loop from `buy` to `ok`, `at_most`
// rounds of `ROUND_MS` while the mark shows, where `at_most` is given.
fn maximum_task(presses: Value, at_most: Option<u32>) -> Value {
    task(
        "done",
        vec![
            tap("open", "home", "list"),
            tap("buy", "list", "detail"),
            maximum_step(presses),
            tap("ok", "detail", "list"),
            tap("close", "list", "done"),
        ],
        at_most.map(|at_most| loop_of(("buy", "ok"), at_most, ROUND_MS, Some(MARK))),
    )
}

// The maximum path's screens: home, the list with the mark, the detail page after `buy` and again
// after `max`, the list after `ok` with the mark gone (the second round of a loop ends there),
// done after `close`.
fn maximum_screens() -> Vec<Vec<ScriptedFrame>> {
    vec![
        vec![plain(HOME)],
        vec![shop(true)],
        vec![plain(DETAIL)],
        vec![plain(DETAIL)],
        vec![shop(false)],
        vec![plain(DONE)],
    ]
}

// One step of the maximum path's records: a trusted tap at pixel 0 (as `lines_of` writes it), or
// `max`'s one press at pixel 1 on the detail page.
enum MaximumLine {
    Tap(Step),
    Pressed,
}

// The lines of `steps`, step `n` the `n`-th of them.
fn maximum_lines(steps: &[MaximumLine]) -> Vec<String> {
    let mut lines = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        match step {
            MaximumLine::Tap((operation, from, to)) => {
                lines.push(format!("step_started {index} {operation} {from}"));
                match to {
                    Some(to) => {
                        lines.push(format!(
                            r#"effect_intent {index} {operation} {{"kind":"tap","x":0,"y":0}} sampling=none guard=trusted_coordinate"#
                        ));
                        lines.push(format!("effect_completed {index} {operation}"));
                        lines.push(format!("step_finished {index} {operation} {to}"));
                    }
                    None => lines.push(format!("step_finished {index} {operation} {from}")),
                }
            }
            MaximumLine::Pressed => {
                lines.push(format!("step_started {index} max {DETAIL_PAGE}"));
                lines.push(format!(
                    r#"effect_intent {index} max {{"kind":"tap","x":1,"y":0}} sampling=none guard=trusted_coordinate"#
                ));
                lines.push(format!("effect_completed {index} max"));
                lines.push(format!("step_finished {index} max {DETAIL_PAGE}"));
            }
        }
    }
    lines
}

// Ruling 3: a policy dispatch of `prepared` whose snapshot holds `records` is refused with
// `contained_task_spend_unbounded_refused`, detail `operation=max`, naming `max` and the source
// found (`source`), after `RunStarted` and before anything touches the device: the snapshot read
// once, no capture, no input, no step started, no effect intent, no end of a loop told.
fn assert_refused(
    case: &str,
    prepared: &PreparedContainedTask,
    records: Vec<FactRecord>,
    source: &str,
) {
    let mut device = Device::dispatched(maximum_screens(), records);

    let error = failed(case, prepared.run(&mut device));

    assert_eq!(error.code().as_str(), SPEND_REFUSED, "{case}: {error}");
    assert_eq!(error.detail(), Some("operation=max"), "{case}");
    assert_eq!(
        Value::Object(error.outcome().values().clone()),
        json!({"pack_operation_id": "max", "rounds_source": source}),
        "{case}"
    );
    assert_eq!(device.fact_reads, 1, "{case}");
    assert_eq!(device.script.captures(), 0, "{case}");
    assert!(device.script.inputs().is_empty(), "{case}");
    assert!(step_lines(&device).is_empty(), "{case}");
    assert!(device.intents_at_input.is_empty(), "{case}");
    assert!(device.ends().is_empty(), "{case}");
    assert!(
        device
            .script
            .traces()
            .contains(&ContainedTaskTrace::RunStarted),
        "{case}"
    );
}

// Rulings 1 and 2, without a loop: a run without a dispatch (`requested`) and a policy dispatch
// told `spend_bounded` false and no `run_cap` (`unbounded`) each press `max` once: one start, one
// effect intent and its completion at pixel 1, its end on the detail page; Completed on done after
// five steps and five inputs, each input sent with its own effect intent already on record. The
// direct run reads no fact; the dispatch reads its snapshot once. No loop, so no end is told.
#[test]
fn s4_a_maximum_press_presses_once_in_a_direct_run_and_where_nothing_bounds_the_spend() {
    let prepared = admitted(
        "the maximum path",
        &maximum_task(json!({"maximum": true}), None),
    );
    let unbounded = dispatched(&prepared, vec![(SPEND_BOUNDED, FactValue::Boolean(false))]);
    for (case, mut device, reads) in [
        ("a direct run", Device::direct(maximum_screens()), 0),
        (
            "spend_bounded false",
            Device::dispatched(maximum_screens(), unbounded),
            1,
        ),
    ] {
        let outcome = prepared
            .run(&mut device)
            .unwrap_or_else(|error| panic!("{case}: expected a normal end, got {error:?}"));

        assert_eq!(outcome, completed(DONE_PAGE, 5), "{case}");
        assert_eq!(
            step_lines(&device),
            maximum_lines(&[
                MaximumLine::Tap(OPEN),
                MaximumLine::Tap(BUY),
                MaximumLine::Pressed,
                MaximumLine::Tap(OK),
                MaximumLine::Tap(CLOSE),
            ]),
            "{case}"
        );
        assert_eq!(device.intents_at_input, [1, 2, 3, 4, 5], "{case}");
        assert_eq!(device.fact_reads, reads, "{case}");
        assert!(device.ends().is_empty(), "{case}");
    }
}

// Ruling 3, without a loop: a policy dispatch told `run_cap` 3 (`run_cap`), one told
// `spend_bounded` true (`one_run`) and one told neither (`one_run`, a task that does not opt in to
// its dispatch's values) are each refused before any capture (`assert_refused`): nothing of the
// package runs, `open` and `buy` before the press included.
#[test]
fn s4_a_maximum_press_is_refused_before_any_capture_where_the_spend_may_be_bounded() {
    let prepared = admitted(
        "the maximum path",
        &maximum_task(json!({"maximum": true}), None),
    );
    assert_refused(
        "run_cap 3",
        &prepared,
        dispatched(&prepared, vec![(RUN_CAP, FactValue::Integer(3))]),
        "run_cap",
    );
    assert_refused(
        "spend_bounded true",
        &prepared,
        dispatched(&prepared, vec![(SPEND_BOUNDED, FactValue::Boolean(true))]),
        "one_run",
    );
    assert_refused("told neither", &prepared, Vec::new(), "one_run");
}

// Rulings 2 and 5, inside a loop (`buy` to `ok`, at most three rounds while the mark shows): a
// round that holds the maximum is a round as any other. A run without a dispatch (`requested`) and
// a policy dispatch told `spend_bounded` false (`unbounded`) each press `max` once in the first
// round; on the list the second round starts on the mark is gone, so `buy` sends nothing there and
// the loop ends by its condition, `contained_task_loop_condition_not_met` (one round made of three),
// and `close` runs: six steps, five inputs, each with its effect intent on record before it. The
// direct run reads no fact; the dispatch reads its snapshot twice, once for the maximum and once for
// the loop's rounds, by the same reading.
#[test]
fn s4_inside_a_loop_the_maximum_is_pressed_in_its_round_and_the_loop_ends_by_its_condition() {
    let prepared = admitted(
        "the maximum loop",
        &maximum_task(json!({"maximum": true}), Some(3)),
    );
    let unbounded = dispatched(&prepared, vec![(SPEND_BOUNDED, FactValue::Boolean(false))]);
    for (case, mut device, reads, source) in [
        (
            "a direct run",
            Device::direct(maximum_screens()),
            0,
            "requested",
        ),
        (
            "spend_bounded false",
            Device::dispatched(maximum_screens(), unbounded),
            2,
            "unbounded",
        ),
    ] {
        let outcome = prepared
            .run(&mut device)
            .unwrap_or_else(|error| panic!("{case}: expected a normal end, got {error:?}"));

        assert_eq!(outcome, completed(DONE_PAGE, 6), "{case}");
        assert_eq!(
            step_lines(&device),
            maximum_lines(&[
                MaximumLine::Tap(OPEN),
                MaximumLine::Tap(BUY),
                MaximumLine::Pressed,
                MaximumLine::Tap(OK),
                MaximumLine::Tap(BUY_NOT_MET),
                MaximumLine::Tap(CLOSE),
            ]),
            "{case}"
        );
        assert_eq!(device.intents_at_input, [1, 2, 3, 4, 5], "{case}");
        assert_eq!(device.ends(), [end(NOT_MET, 1, 3, source)], "{case}");
        assert_eq!(device.fact_reads, reads, "{case}");
    }
}

// Ruling 3, inside the loop: a policy dispatch told `run_cap` 2, one told `spend_bounded` true and
// one told neither are each refused before any capture, as without a loop (`assert_refused`): the
// snapshot read once, for the maximum, and no round made or ended.
#[test]
fn s4_inside_a_loop_a_maximum_press_is_refused_before_any_capture_alike() {
    let prepared = admitted(
        "the maximum loop",
        &maximum_task(json!({"maximum": true}), Some(3)),
    );
    assert_refused(
        "run_cap 2",
        &prepared,
        dispatched(&prepared, vec![(RUN_CAP, FactValue::Integer(2))]),
        "run_cap",
    );
    assert_refused(
        "spend_bounded true",
        &prepared,
        dispatched(&prepared, vec![(SPEND_BOUNDED, FactValue::Boolean(true))]),
        "one_run",
    );
    assert_refused("told neither", &prepared, Vec::new(), "one_run");
}

// Ruling 1: the declaration gate, which the whole admission runs first, refuses
// `{"maximum": false}` (`InvalidValue` at `/operations/2/presses/maximum`), a maximum that is no
// Boolean (`InvalidType` there) and the member beside the other form's members (`UnknownField` at
// `/operations/2/presses/fact_key` and at `/operations/2/presses/minus`); linear admission, behind
// the gate, refuses `false` too (`reason=presses_maximum operation=max`). `{"maximum": true}` is
// admitted, and so are the two other forms on the same step.
#[test]
fn s4_maximum_false_and_the_member_beside_another_form_are_refused_at_validation() {
    let cases: Vec<(&str, Value, &str, ResourceDeclarationReason)> = vec![
        (
            "maximum false",
            json!({"maximum": false}),
            "/operations/2/presses/maximum",
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "a maximum that is no Boolean",
            json!({"maximum": 1}),
            "/operations/2/presses/maximum",
            ResourceDeclarationReason::InvalidType,
        ),
        (
            "beside a fact key",
            json!({"maximum": true, "fact_key": RUN_CAP_KEY}),
            "/operations/2/presses/fact_key",
            ResourceDeclarationReason::UnknownField,
        ),
        (
            "beside a minus",
            json!({"maximum": true, "minus": 1}),
            "/operations/2/presses/minus",
            ResourceDeclarationReason::UnknownField,
        ),
    ];
    for (case, presses, pointer, reason) in cases {
        let error = match load(&control(5), &maximum_task(presses, None)) {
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

    let error = linear_admission(&maximum_task(json!({"maximum": false}), None))
        .expect_err("maximum false behind the gate");
    assert_eq!(error.code().as_str(), LINEAR_INVALID, "{error}");
    assert_eq!(error.detail(), Some("reason=presses_maximum operation=max"));

    for (case, presses) in [
        ("the maximum", json!({"maximum": true})),
        ("a constant", json!(3)),
        ("the run cap", json!({"fact_key": RUN_CAP_KEY, "minus": 1})),
    ] {
        admitted(case, &maximum_task(presses, None));
    }
}

// Fix round 1: a package that presses a dialog's maximum is no prerequisite, return-home, entry
// recovery or startup package (`presses_maximum`), as a package with a loop is none: a layer and a
// run the host starts itself spend nothing, and neither is a policy dispatch that could be told
// that nothing bounds its spending. The same path with a counted press is each.
#[test]
fn s4_fix1_a_package_with_a_maximum_press_is_no_layer_or_startup_package() {
    let with = admitted(
        "with a maximum press",
        &maximum_task(json!({"maximum": true}), None),
    );
    assert_eq!(with.prerequisite_incompatibility(), Some("presses_maximum"));
    assert!(!with.is_prerequisite_compatible());
    assert!(!with.is_entry_recovery_compatible());
    assert_eq!(with.startup_incompatibility(), Some("presses_maximum"));
    let descriptor = with.package_descriptor();
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::ReturnHome),
        Some("presses_maximum")
    );
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::Startup),
        Some("presses_maximum")
    );

    let without = admitted("with a counted press", &maximum_task(json!(3), None));
    assert_eq!(without.prerequisite_incompatibility(), None);
    assert!(without.is_prerequisite_compatible());
    assert!(without.is_entry_recovery_compatible());
    assert_eq!(without.startup_incompatibility(), None);
    let descriptor = without.package_descriptor();
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::ReturnHome),
        None
    );
    assert_eq!(
        descriptor.use_incompatibility(MaintenanceUse::Startup),
        None
    );
}

// Workflow #482 LOOP-EMPTY (0.12.112; contracts/linear-steps.md, "A bounded loop", "A round", and
// "Select steps", "Ending empty"; `package` 40): the select step that opens each round may declare
// `on_empty`. Its `empty` decision with nothing unknown, in any round, then taps nothing and ends
// the run Completed on the loop page with that key, no step after the loop run; the rounds reached
// and a `continue` that does not hold still end the loop and go on after it, and without `on_empty`
// every end is S1's. Admission holds the loop page to the rules of any `on_empty` page. The keys
// below are made up: `task_sold_out` for the list (the loop page) where `pick` declares `on_empty`,
// `task_done` for done, the path's end.
const SOLD_OUT_KEY: &str = "task_sold_out";
const DONE_KEY: &str = "task_done";

// The select path's loop from `pick` to `ok`, `at_most` rounds, `continue` present of `condition`
// where one is given. With `on_empty`, `pick` declares it with the key `task_sold_out`, and the
// scheduling outcome maps the list to that key beside done to `task_done`; without it the task is
// S1's select loop, with no scheduling outcome.
fn shop_task(at_most: u32, condition: Option<&str>, on_empty: bool) -> Value {
    let mut task = select_task(at_most);
    task["loop"] = loop_of(("pick", "ok"), at_most, ROUND_MS, condition);
    if on_empty {
        task["operations"][1]["select"]["on_empty"] = json!({"outcome_key": SOLD_OUT_KEY});
        task["scheduling_outcome"] = json!({"mappings": [
            {"outcome_key": DONE_KEY, "effect": "no_designated_effect",
             "terminal_pages": ["done"]},
            {"outcome_key": SOLD_OUT_KEY, "effect": "no_designated_effect",
             "terminal_pages": ["list"]}
        ]});
    }
    task
}

// The run's keyed end on the list after `executed_steps`: the kernel gives `on_empty`'s key.
fn sold_out(executed_steps: u32) -> ContainedTaskOutcome {
    ContainedTaskOutcome {
        selected_scheduling_outcome: Some(SOLD_OUT_KEY.to_owned()),
        ..completed(LIST_PAGE, executed_steps)
    }
}

// The ends of the select loop, which `pick` opens, in a run without a dispatch are told by
// `pick_end` above (the priced loop's).

// The brief's behaviour 1, the first round: on the first round's list both cards are closed, both
// read. `pick`'s `empty` decision with nothing unknown taps nothing: `pick` finishes on the list
// and the run ends there Completed with `task_sold_out` after two steps, `open`'s tap its one
// input; no end of the loop is written and `close`, the step after the loop, never starts.
// Re-pinned by EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): the
// end is confirmed on the next frame of the list, whose decision is recorded too.
#[test]
fn loop_empty_the_first_round_empty_ends_the_run_on_the_on_empty_key_with_no_input() {
    let prepared = admitted("the select loop with on_empty", &shop_task(5, None, true));
    let screens = vec![
        vec![plain(HOME)],
        vec![cards((ALPHA, false), (BRAVO, false))],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a keyed end, got {error:?}"));

    assert_eq!(outcome, sold_out(2));
    assert_eq!(
        device.decisions(),
        [
            (1, TaskSelectionOutcome::Empty),
            (1, TaskSelectionOutcome::Empty)
        ]
    );
    assert_eq!(
        step_lines(&device),
        lines_of(&[OPEN, ("pick", LIST_PAGE, None)])
    );
    assert_eq!(device.script.inputs().len(), 1);
    assert!(device.ends().is_empty(), "{:?}", device.ends());
}

// The brief's behaviour 1, a later round: the first round's list shows the first card open, `pick`
// selects and taps it and `ok` brings the list back; on the second round's list both cards are
// closed, both read. `pick` taps nothing there and the run ends on the list with `task_sold_out`
// after four steps and three inputs, `close` never started and no end of the loop written.
// Re-pinned by EMPTY-CONFIRM: the second round's end is recorded on its frame and again on the
// frame that confirmed it.
#[test]
fn loop_empty_a_later_round_empty_ends_the_run_on_the_on_empty_key() {
    let prepared = admitted("the select loop with on_empty", &shop_task(5, None, true));
    let screens = vec![
        vec![plain(HOME)],
        vec![cards((ALPHA, true), (BRAVO, false))],
        vec![plain(DETAIL)],
        vec![cards((ALPHA, false), (BRAVO, false))],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a keyed end, got {error:?}"));

    assert_eq!(outcome, sold_out(4));
    assert_eq!(
        device.decisions(),
        [
            (1, TaskSelectionOutcome::Selected { count: 1 }),
            (3, TaskSelectionOutcome::Empty),
            (3, TaskSelectionOutcome::Empty)
        ]
    );
    assert_eq!(
        device.finished(),
        [
            (0, "open", LIST_PAGE),
            (1, "pick", DETAIL_PAGE),
            (2, "ok", LIST_PAGE),
            (3, "pick", LIST_PAGE)
        ]
    );
    assert_eq!(device.script.inputs().len(), 3);
    assert!(device.ends().is_empty(), "{:?}", device.ends());
}

// The brief's behaviour 2, and its "without on_empty, the ends as today": each case runs the loop
// whose `pick` declares `on_empty` and S1's loop without it on the same screens.
// - The rounds reached: two rounds of two asked for, the first card open all along. Both loops end
//   `contained_task_loop_rounds_reached` (2 of 2) before a third round, `close` runs, and the run
//   ends Completed on done after six steps and six inputs with no key of the kernel's (the host
//   keys it by done's mapping, `task_done` where the task declares one).
// - A `continue` that does not hold: the list shows a card open but not the mark. Both loops end
//   `contained_task_loop_condition_not_met` (0 of 5) on `pick`'s frame with no tap, `close` runs:
//   Completed on done after three steps and two inputs.
// - Without `on_empty`, an empty decision on the first round's list is still the loop's exit:
//   `contained_task_loop_condition_not_met` (0 of 5), `close` runs, Completed on done after three
//   steps and two inputs, as S1 has it.
#[test]
fn loop_empty_the_loops_other_ends_go_on_after_the_loop_with_or_without_on_empty() {
    let open = || cards((ALPHA, true), (BRAVO, false));
    let two_rounds = || {
        vec![
            vec![plain(HOME)],
            vec![open()],
            vec![plain(DETAIL)],
            vec![open()],
            vec![plain(DETAIL)],
            vec![open()],
            vec![plain(DONE)],
        ]
    };
    let unmarked = || {
        vec![
            vec![plain(HOME)],
            vec![screen(LIST, (false, YES), (ALPHA, true), (BRAVO, false))],
            vec![plain(DONE)],
        ]
    };
    let closing = [
        (0, "open", LIST_PAGE),
        (1, "pick", LIST_PAGE),
        (2, "close", DONE_PAGE),
    ];
    for on_empty in [true, false] {
        let case = if on_empty {
            "with on_empty"
        } else {
            "without on_empty"
        };
        let reached = admitted(case, &shop_task(2, None, on_empty));
        let mut device = Device::direct(two_rounds());
        let outcome = reached
            .run(&mut device)
            .unwrap_or_else(|error| panic!("{case}, the rounds reached: {error:?}"));
        assert_eq!(outcome, completed(DONE_PAGE, 6), "{case}");
        assert_eq!(device.script.inputs().len(), 6, "{case}");
        assert_eq!(device.ends(), [pick_end(REACHED, 2, 2)], "{case}");

        let unheld = admitted(case, &shop_task(5, Some(MARK), on_empty));
        let mut device = Device::direct(unmarked());
        let outcome = unheld
            .run(&mut device)
            .unwrap_or_else(|error| panic!("{case}, the condition not met: {error:?}"));
        assert_eq!(outcome, completed(DONE_PAGE, 3), "{case}");
        assert_eq!(device.finished(), closing, "{case}");
        assert_eq!(device.script.inputs().len(), 2, "{case}");
        assert_eq!(device.ends(), [pick_end(NOT_MET, 0, 5)], "{case}");
    }

    let exit = admitted("without on_empty", &shop_task(5, None, false));
    let mut device = Device::direct(vec![
        vec![plain(HOME)],
        vec![cards((ALPHA, false), (BRAVO, false))],
        vec![plain(DONE)],
    ]);
    let outcome = exit
        .run(&mut device)
        .unwrap_or_else(|error| panic!("without on_empty, the empty exit: {error:?}"));
    assert_eq!(outcome, completed(DONE_PAGE, 3));
    // Re-pinned by EMPTY-CONFIRM: the exit is recorded on its frame and on the frame that
    // confirmed it, on which `close` then decides.
    assert_eq!(
        device.decisions(),
        [
            (1, TaskSelectionOutcome::Empty),
            (1, TaskSelectionOutcome::Empty)
        ]
    );
    assert_eq!(device.finished(), closing);
    assert_eq!(device.script.inputs().len(), 2);
    assert_eq!(device.ends(), [pick_end(NOT_MET, 0, 5)]);
}

// The brief's behaviour 1, an empty decision that does not stand: with `on_empty` declared, the
// first round's list shows a card open whose name reads nothing, its identity unknown. The run
// fails `selection_result_blocked` before any tap of `pick`, `open`'s tap its one input, no end of
// the loop written and no key given.
#[test]
fn loop_empty_an_unknown_card_still_fails_the_empty_decision() {
    let prepared = admitted("the select loop with on_empty", &shop_task(5, None, true));
    let screens = vec![
        vec![plain(HOME)],
        vec![cards((ALPHA, false), (UNREAD, true))],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);

    let error = failed("an unknown card", prepared.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionResultBlocked.as_str(),
        "{error}"
    );
    assert_eq!(device.decisions(), [(1, TaskSelectionOutcome::Empty)]);
    assert_eq!(device.script.inputs().len(), 1);
    assert!(device.ends().is_empty(), "{:?}", device.ends());
}

// The brief's behaviour 3: linear admission takes a select `first` that declares `on_empty` (no
// `loop_select_on_empty`) where the loop page is mapped once to its key, and holds that page to the
// rules of any `on_empty` page: no mapping lists it, or its one mapping has another key
// (`select_on_empty_terminal`, naming `pick`); two mappings list it, written two ways (linear
// admission's `terminal_page_duplicate`) or alike (the declaration's own check,
// `contained_task_outcome_declaration_invalid`); the loop page is the task's target page, a step
// `back` leading from done to the list (`select_on_empty_target`).
#[test]
fn loop_empty_admission_holds_the_loop_page_to_one_mapping_of_the_on_empty_key() {
    linear_admission(&shop_task(3, None, true)).expect("the loop page mapped once to its key");
    let mapping = |key: &str, page: &str| {
        json!({"outcome_key": key, "effect": "no_designated_effect",
               "terminal_pages": [page]})
    };
    let mapped = |mappings: Vec<Value>| {
        let mut task = shop_task(3, None, true);
        task["scheduling_outcome"] = json!({ "mappings": mappings });
        task
    };
    let mut on_target = task(
        "list",
        vec![
            tap("open", "home", "list"),
            pick(),
            tap("ok", "detail", "list"),
            tap("close", "list", "done"),
            tap("back", "done", "list"),
        ],
        Some(loop_of(("pick", "ok"), 3, ROUND_MS, None)),
    );
    on_target["operations"][1]["select"]["on_empty"] = json!({"outcome_key": SOLD_OUT_KEY});
    on_target["scheduling_outcome"] = json!({"mappings": [mapping(SOLD_OUT_KEY, "list")]});
    let terminal = Some("reason=select_on_empty_terminal operation=pick");
    let cases: Vec<(&str, Value, &str, Option<&str>)> = vec![
        (
            "no mapping lists the loop page",
            mapped(vec![mapping(DONE_KEY, "done")]),
            LINEAR_INVALID,
            terminal,
        ),
        (
            "the loop page mapped to another key",
            mapped(vec![
                mapping(DONE_KEY, "done"),
                mapping("task_other", "list"),
            ]),
            LINEAR_INVALID,
            terminal,
        ),
        (
            "two mappings list the loop page, written two ways",
            mapped(vec![
                mapping(DONE_KEY, "done"),
                mapping(SOLD_OUT_KEY, "list"),
                mapping("task_other", "neutral/list"),
            ]),
            LINEAR_INVALID,
            Some("reason=terminal_page_duplicate"),
        ),
        (
            "two mappings list the loop page, written alike",
            mapped(vec![
                mapping(DONE_KEY, "done"),
                mapping(SOLD_OUT_KEY, "list"),
                mapping("task_other", "list"),
            ]),
            ExecutionKernelCode::ContainedTaskOutcomeDeclarationInvalid.as_str(),
            None,
        ),
        (
            "the loop page is the target page",
            on_target,
            LINEAR_INVALID,
            Some("reason=select_on_empty_target operation=pick"),
        ),
    ];
    for (case, task, code, detail) in cases {
        let error = linear_admission(&task).expect_err(case);
        assert_eq!(error.code().as_str(), code, "{case}: {error}");
        assert_eq!(error.detail(), detail, "{case}: {error}");
    }
}

// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"), the loop's exit
// `[the end first, then not]`: S1's select loop, `pick` opening each round without `on_empty`. On
// the first round's list both cards are closed on the frame the list arrived on, the loop's exit;
// on every later frame of it the first card is open. The exit is recorded and the next frame taken:
// its first slot changed (the open mark), so `pick` waits one capture interval and takes another,
// on which the slots held still. That frame selects the first card: no exit, the frame is taken up
// as the step's frame, the card confirmed on one more frame and tapped (x 3 or 4), and the round
// goes on through `ok`. On the second round's list both cards are closed on every frame: its exit
// holds on the next frame and the loop ends `contained_task_loop_condition_not_met` (one round of
// five), `close` running: Completed on done after five steps and four inputs. The records: the
// first round's `empty` then `selected`, the second round's `empty` on each of its two frames;
// four frames of the first round's list.
#[test]
fn empty_confirm_a_loop_exit_that_does_not_hold_on_the_next_frame_makes_its_round() {
    let prepared = admitted("the select loop", &select_task(5));
    let closed = || cards((ALPHA, false), (BRAVO, false));
    let screens = vec![
        vec![plain(HOME)],
        vec![closed(), cards((ALPHA, true), (BRAVO, false))],
        vec![plain(DETAIL)],
        vec![closed()],
        vec![plain(DONE)],
    ];
    let mut device = Device::direct(screens);

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected a normal end, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 5));
    assert_eq!(
        device.decisions(),
        [
            (1, TaskSelectionOutcome::Empty),
            (1, TaskSelectionOutcome::Selected { count: 1 }),
            (3, TaskSelectionOutcome::Empty),
            (3, TaskSelectionOutcome::Empty)
        ]
    );
    assert_eq!(
        device.finished(),
        [
            (0, "open", LIST_PAGE),
            (1, "pick", DETAIL_PAGE),
            (2, "ok", LIST_PAGE),
            (3, "pick", LIST_PAGE),
            (4, "close", DONE_PAGE)
        ]
    );
    let taps = tapped_x(&device);
    assert_eq!(taps.len(), 4, "{taps:?}");
    assert!((3..=4).contains(&taps[1]), "{taps:?}");
    assert_eq!(device.ends(), [pick_end(NOT_MET, 1, 5)]);
    assert_eq!(device.script.captures_after(1), 4);
}
