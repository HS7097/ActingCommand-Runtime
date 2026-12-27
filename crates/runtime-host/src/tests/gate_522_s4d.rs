// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 S4d (`contracts/display-adapter.md` sections 10 and 11; `package` 51): through the
//! host's real entries, an input whose own click declares its anchor (`display_anchor`) and a
//! recognition target's `click` that declares its own (`click_display_anchor`).
//!
//! Every host here, but those of the test of a target's click on the base's display and on a pure
//! scale, is on a 1400x650 display under the instance's rule by the factor 1000 (`s` = 1),
//! its anchors on the screen: the scale frame is the device frame, 1400x650, a room of 120 across and
//! of -70 down, so an anchor kept to the middle moves a coordinate by 60 across and -35 down, one
//! kept to the end by 120 and -70, one kept to the start by nothing. The run hosts are Workflow #392
//! DA-2b-B's (their frames show the page of their input count in their 3x3 top-left block); the Lab
//! hosts are Workflow #392 DA-2b-C1's (`home` before any input, `terminal` after one), showing the
//! icon at (430, 300), its top-left quadrant dark. Every expected pixel below is worked out by hand
//! from those numbers, never by the code under test.

use super::gate_392_da2b_b as da2b_b;
use super::gate_392_da2b_c1 as c1;
use super::gate_392_da3::{InputRun, input_records, run};
use super::gate_412_b3_s2 as lab;
use super::*;
use actingcommand_contract::DisplayAnchor;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::page_projection::{ElementRole, PageProjection};
use actingcommand_ledger_forensics::{
    ForensicEventFilter, ForensicEventsRequest, ForensicOutput, ForensicReport, ForensicRequest,
    MAX_FORENSIC_EVENTS,
};
use actingcommand_runtime_client::{VerifiedLabOperation, VerifiedPageObservation};
use serde_json::{Value, json};

/// The run hosts' one instance, which Workflow #392 DA-3's `run` presses on.
const RUN_ALIAS: &str = "neutral.instance";
/// The colours the run hosts' frames show before any input and after each (Workflow #392
/// DA-2b-B's five pages); the Lab hosts show the first before any input and the second after one.
const PAGES: [[u8; 3]; 5] = [
    [255, 0, 0],
    [0, 255, 0],
    [255, 0, 255],
    [255, 255, 0],
    [0, 0, 255],
];
/// The colour of the icon's top-left quadrant.
const DARK: [u8; 3] = [30, 30, 30];
/// Every host's display.
const SIZE: (u32, u32) = (1400, 650);
/// Where the Lab hosts' frames show the icon: its left and top device pixel and its side.
const LAB_ICON_AT: (usize, usize, usize) = (430, 300, c1::ICON);
/// The seed the declared operation is given.
const SEED: u64 = 23;

/// A rectangle as a package writes it.
fn rect((x, y, width, height): (u32, u32, u32, u32)) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

/// The instance's rule: by the factor 1000, the anchors on the screen.
fn by_factor_one() -> Value {
    json!({"scale": {"by": "factor", "factor_milli": 1000}, "anchor_area": "screen"})
}

