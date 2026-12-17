// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #463 SELECT-STAY (contracts/linear-steps.md, "Select steps", "Choosing on one page",
// "Reading the choice back"; `package` revision 50; the coordinator's work order, not the owner's
// words): a select step of a `linear_steps` package may stay on its page, its `to` its `from`, so
// that several select steps each choose one item on one page and a later step confirms them. Such
// a step declares its own `expect_after.expect_identity` (`select_stay_identity` otherwise) and
// stands in no loop's body (`loop_member`) and (fix round 1, the review's M1) in no `again` block,
// on any page of it (`again_member`). After its tap it goes on as any select step does: its
// post-input wait, then the arrival of its own page on a frame captured after that wait, the first
// frame its own `expect_identity` reads; a name other than its choice ends the run with
// `selection_identity_mismatch` before any later input, and a decision other than `selected` ends
// it before the step taps. On the entry page it ends no segment of a path a requested key set may
// leave out, as a press step does (fix round 1, the review's M2). A package without such a step is
// admitted, run and recorded as before.
//
// Every expected value comes from the work order, the review and the package values below, never
// from the code.
// The package is a synthetic `neutral` package on frames of 9 x 1: pixel 0 names the page (home,
// list, done), pixel 1 is the select steps' guard, pixels 2-3, 4-5 and 6-7 are the list's three
// cards, each a name code and an open mark, and pixel 8 is the name the list shows for the card
// chosen last, which each select step reads back through `shown/name`. A scripted OCR provider reads
// the name in the pixel its region starts on: nothing, `alpha`, `bravo` or `charlie`. The path taps
// from home into the list (`open`), presses `clear` once on the list, chooses one open card in each
// of `pick_a`, `pick_b` and `pick_c` on the list, and taps from the list to done (`confirm`). The runs
// play scripted frames on the kernel's scripted clock (EXEC-I4), as the parent gate's do.

use super::super::tests::scripted::ScriptedEvent;
use super::*;
use std::collections::BTreeMap;

const STAY_WIDTH: u32 = 9;
// The third card's name code and the texts of the four codes.
const CHARLIE: u8 = 3;
const STAY_TEXTS: [&str; 4] = ["", "alpha", "bravo", "charlie"];
// The post-input wait each select step declares.
const POST_DELAY_MS: u64 = 400;

// Reads the text of the name code in the pixel its region starts on, as the parent gate's provider
// does, with the third card's name beside the first two.
#[derive(Debug)]
struct ThreeNames;

impl VisionProvider for ThreeNames {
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
        let code = usize::from(request.frame.rgb8_pixels[pixel]);
        let text = STAY_TEXTS.get(code).copied().unwrap_or_default();
        let (blocks, confidence) = if text.is_empty() {
            (Vec::new(), None)
        } else {
            (
                vec![OcrProviderTextBlock {
                    text: text.to_owned(),
                    rect: request.region,
                    confidence: Some(0.99),
                }],
                Some(0.99),
            )
        };
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.to_owned(),
            blocks,
            confidence,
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

// One screen: the page's colour, the guard, the three cards (each a name code and whether it is
// open) and the name shown for the card chosen last.
fn stay_screen(page: [u8; 3], open: [bool; 3], shown: u8) -> ScriptedFrame {
    let lit = |open: bool| if open { GREEN } else { BLACK };
    ScriptedFrame::rgb(
        STAY_WIDTH,
        1,
        &[
            page,
            GREEN,
            [ALPHA, 0, 0],
            lit(open[0]),
            [BRAVO, 0, 0],
            lit(open[1]),
            [CHARLIE, 0, 0],
            lit(open[2]),
            [shown, 0, 0],
        ],
    )
}

// The list with the cards `open` open and the name `shown` shown.
fn stay_list(open: [bool; 3], shown: u8) -> ScriptedFrame {
    stay_screen(LIST, open, shown)
}

// A screen of `page` with no card open and no name shown.
fn stay_plain(page: [u8; 3]) -> ScriptedFrame {
    stay_screen(page, [false; 3], UNREAD)
}

// The list's three cards as fixed slots: each reads the business identity `member` of its name and
// whether it is `open`.
fn stay_layout() -> Value {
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
                            {"id": "member-b", "aliases": ["bravo"]},
                            {"id": "member-c", "aliases": ["charlie"]}],
                "recognition": {"kind": "ocr_aliases", "max_distance": 1, "minimum_margin": 1,
                                "minimum_confidence_milli": 800}}},
            {"name": "open", "value": "passed"}
        ],
        "slots": [slot(2, "card/first_name", "card/first_open"),
                  slot(4, "card/second_name", "card/second_open"),
                  slot(6, "card/third_name", "card/third_open")]
    })
}

// Every open card is a member, of equal score, chosen `none_allowed`, the lowest candidate ID last.
fn stay_policy() -> Value {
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
             "value_type": {"type": "enum_string",
                            "allowed": ["member-a", "member-b", "member-c"]}},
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

// The linear control of a path of `max_steps` operations on the 9 x 1 frames.
fn stay_control(max_steps: usize) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.linear.select.stay",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": STAY_WIDTH, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 50,
        "step_timeout_ms": STEP_MS,
        "timeout_ms": TASK_MS,
        "max_steps": max_steps
    })
}

// The press step `clear`: one trusted press on the list, which stays there.
fn clear() -> Value {
    json!({"id": "clear", "from": "list", "to": "list",
           "click": {"kind": "point", "x": 0, "y": 0},
           "unguarded_trusted_coordinate": true,
           "expect_after": {"page_id": "list", "timeout_ms": ARRIVAL_MS},
           "presses": 1})
}

// The select step `id`: from the list, guarded, it taps the chosen card and stays on the list, waits
// `POST_DELAY_MS` and reads its own choice back through `shown/name`.
fn stay_pick(id: &str) -> Value {
    json!({
        "id": id, "from": "list", "to": "list",
        "post_delay_ms": POST_DELAY_MS,
        "expect_after": {"page_id": "list", "timeout_ms": ARRIVAL_MS, "interval_ms": 50,
                         "expect_identity": {"target_id": "shown/name", "choice_of": id}},
        "guard": {"page_id": "list", "target_id": "guard/ready",
                  "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                  "color_probe": "guard/ready"},
        "select": {"layout_id": "layout/cards", "policy": {"path": "policies/select.json"}}
    })
}

// The path of the work order: `open`, the press `clear`, the three select steps that stay on the
// list, and `confirm` from the list to done.
fn stay_operations() -> Vec<Value> {
    vec![
        tap("open", "home", "list"),
        clear(),
        stay_pick("pick_a"),
        stay_pick("pick_b"),
        stay_pick("pick_c"),
        tap("confirm", "list", "done"),
    ]
}

// The task of `operations` from home to done.
fn stay_task(operations: Vec<Value>) -> Value {
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": STAY_WIDTH, "height": 1},
        "entry_page": "home",
        "target_page": "done",
        "max_steps": operations.len(),
        "candidate_layouts": [stay_layout()],
        "scheduling_outcome": {"mappings": [mapping(DONE_KEY, "done")]},
        "operations": operations
    })
}

// The page set: home, list and done, each told by pixel 0.
fn stay_pages() -> Value {
    let pages = ["home", "list", "done"].map(|page| {
        json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
               "optional": [], "forbidden": []})
    });
    json!({"schema_version": "0.3", "pages": pages})
}