/// A package of `entries` (path, JSON).
fn zipped(entries: &[(&str, Value)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in entries {
        zip.start_file(*path, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(contents).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

/// The control of a 1280x720 package of the game `neutral`, server `test`.
fn control(package_id: &str, max_steps: u32) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_id,
        "execution_mode": "navigable_route",
        "game": c1::GAME,
        "server": "test",
        "resolution": {"width": c1::BASE.0, "height": c1::BASE.1},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 20_000,
        "timeout_ms": 40_000,
        "max_steps": max_steps
    })
}

/// A trusted operation from `from` to `to` whose click is `click`.
fn trusted(id: &str, from: &str, to: &str, click: Value) -> Value {
    json!({"id": id, "from": from, "to": to, "click": click,
           "unguarded_trusted_coordinate": true, "retryable": false})
}

/// The page targets of `names`, each a colour mark at (0, 0) showing [`PAGES`] in order, and the
/// pages that require them, `home` also taking `optional`.
fn page_set(names: &[&str], optional: &[&str]) -> (Vec<Value>, Value) {
    let mark = rect((0, 0, 1, 1));
    let targets = names
        .iter()
        .zip(PAGES)
        .map(|(name, colour)| {
            json!({"type": "color", "id": format!("page/{name}"), "region": mark,
                   "expected": colour})
        })
        .collect::<Vec<_>>();
    let optional_of = |name: &str| {
        if name == "home" {
            json!(optional)
        } else {
            json!([])
        }
    };
    let pages = json!({
        "schema_version": "0.3",
        "pages": names.iter().map(|name| json!({
            "id": format!("neutral/{name}"), "required": [format!("page/{name}")],
            "optional": optional_of(name), "forbidden": []
        })).collect::<Vec<_>>()
    });
    (targets, pages)
}

/// A package `package_id` of the pages `names` whose task runs `operations`, its recognition pack
/// holding `extra` targets too, and the navigation `navigation` when given.
fn package(
    package_id: &str,
    names: &[&str],
    operations: Vec<Value>,
    (extra, optional): (Vec<Value>, &[&str]),
    navigation: Option<Value>,
) -> Vec<u8> {
    let space = json!({"width": c1::BASE.0, "height": c1::BASE.1});
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": c1::GAME,
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "terminal",
        "operations": operations
    });
    let (mut targets, pages) = page_set(names, optional);
    targets.extend(extra);
    let recognition = json!({
        "schema_version": "0.7",
        "game": c1::GAME,
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": targets
    });
    // One step more than the task's operations, as the fixtures of the gates before this one.
    let max_steps = u32::try_from(operations_count(&task) + 1).expect("a few steps");
    let mut entries = vec![
        ("control.json", control(package_id, max_steps)),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", recognition),
        ("resources/recognition/neutral.test.pages.json", pages),
    ];
    if let Some(navigation) = navigation {
        entries.push((
            "resources/navigation/neutral.test.navigation.json",
            navigation,
        ));
    }
    zipped(&entries)
}

/// How many operations `task` runs.
fn operations_count(task: &Value) -> usize {
    task["operations"].as_array().map_or(0, Vec::len)
}

/// The anchors each effect intent's sampling regions carry, in order, as `host`'s ledger holds them.
fn effect_anchors(host: &RuntimeHost) -> Vec<Vec<Option<DisplayAnchor>>> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::TaskEffectIntent),
        ..EventQuery::default()
    })
    .expect("the effect intents")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Task(TaskPayload::Semantic(payload)) => payload.sampling().map(|sampling| {
            sampling
                .source_regions()
                .iter()
                .map(|region| region.display_anchor())
                .collect()
        }),
        _ => None,
    })
    .collect()
}

/// The task evidence of `run` as `actingledger task-evidence` reads it from its first record: the
/// state of each input's relation to its step, and whether a `source_mismatch` was reported.
fn task_evidence(temp: &TempDir, run: &InputRun) -> (Vec<&'static str>, bool) {
    let request = ForensicRequest::task_evidence(
        temp.path(),
        ForensicEventsRequest::new(
            ForensicEventFilter::default(),
            run.first_sequence - 1,
            None,
            MAX_FORENSIC_EVENTS,
        )
        .expect("a task evidence page"),
    );
    let ForensicOutput::Machine(ForensicReport::TaskEvidence(report)) =
        actingcommand_ledger_forensics::run(request).expect("the task evidence")
    else {
        panic!("a task evidence report");
    };
    (
        report
            .inputs
            .iter()
            .map(|input| input.source_step.state)
            .collect(),
        report.gaps.contains(&"source_mismatch"),
    )
}

/// The device input of the base input `action` whose every point moves by `(across, down)`, as an
/// anchor moves it on these hosts' frames (`s` = 1).
fn moved(action: &InputAction, (across, down): (i32, i32)) -> InputAction {
    match action.clone() {
        InputAction::Tap { x, y } => InputAction::Tap {
            x: x + across,
            y: y + down,
        },
        InputAction::LongTap { x, y, duration_ms } => InputAction::LongTap {
            x: x + across,
            y: y + down,
            duration_ms,
        },
        InputAction::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        } => InputAction::Swipe {
            x1: x1 + across,
            y1: y1 + down,
            x2: x2 + across,
            y2: y2 + down,
            duration_ms,
        },
        other => panic!("a tap, a long press or a swipe: {other:?}"),
    }
}