// The recognition pack: the pages' colours on pixel 0, the guard on pixel 1, each card's name (OCR)
// and open mark, the name shown on pixel 8 (OCR) and the task's candidate layouts.
fn stay_pack(layouts: &Value) -> Value {
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let text = |id: &str, x: u32| {
        json!({"type": "ocr", "id": id, "region": {"x": x, "y": 0, "width": 1, "height": 1},
               "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
               "expected": ["0"], "case_sensitive": false, "minimum_confidence": 0.0,
               "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256})
    };
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": STAY_WIDTH, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/home", 0, HOME),
            colour("page/list", 0, LIST),
            colour("page/done", 0, DONE),
            colour("guard/ready", 1, GREEN),
            text("card/first_name", 2),
            colour("card/first_open", 3, GREEN),
            text("card/second_name", 4),
            colour("card/second_open", 5, GREEN),
            text("card/third_name", 6),
            colour("card/third_open", 7, GREEN),
            text("shown/name", 8)
        ],
        "candidate_layouts": layouts
    })
}

// The package of `task`, with the select steps' policy document.
fn stay_package(task: &Value) -> Vec<u8> {
    let steps = task["operations"].as_array().map_or(0, Vec::len);
    zip_entries(&[
        ("control.json", bytes(&stay_control(steps))),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(task)),
        (
            "resources/operations/task/policies/select.json",
            bytes(&stay_policy()),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            bytes(&stay_pack(&task["candidate_layouts"])),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&stay_pages()),
        ),
    ])
}

// The package of the work order's path, as contained task admission prepares it, with the scripted
// OCR provider.
fn stay_prepared() -> PreparedContainedTask {
    PreparedContainedTask::load_with_vision_provider(
        "neutral.instance",
        &stay_package(&stay_task(stay_operations())),
        Arc::new(ThreeNames),
    )
    .unwrap_or_else(|error| panic!("the package of select steps that stay: refused: {error}"))
}

// The step plan of `task` as linear admission reads it, or its refusal.
fn stay_admission(task: Value) -> Result<linear::LinearPlan, ContainedTaskError> {
    let steps = task["operations"].as_array().map_or(0, Vec::len);
    let control = parse_task_control_declaration(stay_control(steps)).expect("a valid control");
    let program: TaskProgram = serde_json::from_value(task).expect("a task program");
    let page_set: PageSet = serde_json::from_value(stay_pages()).expect("page set");
    let detector = PageDetector::new(page_set).expect("page detector");
    program.validate_linear(&control, &detector)
}

// The screens of the work order's path: home; the list after `open`, nothing open; after `clear`
// the first card open; after `pick_a`'s tap the second card open and `alpha` shown (`after_a`);
// after `pick_b`'s the third open and `after_b` shown; after `pick_c`'s nothing open and `charlie`
// shown; done after `confirm`.
fn stay_screens(after_a: [bool; 3], after_b: u8) -> Vec<Vec<ScriptedFrame>> {
    vec![
        vec![stay_plain(HOME)],
        vec![stay_list([false; 3], UNREAD)],
        vec![stay_list([true, false, false], UNREAD)],
        vec![stay_list(after_a, ALPHA)],
        vec![stay_list([false, false, true], after_b)],
        vec![stay_list([false; 3], CHARLIE)],
        vec![stay_plain(DONE)],
    ]
}

// The screens on which each select step's choice reads back.
fn stay_screens_read_back() -> Vec<Vec<ScriptedFrame>> {
    stay_screens([false, true, false], BRAVO)
}

// Each effect intent's step index and operation, in order.
fn stay_intended(device: &Device) -> Vec<(u32, &str)> {
    device
        .intents()
        .iter()
        .map(|(step, operation, _)| (*step, *operation))
        .collect()
}