/// The run test's package: from `home` a `point` (1254, 310) under `top`, from `second` a long press
/// at (512, 410) under `right`, from `third` a drag from (100, 200, 20, 20) to (1180, 500, 20, 20)
/// under `left`, and from `fourth` a `rect` (600, 600, 40, 40) under `bottom_right`, each to the
/// next page and the last to `terminal`.
fn anchored_run_package() -> Vec<u8> {
    package(
        "neutral.test.s4d_run",
        &["home", "second", "third", "fourth", "terminal"],
        vec![
            trusted(
                "tap",
                "home",
                "second",
                json!({"kind": "point", "x": 1254, "y": 310, "display_anchor": "top"}),
            ),
            trusted(
                "hold",
                "second",
                "third",
                json!({"kind": "long_press", "x": 512, "y": 410, "duration_ms": 600,
                       "display_anchor": "right"}),
            ),
            trusted(
                "swipe",
                "third",
                "fourth",
                json!({"kind": "drag", "from_rect": rect((100, 200, 20, 20)),
                       "to_rect": rect((1180, 500, 20, 20)), "duration_ms": 300,
                       "display_anchor": "left"}),
            ),
            trusted(
                "press",
                "fourth",
                "terminal",
                json!({"kind": "rect", "x": 600, "y": 600, "width": 40, "height": 40,
                       "display_anchor": "bottom_right"}),
            ),
        ],
        (Vec::new(), &[]),
        None,
    )
}

/// On the run host the four inputs complete the run on `terminal`. The effect intents keep the base
/// inputs: the point as the one-pixel box at (1254, 310) and the long press as the one at
/// (512, 410), the drag's two boxes and the `rect`'s box, each region carrying its click's anchor.
/// The device receives, and the input intents record, each base input moved by its anchor alone:
/// the point under `top` by 60 across, to (1314, 310) (without the member its own zone, the last
/// third across, would move it by 120); the long press under `right` by 120 and -35, to (632, 375);
/// both ends of the drag under `left` by -35 down only (its end's box, in the last third across,
/// moves nothing across); the `rect` under `bottom_right` by 120 and -70. The task evidence pairs
/// every input with its step (`linked`), with no `source_mismatch`.
#[test]
fn s4d_a_run_sends_each_input_in_its_own_anchor_and_the_task_evidence_pairs_it() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state, _) = da2b_b::device_host_with(
        &temp,
        SIZE,
        None,
        Some(by_factor_one()),
        (RUN_ALIAS, true, None),
    );
    let run = run(&host, &temp, "anchored", &anchored_run_package());
    let anchors = effect_anchors(&host);
    host.close().expect("close runtime host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    assert_eq!(
        run.effects
            .iter()
            .map(|effect| effect.boxes.clone())
            .collect::<Vec<_>>(),
        [
            Some(vec![(1254, 310, 1, 1)]),
            Some(vec![(512, 410, 1, 1)]),
            Some(vec![(100, 200, 20, 20), (1180, 500, 20, 20)]),
            Some(vec![(600, 600, 40, 40)]),
        ]
    );
    assert_eq!(
        anchors,
        [
            vec![Some(DisplayAnchor::Top)],
            vec![Some(DisplayAnchor::Right)],
            vec![Some(DisplayAnchor::Left), Some(DisplayAnchor::Left)],
            vec![Some(DisplayAnchor::BottomRight)],
        ]
    );
    let actions = run
        .effects
        .iter()
        .map(|effect| effect.action.clone())
        .collect::<Vec<_>>();
    assert_eq!(actions[0], InputAction::Tap { x: 1254, y: 310 });
    assert_eq!(
        actions[1],
        InputAction::LongTap {
            x: 512,
            y: 410,
            duration_ms: 600
        }
    );
    let expected = vec![
        InputAction::Tap { x: 1314, y: 310 },
        InputAction::LongTap {
            x: 632,
            y: 375,
            duration_ms: 600,
        },
        moved(&actions[2], (0, -35)),
        moved(&actions[3], (120, -70)),
    ];
    assert_eq!(run.inputs, expected, "the input intents");
    assert_eq!(
        *state.input_actions.lock().expect("fake input actions"),
        expected,
        "the device"
    );
    let (states, mismatch) = task_evidence(&temp, &run);
    assert_eq!(states, ["linked"; 4], "the task evidence");
    assert!(!mismatch, "no source_mismatch");
}

/// The operation `open`'s `rect` (100, 690, 20, 20) under `top` keeps its rows, 690 .. 710, past the
/// frame's 650: the run fails `display_map_unresolved` (`outside_frame`) at `display_input_map`,
/// naming the operation (`pack_operation_id` `open`), in its receipt and its terminal record; no
/// effect intent is recorded and nothing is sent, so the later step, whose tap would record one and
/// be sent, never ran. Without the member the box, its centre in the last third down, would move by
/// -70 and fit.
#[test]
fn s4d_a_run_whose_own_anchored_box_does_not_fit_ends_naming_its_operation_and_sends_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state, _) = da2b_b::device_host_with(
        &temp,
        SIZE,
        None,
        Some(by_factor_one()),
        (RUN_ALIAS, true, None),
    );
    let bytes = package(
        "neutral.test.s4d_outside",
        &["home", "second", "terminal"],
        vec![
            trusted(
                "open",
                "home",
                "second",
                json!({"kind": "rect", "x": 100, "y": 690, "width": 20, "height": 20,
                       "display_anchor": "top"}),
            ),
            trusted(
                "next",
                "second",
                "terminal",
                json!({"kind": "rect", "x": 100, "y": 300, "width": 40, "height": 40}),
            ),
        ],
        (Vec::new(), &[]),
        None,
    );
    let run = run(&host, &temp, "outside", &bytes);
    let terminals = da2b_b::failed_terminals(&host);
    host.close().expect("close runtime host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        run.receipt
    );
    let outside = |outcome: &Outcome| {
        outcome.code().as_str() == "display_map_unresolved"
            && outcome.value("display_problem").and_then(Value::as_str) == Some("outside_frame")
            && outcome.value("stage").and_then(Value::as_str) == Some("display_input_map")
            && outcome.value("pack_operation_id").and_then(Value::as_str) == Some("open")
    };
    assert!(outside(run.receipt.outcome()), "{:?}", run.receipt);
    assert!(
        terminals.iter().any(outside),
        "the terminal record: {terminals:?}"
    );
    assert!(
        run.effects.is_empty(),
        "no effect intent: {:?}",
        run.effects
    );
    assert!(run.inputs.is_empty(), "no input intent");
    assert_eq!(
        state
            .input_actions
            .lock()
            .expect("fake input actions")
            .len(),
        0
    );
}