// Test 1, admission: the work order's path, its three select steps staying on the list each with
// its own `expect_identity`, is admitted. Refused, each `contained_task_linear_invalid` with its
// reason and the operation at fault: `pick_b` staying without its `expect_identity`
// (`select_stay_identity`), `pick_b` as the body of a loop, its own `expect_identity` declared
// (`loop_member`), and (fix round 1, the review's M1) an `again` block from `pick_a` to `confirm`,
// its page the list and `confirm` leading to done, whose first step stays on the list
// (`again_member` at `pick_a`).
#[test]
fn ss_admission_takes_a_select_step_that_stays_only_with_its_own_identity_and_out_of_a_loop() {
    stay_admission(stay_task(stay_operations()))
        .expect("select steps that stay, each reading its own choice back, are admitted");

    let mut unread = stay_operations();
    unread[3]["expect_after"]
        .as_object_mut()
        .expect("pick_b's expect_after")
        .remove("expect_identity")
        .expect("pick_b's own expect_identity");
    let mut looped = stay_task(stay_operations());
    looped["loop"] = json!({"first": "pick_b", "last": "pick_b", "rounds": {"at_most": 2},
                            "round_ms": 1_000});
    let mut again = stay_task(stay_operations());
    again["again"] = json!({"first": "pick_a", "last": "confirm", "at_most": 2,
                            "settle_ms": 100});
    for (case, task, detail) in [
        (
            "a select step that stays without its own expect_identity",
            stay_task(unread),
            "reason=select_stay_identity operation=pick_b",
        ),
        (
            "a select step that stays as the body of a loop",
            looped,
            "reason=loop_member operation=pick_b",
        ),
        (
            "select steps that stay in an again block",
            again,
            "reason=again_member operation=pick_a",
        ),
    ] {
        let error = stay_admission(task)
            .err()
            .unwrap_or_else(|| panic!("{case}: admitted"));
        assert_eq!(error.code().as_str(), LINEAR_INVALID, "{case}: {error}");
        assert_eq!(error.detail(), Some(detail), "{case}: {error}");
    }
}

// Test 2: `open` taps into the list, `clear` presses once, and each select step taps the one open
// card (the first, the second, the third, inside its click box) and stays on the list, where the
// name shown is the card it chose: `alpha`, `bravo`, `charlie`. Each reads it on the first frame
// after its tap, the frame its arrival passed on, and the next step decides on that frame after one
// fresh frame of its own; `confirm` is pressed and the run ends Completed on done after six steps.
#[test]
fn ss_three_select_steps_choose_on_one_page_and_the_confirm_step_is_pressed() {
    let task = stay_prepared();
    let mut device = Device::new(stay_screens_read_back());

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 6, None));
    let inputs = device.inputs();
    assert_eq!(inputs.len(), 6, "{inputs:?}");
    assert!(
        matches!(inputs[2], InputAction::Tap { x: 2..=3, y: 0 }),
        "{:?}",
        inputs[2]
    );
    assert!(
        matches!(inputs[3], InputAction::Tap { x: 4..=5, y: 0 }),
        "{:?}",
        inputs[3]
    );
    assert!(
        matches!(inputs[4], InputAction::Tap { x: 6..=7, y: 0 }),
        "{:?}",
        inputs[4]
    );
    assert_eq!(
        stay_intended(&device),
        [
            (0, "open"),
            (1, "clear"),
            (2, "pick_a"),
            (3, "pick_b"),
            (4, "pick_c"),
            (5, "confirm")
        ]
    );
    assert_eq!(
        device.finished(),
        [
            (0, "open", LIST_PAGE),
            (1, "clear", LIST_PAGE),
            (2, "pick_a", LIST_PAGE),
            (3, "pick_b", LIST_PAGE),
            (4, "pick_c", LIST_PAGE),
            (5, "confirm", DONE_PAGE)
        ]
    );
    // After `pick_a`'s and `pick_b`'s taps: the frame read back, then the next select step's fresh
    // frame; after `pick_c`'s: the frame read back alone, on which `confirm` is pressed.
    assert_eq!(device.script.captures_after(3), 2);
    assert_eq!(device.script.captures_after(4), 2);
    assert_eq!(device.script.captures_after(5), 1);
}