/// One drag from `home` to `terminal` under `top` over 300 ms, once each way with one end that does
/// not fit and once with both that do. `top` moves a box by 60 across and nothing down: the box
/// `HIGH` lands at (160, 200, 20, 20) and `LOW` at (1240, 500, 20, 20), inside the frame; `EDGE`
/// keeps its rows 640 .. 660, ten of them past the frame's 650, so it does not lie wholly inside,
/// where a box cut to the frame would still take a point (without the member, its centre in the
/// last third down, it would move by -70 and fit).
/// - From `HIGH` to `EDGE` and from `EDGE` to `HIGH` alike the whole drag is refused: the run fails
///   `display_map_unresolved` (`outside_frame`) at `display_input_map`, naming the operation
///   (`pack_operation_id` `swipe`), in its receipt and its terminal record, with no effect intent, no
///   input intent and no input of any kind on the device, neither the end that fits nor one moved to
///   the frame's edge.
/// - From `HIGH` to `LOW` the run completes on `terminal`: its one effect intent keeps the base
///   drag, both its regions carrying `top`, and the input intent and the device hold that drag with
///   both ends moved by 60 across, each inside its box where `top` places it.
#[test]
fn s4d_a_drag_one_end_of_which_does_not_fit_is_refused_whole_whichever_end_it_is() {
    const HIGH: (u32, u32, u32, u32) = (100, 200, 20, 20);
    const LOW: (u32, u32, u32, u32) = (1180, 500, 20, 20);
    const EDGE: (u32, u32, u32, u32) = (1180, 640, 20, 20);
    for (case, from, to, fits) in [
        ("its end does not fit", HIGH, EDGE, false),
        ("its press does not fit", EDGE, HIGH, false),
        ("both ends fit", HIGH, LOW, true),
    ] {
        let temp = TempDir::new().expect("tempdir");
        let (host, state, _) = da2b_b::device_host_with(
            &temp,
            SIZE,
            None,
            Some(by_factor_one()),
            (RUN_ALIAS, true, None),
        );
        let bytes = package(
            "neutral.test.s4d_drag",
            &["home", "terminal"],
            vec![trusted(
                "swipe",
                "home",
                "terminal",
                json!({"kind": "drag", "from_rect": rect(from), "to_rect": rect(to),
                       "duration_ms": 300, "display_anchor": "top"}),
            )],
            (Vec::new(), &[]),
            None,
        );
        let run = run(&host, &temp, "drag", &bytes);
        let anchors = effect_anchors(&host);
        let terminals = da2b_b::failed_terminals(&host);
        host.close().expect("close runtime host");
        let sent = state
            .input_actions
            .lock()
            .expect("fake input actions")
            .clone();
        let performed = state.input_count.load(Ordering::Acquire);

        if !fits {
            assert_eq!(
                run.receipt.state(),
                RuntimeReceiptState::Failed,
                "{case}: {:?}",
                run.receipt
            );
            let outside = |outcome: &Outcome| {
                outcome.code().as_str() == "display_map_unresolved"
                    && outcome.value("display_problem").and_then(Value::as_str)
                        == Some("outside_frame")
                    && outcome.value("stage").and_then(Value::as_str) == Some("display_input_map")
                    && outcome.value("pack_operation_id").and_then(Value::as_str) == Some("swipe")
            };
            assert!(outside(run.receipt.outcome()), "{case}: {:?}", run.receipt);
            assert!(
                terminals.iter().any(outside),
                "{case}: the terminal record: {terminals:?}"
            );
            assert!(
                run.effects.is_empty(),
                "{case}: no effect intent: {:?}",
                run.effects
            );
            assert!(
                run.inputs.is_empty(),
                "{case}: no input intent: {:?}",
                run.inputs
            );
            assert!(sent.is_empty(), "{case}: nothing sent: {sent:?}");
            assert_eq!(performed, 0, "{case}: no input of any kind");
            continue;
        }

        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Completed,
            "{case}: {:?}",
            run.receipt
        );
        let [effect] = run.effects.as_slice() else {
            panic!("{case}: one effect intent, got {:?}", run.effects);
        };
        assert_eq!(
            effect.boxes,
            Some(vec![(100, 200, 20, 20), (1180, 500, 20, 20)]),
            "{case}: the base boxes"
        );
        assert_eq!(
            anchors,
            [vec![Some(DisplayAnchor::Top), Some(DisplayAnchor::Top)]],
            "{case}: both regions carry the anchor"
        );
        let expected = moved(&effect.action, (60, 0));
        assert_eq!(
            run.inputs,
            std::slice::from_ref(&expected),
            "{case}: the input intent"
        );
        assert_eq!(sent, std::slice::from_ref(&expected), "{case}: the device");
        assert_eq!(performed, 1, "{case}: one input");
        let InputAction::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        } = expected
        else {
            panic!("{case}: a swipe, got {expected:?}");
        };
        assert!(
            (160..180).contains(&x1) && (200..220).contains(&y1),
            "{case}: the press ({x1}, {y1}) in its box"
        );
        assert!(
            (1240..1260).contains(&x2) && (500..520).contains(&y2),
            "{case}: the end ({x2}, {y2}) in its box"
        );
        assert_eq!(duration_ms, 300, "{case}");
    }
}

/// The Lab test's package: page `home` (its mark the Lab hosts' first colour) with the optional
/// colour target `panel`, reading the icon's dark quadrant at (380, 305, 1, 1) under `top` (placed at
/// (440, 305); without the member, at (380, 305), it would read the black background), its click
/// (700, 400, 40, 40) declaring `bottom` of its own; and from `home` to `terminal` three navigation
/// edges, the source `neutral/spec`:
/// - `to_box`, a `rect` click (600, 300, 40, 40) under `bottom`;
/// - `to_low`, a `rect` click (600, 690, 20, 20) under `top`, which keeps its rows past 650;
/// - `to_panel`, a `target` click on `panel`.
///
/// Its task's one operation, `op_a`, is the `point` (1254, 310) under `top`.
fn lab_package() -> Vec<u8> {
    let edge = |id: &str, click: Value| {
        json!({"id": id, "from_page": "neutral/home", "to_page": "neutral/terminal",
               "click": click, "source": "neutral/spec"})
    };
    let navigation = json!({
        "schema_version": "0.6",
        "game": c1::GAME,
        "server": "test",
        "navigation": [
            edge("to_box", json!({"kind": "rect", "x": 600, "y": 300, "width": 40,
                                  "height": 40, "display_anchor": "bottom"})),
            edge("to_low", json!({"kind": "rect", "x": 600, "y": 690, "width": 20,
                                  "height": 20, "display_anchor": "top"})),
            edge("to_panel", json!({"kind": "target", "target_id": "panel"}))
        ]
    });
    let panel = json!({"type": "color", "id": "panel", "region": rect((380, 305, 1, 1)),
                       "expected": DARK, "display_anchor": "top",
                       "click": rect((700, 400, 40, 40)), "click_display_anchor": "bottom"});
    package(
        "neutral.test.s4d_lab",
        &["home", "terminal"],
        vec![trusted(
            lab::OPERATION,
            "home",
            "terminal",
            json!({"kind": "point", "x": 1254, "y": 310, "display_anchor": "top"}),
        )],
        (vec![panel], &["panel"]),
        Some(navigation),
    )
}

/// What one Lab host answered and recorded.
struct LabRequests {
    /// The `observe --capture` asked before the press, when asked.
    observed: Option<VerifiedPageObservation>,
    /// The Lab operation: pressing an element, or running the declared operation.
    pressed: VerifiedLabOperation,
    /// The inputs the host's input intents record.
    recorded: Vec<InputAction>,
    /// The inputs the device received.
    sent: Vec<InputAction>,
}

/// A Lab host's display: its size, the rule its instance writes when it writes one, and where its
/// frames show the icon when they do.
type LabDisplay = ((u32, u32), Option<Value>, Option<(usize, usize, usize)>);

/// [`lab_requests_on`] the display [`SIZE`] under [`by_factor_one`], the icon at [`LAB_ICON_AT`].
fn lab_requests(bytes: &[u8], edge: Option<&str>, observe: bool) -> LabRequests {
    let display = (SIZE, Some(by_factor_one()), Some(LAB_ICON_AT));
    lab_requests_on(display, bytes, edge, observe)
}

/// On a fresh Lab host on the display given: `observe --capture` of `bytes` when `observe` asks, then
/// a Lab operation pressing the element of the edge `edge`, or running the declared operation `op_a`
/// with [`SEED`] without one.
fn lab_requests_on(
    (size, rule, icon): LabDisplay,
    bytes: &[u8],
    edge: Option<&str>,
    observe: bool,
) -> LabRequests {
    let temp = TempDir::new().expect("tempdir");
    let (host, state) = c1::lab_host(&temp, size, None, rule, icon);
    let path = c1::package_file(&temp, "s4d", bytes);
    let client = lab::lab_client(&temp);
    let observed = observe.then(|| c1::observe(&client, &path).expect("the observation"));
    let pressed = match edge {
        Some(edge) => c1::press(&client, &path, c1::element(edge)),
        None => lab::run_operation(&client, &path, Some(SEED)),
    };
    let intents = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::InputIntent),
            ..EventQuery::default()
        })
        .expect("the input intents");
    drop(client);
    host.close().expect("close host");
    let sent = state
        .input_actions
        .lock()
        .expect("fake input actions")
        .clone();
    LabRequests {
        observed,
        pressed,
        recorded: input_records(&intents).1,
        sent,
    }
}

/// The projection's element of the navigation edge `edge`, as the projection lists it.
fn element_entry<'p>(projection: &'p PageProjection, edge: &str) -> &'p Value {
    let id = serde_json::to_string(&(ElementRole::Navigate, "", "neutral/spec", edge))
        .expect("element ID");
    projection
        .elements
        .iter()
        .find(|element| element["id"].as_str() == Some(id.as_str()))
        .unwrap_or_else(|| panic!("the element {edge}: {:?}", projection.elements))
}