// Test 3: after `pick_b`'s tap the list still shows `alpha`, `pick_a`'s choice, where `pick_b`
// chose `member-b`: on the first frame after its tap the step fails `different`, `member-b`
// expected and `member-a` observed, after its `StepFinished` on the list. `pick_c` never taps and
// `confirm` is never pressed: four inputs, no effect intent after `pick_b`'s.
#[test]
fn ss_the_second_select_step_reading_another_name_fails_and_nothing_after_it_is_sent() {
    let task = stay_prepared();
    let mut device = Device::new(stay_screens([false, true, false], ALPHA));

    let error = failed("the earlier choice's name", task.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionIdentityMismatch.as_str(),
        "{error}"
    );
    assert_eq!(
        value(&error, "stage"),
        json!("select_expect_identity"),
        "{error}"
    );
    assert_eq!(
        value(&error, "identity_state"),
        json!("different"),
        "{error}"
    );
    assert_eq!(
        value(&error, "expected_identity"),
        json!("member-b"),
        "{error}"
    );
    assert_eq!(
        value(&error, "observed_identity"),
        json!("member-a"),
        "{error}"
    );
    assert_eq!(device.inputs().len(), 4, "{:?}", device.inputs());
    assert_eq!(
        stay_intended(&device),
        [(0, "open"), (1, "clear"), (2, "pick_a"), (3, "pick_b")]
    );
    assert_eq!(
        device.finished(),
        [
            (0, "open", LIST_PAGE),
            (1, "clear", LIST_PAGE),
            (2, "pick_a", LIST_PAGE),
            (3, "pick_b", LIST_PAGE)
        ]
    );
    assert_eq!(device.script.captures_after(4), 1);
}

// Test 4: after `pick_a`'s tap no card is open, so `pick_b` decides `empty` and declares no
// `on_empty`: it fails `selection_not_selected` before it taps. Three inputs, `pick_a`'s the last;
// no effect intent of `pick_b`, `pick_c` or `confirm`.
#[test]
fn ss_a_second_select_step_that_selects_nothing_taps_nothing_and_nothing_after_it_is_sent() {
    let task = stay_prepared();
    let mut device = Device::new(stay_screens([false; 3], BRAVO));

    let error = failed("nothing open for pick_b", task.run(&mut device));

    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionNotSelected.as_str(),
        "{error}"
    );
    assert_eq!(device.inputs().len(), 3, "{:?}", device.inputs());
    assert_eq!(
        stay_intended(&device),
        [(0, "open"), (1, "clear"), (2, "pick_a")]
    );
}

// Test 5 (the scripted clock): the clock moves only by the pauses the run asks for, and a frame
// is taken where its recognition is recorded. Between each select step's tap and the first frame
// recognised after it, the run paused at least the step's `post_delay_ms` (400 ms), and no frame
// was recognised in between: the first frame its own `expect_identity` reads is captured after its
// post-input wait.
#[test]
fn ss_the_first_frame_read_back_is_captured_after_the_post_input_wait() {
    let task = stay_prepared();
    let mut device = Device::new(stay_screens_read_back());

    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 6, None));
    let events = device.script.events();
    let taps = events
        .iter()
        .enumerate()
        .filter(|(_, event)| **event == ScriptedEvent::Input)
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    assert_eq!(taps.len(), 6, "{events:?}");
    for (pick, tap) in [
        ("pick_a", taps[2]),
        ("pick_b", taps[3]),
        ("pick_c", taps[4]),
    ] {
        let first = events[tap + 1..]
            .iter()
            .position(|event| *event == ScriptedEvent::Recognized)
            .map(|offset| tap + 1 + offset)
            .unwrap_or_else(|| panic!("{pick}: no frame after its tap: {events:?}"));
        let waited = events[tap + 1..first]
            .iter()
            .filter_map(|event| match event {
                ScriptedEvent::Paused(pause) => Some(*pause),
                _ => None,
            })
            .sum::<Duration>();
        assert!(
            waited >= Duration::from_millis(POST_DELAY_MS),
            "{pick}: {waited:?} before the first frame after its tap: {events:?}"
        );
    }
}