/// On the Lab host (see the module header):
/// - `observe --capture` recognises `home` on the 1400x650 scale frame, `panel` read where `top`
///   puts it. `to_box`'s click under `bottom` is placed at (660, 230, 40, 40), its point (680, 250)
///   (without the member the zones of its centre, the middle both ways, would place it at
///   (660, 265)); `panel`'s click under its own `bottom` at (760, 330, 40, 40), its point (780, 350)
///   (under the target's `top` it would lie at (760, 400)). `to_low`'s click under `top` lands at
///   690 .. 710 down, past the frame's 650 rows: that element alone is listed not actionable,
///   `invalid_frame_geometry`, with no input and no target, and the observation and every other
///   element stand.
/// - Pressing `to_box`'s element, its box goes back under `bottom` to (600, 300, 40, 40), its tap
///   the centre (620, 320), which leaves under `bottom` at (680, 250); pressing `to_panel`'s, its box
///   goes back under `bottom` to (700, 400, 40, 40), its tap (720, 420), which leaves at (780, 350).
///   The input intent records that device tap and the device receives it.
/// - Running the declared operation `op_a`, its one attempt keeps the base tap (1254, 310) drawn as
///   the one-pixel box there, its region carrying `top`, and the device receives (1314, 310), what a
///   run of the same package on a run host of the same display sends.
#[test]
fn s4d_the_labs_projection_and_presses_take_each_inputs_own_anchor() {
    let bytes = lab_package();
    let boxed = lab_requests(&bytes, Some("to_box"), true);
    let observed = boxed.observed.as_ref().expect("the observation");
    let projection = &observed.observation().projection;
    assert_eq!(projection.page, "neutral/home");
    assert!(projection.matched, "the page is recognised");
    assert_eq!(
        (projection.frame.width, projection.frame.height),
        SIZE,
        "the scale frame"
    );
    assert_eq!(
        c1::element_input(projection, "to_box"),
        c1::tap((660, 230, 40, 40), (680, 250)),
        "the declared box placed with its click's anchor"
    );
    assert_eq!(
        c1::element_input(projection, "to_panel"),
        c1::tap((760, 330, 40, 40), (780, 350)),
        "the target's click placed with the click's own anchor"
    );
    let low = element_entry(projection, "to_low");
    assert_eq!(low["actionable"], json!(false), "{low}");
    assert_eq!(low["blocked_reason"], "invalid_frame_geometry", "{low}");
    assert!(low["input"].is_null(), "{low}");
    assert!(low["target_id"].is_null(), "{low}");

    for (edge, requests, geometry, device) in [
        (
            "to_box",
            boxed,
            c1::tap((660, 230, 40, 40), (680, 250)),
            (680, 250),
        ),
        (
            "to_panel",
            lab_requests(&bytes, Some("to_panel"), false),
            c1::tap((760, 330, 40, 40), (780, 350)),
            (780, 350),
        ),
    ] {
        let record = &requests.pressed.operation().record;
        assert!(record.failure.is_none(), "{edge}: {:?}", record.failure);
        assert_eq!(
            record.prepared.geometry.as_ref(),
            Some(&geometry),
            "{edge}: the element's box and point, in scale-frame pixels"
        );
        let tap = InputAction::Tap {
            x: device.0,
            y: device.1,
        };
        assert_eq!(
            requests.sent,
            std::slice::from_ref(&tap),
            "{edge}: the device"
        );
        assert_eq!(requests.recorded, [tap], "{edge}: the input intent");
    }

    let declared = lab_requests(&bytes, None, false);
    let record = &declared.pressed.operation().record;
    assert!(record.failure.is_none(), "{:?}", record.failure);
    let result = record
        .operation_result
        .as_ref()
        .expect("the declared operation's result");
    let [attempt] = result.attempts.as_slice() else {
        panic!("one attempt, got {:?}", result.attempts);
    };
    assert_eq!(attempt.action, InputAction::Tap { x: 1254, y: 310 });
    let regions = attempt
        .sampling
        .as_ref()
        .expect("the attempt's sampling")
        .source_regions()
        .iter()
        .map(|region| {
            (
                (region.x(), region.y(), region.width(), region.height()),
                region.display_anchor(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(regions, [((1254, 310, 1, 1), Some(DisplayAnchor::Top))]);
    let pressed = InputAction::Tap { x: 1314, y: 310 };
    assert_eq!(declared.sent, std::slice::from_ref(&pressed), "the Lab");

    let run_temp = TempDir::new().expect("tempdir");
    let (runs, run_state, _) = da2b_b::device_host_with(
        &run_temp,
        SIZE,
        None,
        Some(by_factor_one()),
        (RUN_ALIAS, true, None),
    );
    let run = run(&runs, &run_temp, "declared", &bytes);
    runs.close().expect("close the run's host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt
    );
    assert_eq!(
        *run_state.input_actions.lock().expect("fake input actions"),
        declared.sent,
        "the Lab sends what a run sends"
    );
}

/// The package of a target's click: page `home` with the optional colour target `panel`, reading
/// the page's own colour at (1, 0, 1, 1), its click (1180, 300, 40, 40) declaring `click_anchor` of its
/// own when given and the target itself none; and the navigation edge `to_panel` from `home` to
/// `terminal`, a `target` click on it. No test runs its task's one operation.
fn panel_package(click_anchor: Option<&str>) -> Vec<u8> {
    let mut panel = json!({"type": "color", "id": "panel", "region": rect((1, 0, 1, 1)),
                           "expected": PAGES[0], "click": rect((1180, 300, 40, 40))});
    if let Some(anchor) = click_anchor {
        panel["click_display_anchor"] = json!(anchor);
    }
    let navigation = json!({
        "schema_version": "0.6",
        "game": c1::GAME,
        "server": "test",
        "navigation": [
            {"id": "to_panel", "from_page": "neutral/home", "to_page": "neutral/terminal",
             "click": {"kind": "target", "target_id": "panel"}, "source": "neutral/spec"}
        ]
    });
    package(
        "neutral.test.s4d_panel",
        &["home", "terminal"],
        vec![c1::trusted_tap()],
        (vec![panel], &["panel"]),
        Some(navigation),
    )
}

/// The same target pressed on the same frames with its click declaring `bottom` of its own
/// (`click_display_anchor`) and with it declaring none, one fresh Lab host each: what the device
/// receives and the input intent records.
/// - On the base's display, 1280x720, without a rule and under the rule by height (`s` = 1, no
///   room: the identity), both send the centre of the click as declared, (1200, 320).
/// - On 1920x1080, without a rule and under the rule by height (`s` = 3/2, no room: a pure scale),
///   both send that centre times 3/2, (1800, 480).
/// - On 1400x650 under the factor 1000, a translation, the member is what decides: with it the
///   click moves by 60 and -70, to (1260, 250); without it by the zones of its centre, the last third
///   across and the middle down, 120 and -35, to (1320, 285). So the package's member is read, and
///   the displays above are where it moves nothing.
///
/// The scale frame each projection answers tells the map: the base's size on the identity and the
/// pure scale, the display's on the translation.
#[test]
fn s4d_a_targets_click_anchor_moves_nothing_on_the_base_and_a_pure_scale() {
    let scaled = (1920, 1080);
    for (case, size, rule, scale_frame, anchored, plain) in [
        (
            "the base's display without a rule",
            c1::BASE,
            None,
            c1::BASE,
            (1200, 320),
            (1200, 320),
        ),
        (
            "the base's display by height",
            c1::BASE,
            Some(da2b_b::by_height()),
            c1::BASE,
            (1200, 320),
            (1200, 320),
        ),
        (
            "a pure scale without a rule",
            scaled,
            None,
            c1::BASE,
            (1800, 480),
            (1800, 480),
        ),
        (
            "a pure scale by height",
            scaled,
            Some(da2b_b::by_height()),
            c1::BASE,
            (1800, 480),
            (1800, 480),
        ),
        (
            "a translation",
            SIZE,
            Some(by_factor_one()),
            SIZE,
            (1260, 250),
            (1320, 285),
        ),
    ] {
        for (click_anchor, (x, y)) in [(Some("bottom"), anchored), (None, plain)] {
            let case = format!("{case}, the click's anchor {click_anchor:?}");
            let requests = lab_requests_on(
                (size, rule.clone(), None),
                &panel_package(click_anchor),
                Some("to_panel"),
                false,
            );
            let record = &requests.pressed.operation().record;
            assert!(record.failure.is_none(), "{case}: {:?}", record.failure);
            let frame = &record
                .prepared
                .before_projection
                .as_ref()
                .expect("the before projection")
                .projection
                .frame;
            assert_eq!(
                (frame.width, frame.height),
                scale_frame,
                "{case}: the scale frame"
            );
            let tap = InputAction::Tap { x, y };
            assert_eq!(
                requests.sent,
                std::slice::from_ref(&tap),
                "{case}: the device"
            );
            assert_eq!(requests.recorded, [tap], "{case}: the input intent");
        }
    }
}