// Test 6: a package without a select step that stays, K1's base package on the parent gate's A.2
// screens, is admitted as it was (the path with and without `on_empty`; a click step that stays
// without `presses` is still `to_equals_from`), and runs and records as it did: one decision
// record of `pick`, selected and confirmed matched, the same traces, effect intents, inputs and
// finished steps, the frames taken on each screen (the entry's, the list's two, the detail's and
// done's), and Completed on done after its three steps.
#[test]
fn ss_a_package_without_a_select_step_that_stays_is_admitted_run_and_recorded_as_before() {
    for on_empty in [false, true] {
        linear_admission(control(3), base_task(on_empty))
            .unwrap_or_else(|error| panic!("on_empty {on_empty}: refused: {error}"));
    }
    let mut staying = base_task(false);
    staying["operations"][2]["to"] = json!("detail");
    staying["operations"][2]["expect_after"]["page_id"] = json!("detail");
    let error = linear_admission(control(3), staying).expect_err("a click step that stays");
    assert_eq!(error.code().as_str(), LINEAR_INVALID, "{error}");
    assert_eq!(
        error.detail(),
        Some("reason=to_equals_from operation=close"),
        "{error}"
    );

    let task = base_package();
    let mut device = Device::new(path(
        vec![list((ALPHA, true), (BRAVO, false))],
        vec![plain(DETAIL)],
    ));
    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("expected the run to end normally, got {error:?}"));

    assert_eq!(outcome, completed(DONE_PAGE, 3, None));
    assert_eq!(
        device.kinds(),
        [
            "step_started",
            "effect_intent",
            "effect_completed",
            "step_finished",
            "step_started",
            "selection_evaluated",
            "effect_intent",
            "effect_completed",
            "step_finished",
            "step_started",
            "effect_intent",
            "effect_completed",
            "step_finished",
            "finalizing"
        ]
    );
    let records = device.records();
    let [(1, record)] = records.as_slice() else {
        panic!("one decision record of step 1: {:?}", device.kinds());
    };
    assert_eq!(
        record.selection_result,
        TaskSelectionOutcome::Selected { count: 1 }
    );
    assert!(
        matches!(
            record.confirmation,
            TaskSelectionConfirmation::Matched { .. }
        ),
        "{:?}",
        record.confirmation
    );
    assert_eq!(device.inputs().len(), 3, "{:?}", device.inputs());
    assert!(
        matches!(device.inputs()[1], InputAction::Tap { x: 2..=3, y: 0 }),
        "{:?}",
        device.inputs()[1]
    );
    assert_eq!(
        stay_intended(&device),
        [(0, "open"), (1, "pick"), (2, "close")]
    );
    assert_eq!(
        device.finished(),
        [
            (0, "open", LIST_PAGE),
            (1, "pick", DETAIL_PAGE),
            (2, "close", DONE_PAGE)
        ]
    );
    let captured = (0..4)
        .map(|inputs| device.script.captures_after(inputs))
        .collect::<Vec<_>>();
    assert_eq!(captured, [1, 2, 1, 1]);
}

// Test 8 (fix round 1, the review's M2), the segments a requested key set may leave out: a path
// whose entry and target page is the list, `pick_a` and `pick_b` staying on it, `confirm` from the
// list to done and `back` to the list, is one segment from `pick_a` to `back`, as a press step on
// the entry page ends none. With no page read by a mark that one segment is left out whole; with
// done read by a mark, it reaches done and none is left out. A select step that ended a segment of
// its own would leave out its choice and still let `confirm` press.
#[test]
fn ss_select_steps_that_stay_on_the_entry_page_end_no_segment() {
    let mut task = stay_task(vec![
        stay_pick("pick_a"),
        stay_pick("pick_b"),
        tap("confirm", "list", "done"),
        tap("back", "done", "list"),
    ]);
    task["entry_page"] = json!("list");
    task["target_page"] = json!("list");
    task["scheduling_outcome"] = json!({"mappings": [mapping(DONE_KEY, "list")]});
    let plan = stay_admission(task)
        .unwrap_or_else(|error| panic!("select steps that stay on the entry page: {error}"));

    assert_eq!(
        plan.segments_without_reads(|_| false),
        BTreeMap::from([(0, 4)])
    );
    assert!(
        plan.segments_without_reads(|page| page == DONE_PAGE)
            .is_empty()
    );
}
