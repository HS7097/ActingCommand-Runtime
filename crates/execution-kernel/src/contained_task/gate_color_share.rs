// SPDX-License-Identifier: AGPL-3.0-only

// The share of an area's pixels near a few colors (`package` 58; `contracts/resource-declarations.md`,
// "a share of an area's pixels") as a run and the offline readers take it.
// - A 1334x750 frame brought to the 1280x720 base by the frame gate gives each picture the verdict
//   the base's own frame gives it, though not the same share.
// - On a 1560x720 frame, a translation, it is read where the frame moves its thing, by the zone of
//   its centre or by the anchor it declares, with the numbers and the verdict of the base's frame.
// - One run holds it in every place a page graph takes it: a page's `required`, `any_of`, `optional`
//   and `forbidden`, a check's member, a guard's `color_probe`, an operation's `when`, and
//   `target_present` and `target_gone`. A share that does not pass is a definite non-match, so a
//   step that waits for it to be gone ends on that frame, neither before nor never.
// - A field list's `start` and `end` take it at admission, and no digest.
// - The recognised target names its region, the guard its kind, and `recognize` its numbers.
// The run plays scripted frames of 40x20: the left half names the page (`home`, `result`), the right
// half shows the popup (grey) or nothing (dark).

use super::field_list::prepare_field_lists;
use super::final_state::{Listed, TargetState, target_state};
use super::tests::scripted::{ScriptedFrame, ScriptedRuntime};
use super::*;
use actingcommand_recognition_pack::load_pack_from_json_str;
use serde_json::{Value, json};
use std::path::PathBuf;

const TASK_FILE: &str = "tasks/task/task.json";
const HOME: [u8; 3] = [255, 0, 0];
const RESULT: [u8; 3] = [0, 255, 0];
const GREY: [u8; 3] = [128, 128, 128];
const DARK: [u8; 3] = [20, 20, 20];
const YELLOW: [u8; 3] = [250, 210, 60];

fn rect(x: i32, y: i32, width: i32, height: i32) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

fn share(id: &str, region: Value, color: [u8; 3]) -> Value {
    json!({"type": "color_share", "id": id, "region": region, "colors": [color],
           "tolerance": 16, "min_milli": 700})
}

fn evaluator((width, height): (u32, u32), targets: Value) -> RecognitionEvaluator {
    let pack = load_pack_from_json_str(
        &json!({
            "schema_version": "0.7", "game": "neutral", "server": "test",
            "coordinate_space": {"width": width, "height": height}, "targets": targets
        })
        .to_string(),
    )
    .expect("recognition pack");
    RecognitionEvaluator::new(PathBuf::new(), pack).expect("recognition evaluator")
}

// ---- The frame gate ---------------------------------------------------------------------------

const BASE: (u32, u32) = (1280, 720);

/// A frame of `width` x `height` that shows one picture whatever its size: a block of `color` from
/// `left` to `right` and from 94 to 118 in base pixels, on a dark ground. A pixel shows what lies
/// at its centre.
fn picture((width, height): (u32, u32), (left, right): (u64, u64), color: [u8; 3]) -> Scene {
    let inside = |at: u32, length: u32, base: u32, from: u64, to: u64| {
        let centre = (2 * u64::from(at) + 1) * u64::from(base);
        (2 * from * u64::from(length)..2 * to * u64::from(length)).contains(&centre)
    };
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let lit = inside(x, width, BASE.0, left, right) && inside(y, height, BASE.1, 94, 118);
            pixels.extend(if lit { color } else { DARK });
        }
    }
    Scene::from_rgb8(width, height, &pixels).expect("a frame")
}

#[test]
fn color_share_k1_a_1334x750_frame_gives_the_verdict_of_the_bases_own() {
    let evaluator = evaluator(
        BASE,
        json!([share("tab/on", rect(604, 96, 40, 20), YELLOW)]),
    );
    for (case, block, color, passed) in [
        ("drawn in by two pixels", (602, 646), YELLOW, true),
        ("drawn on the block's own edges", (604, 644), YELLOW, true),
        // 24 of the 40 columns: about 600 thousandths.
        ("three fifths of it", (602, 628), YELLOW, false),
        ("another color", (602, 646), GREY, false),
    ] {
        let own = picture(BASE, block, color);
        let frame = picture((1334, 750), block, color);
        let reduced = lab_scene_on_base(BASE, &frame)
            .expect("the gate takes the frame")
            .expect("a frame of another size")
            .scene;
        assert_eq!((reduced.width(), reduced.height()), BASE);
        for (size, scene) in [("1280x720", &own), ("1334x750", &reduced)] {
            let evaluation = evaluator
                .evaluate_target(scene, "tab/on")
                .unwrap_or_else(|error| panic!("{case} on {size}: {error}"));
            assert_eq!(
                evaluation.passed, passed,
                "{case} on {size}: {:?}",
                evaluation.color_share
            );
        }
    }
}

/// The base's height and 280 columns more. Under a declaration by height it is its own scale frame, a
/// translation: what the base shows in the middle third lies 140 columns further there, what it shows
/// in the last third 280, and so does a box with the anchor `top_right`.
const WIDE: (u32, u32) = (1560, 720);

/// A frame of `width` x `height` with blocks of 24 rows on a dark ground, each from its left and top
/// edge on, so many columns wide and of one color.
fn blocks((width, height): (u32, u32), shown: &[((u32, u32), u32, [u8; 3])]) -> Scene {
    let mut pixels = vec![DARK; (width * height) as usize];
    for ((left, top), columns, color) in shown {
        for y in *top..top + 24 {
            let start = (y * width + left) as usize;
            pixels[start..start + *columns as usize].fill(*color);
        }
    }
    Scene::from_rgb8(width, height, &pixels.concat()).expect("a frame")
}

#[test]
fn color_share_k6_on_a_translated_frame_it_is_read_where_the_frame_moves_its_thing() {
    // Each region of 40 x 20 by its base place, the anchor it declares and how far it moves.
    let regions = [
        ("tab/middle", (604, 96), None, 140),
        ("tab/end", (1104, 96), None, 280),
        ("tab/anchored", (604, 196), Some("top_right"), 280),
    ];
    let evaluator = evaluator(
        BASE,
        regions
            .iter()
            .map(|(id, (x, y), anchor, _)| {
                let region = json!({"x": x, "y": y, "width": 40, "height": 20});
                let mut target = share(id, region, YELLOW);
                if let Some(anchor) = anchor {
                    target["display_anchor"] = json!(anchor);
                }
                target
            })
            .collect(),
    );
    let by_height: StandardPackDisplayLayout = serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1", "game": "neutral",
        "scale": {"by": "height", "area": "screen"}, "anchor_area": "screen",
        "correction": {"radius_px": 16}
    }))
    .expect("display declaration");
    for (case, columns, color, passed) in [
        ("drawn out by two pixels", 44, YELLOW, true),
        // 24 of the 40 columns: 600 thousandths.
        ("three fifths of it", 26, YELLOW, false),
        ("another color", 44, GREY, false),
    ] {
        // At the two places a region is not moved to, its base place among them, stands what would
        // turn its verdict.
        let decoy = if passed { GREY } else { YELLOW };
        let mut own = Vec::new();
        let mut moved = Vec::new();
        for (_, (x, y), _, by) in regions {
            own.push(((x - 2, y - 2), columns, color));
            for place in [0, 140, 280] {
                let (columns, color) = if place == by {
                    (columns, color)
                } else {
                    (44, decoy)
                };
                moved.push(((x + place - 2, y - 2), columns, color));
            }
        }
        let base = blocks(BASE, &own);
        let wide = lab_scene_under(BASE, &blocks(WIDE, &moved), Some(&by_height), None)
            .expect("the gate takes the frame")
            .expect("a frame under a declaration");
        assert_eq!(
            wide.map.kind(),
            actingcommand_contract::DisplayMapKind::Translate
        );
        for (id, (x, y), _, by) in regions {
            let numbers = |scene: &Scene| {
                let evaluation = evaluator
                    .evaluate_target(scene, id)
                    .unwrap_or_else(|error| panic!("{case}, {id}: {error}"));
                let share = *evaluation.color_share.expect("the share's numbers");
                assert_eq!(evaluation.passed, passed, "{case}, {id}: {share:?}");
                share
            };
            let on_base = numbers(&base);
            let on_wide = numbers(&wide.scene);
            assert_eq!(
                json!(on_wide.region),
                json!({"x": x + by, "y": y, "width": 40, "height": 20}),
                "{case}, {id}"
            );
            assert_eq!(
                on_wide,
                actingcommand_contract::TaskDiagnosticColorShareData {
                    region: on_wide.region,
                    ..on_base
                },
                "{case}, {id}"
            );
        }
    }
}

// ---- A run ------------------------------------------------------------------------------------

const SIZE: (u32, u32) = (40, 20);

fn left() -> Value {
    rect(0, 0, 20, 20)
}

fn right() -> Value {
    rect(20, 0, 20, 20)
}

fn frame(page: [u8; 3], state: [u8; 3]) -> ScriptedFrame {
    let row = [[page; 20], [state; 20]].concat();
    ScriptedFrame::rgb(SIZE.0, SIZE.1, &row.repeat(20))
}

fn run_evaluator() -> RecognitionEvaluator {
    evaluator(
        SIZE,
        json!([
            share("page/home", left(), HOME),
            share("page/result", left(), RESULT),
            share("mark/popup", right(), GREY),
            share("mark/clear", right(), DARK),
            {"type": "composite", "id": "check/clear", "mode": "all_of",
             "members": ["page/home", "mark/clear"]}
        ]),
    )
}

/// `close` taps the popup away and waits on `home` for it to be gone; `open` goes to `result` once
/// it is.
fn task() -> PreparedContainedTask {
    let guard = |member: &str, target: &str| json!({"page_id": "home", "target_id": target, "expected_rect": right(), member: target});
    let control: TaskControl = serde_json::from_value(json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.share.task",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": SIZE.0, "height": SIZE.1},
        "entry_task_id": "task",
        "timeout_ms": 600_000
    }))
    .expect("task control");
    let program: TaskProgram = serde_json::from_value(json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": SIZE.0, "height": SIZE.1},
        "target_page": "result",
        "operations": [
            {"id": "close", "from": "home", "when": {"present": "mark/popup"},
             "click": {"kind": "point", "x": 30, "y": 10},
             "guard": guard("color_probe", "mark/popup"),
             "max_runs": 1, "on_max_runs": "next_candidate",
             "expect_after": {"page_id": "home", "timeout_ms": 1_000,
                              "target_gone": ["mark/popup"]}},
            {"id": "open", "from": "home", "when": {"absent": "mark/popup"},
             "click": {"kind": "point", "x": 30, "y": 10},
             "guard": guard("check", "check/clear"),
             "expect_after": {"page_id": "result", "timeout_ms": 1_000,
                              "target_present": ["page/result"]}}
        ]
    }))
    .expect("task program");
    for operation in &program.operations {
        operation
            .validate(&control, TaskOperationDefaults::default(), "0.9")
            .expect("an admitted operation");
    }
    let evaluator = run_evaluator();
    let detector = PageDetector::new(
        serde_json::from_value(json!({
            "schema_version": "0.3",
            "pages": [
                {"id": "home", "required": ["page/home"], "optional": ["mark/popup"],
                 "forbidden": ["page/result"]},
                {"id": "result", "required": [], "any_of": [["page/result"]],
                 "forbidden": ["page/home"]}
            ]
        }))
        .expect("page set"),
    )
    .expect("page detector");
    detector.validate(&evaluator).expect("the pages' targets");
    program
        .validate_when_targets(TASK_FILE, &evaluator)
        .expect("the `when` targets");
    program
        .validate_expected_targets(&control, &detector, &evaluator, TASK_FILE)
        .expect("the final state's targets");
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

#[test]
fn color_share_k2_one_run_holds_it_in_every_place_and_waits_until_it_is_gone() {
    let popup = || frame(HOME, GREY);
    let mut runtime = ScriptedRuntime::new(vec![
        vec![popup()],
        vec![popup(), popup(), frame(HOME, DARK)],
        vec![frame(RESULT, DARK)],
    ]);
    let outcome = task().run(&mut runtime).expect("the run succeeds");
    assert!(matches!(outcome.outcome, TaskOutcome::Success));
    assert_eq!(runtime.inputs().len(), 2);
    // Two frames after the first tap still show the popup on the page the step ends on, the third
    // ends the step, and the next step is decided on it.
    assert_eq!(runtime.captures_after(1), 3);
    let guards = runtime
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::EffectIntent {
                operation_label,
                guard:
                    ContainedTaskGuardOutcome::Passed {
                        target_id,
                        target_kind,
                        ..
                    },
                ..
            } => Some((
                operation_label.as_str(),
                target_id.as_str(),
                target_kind.as_str(),
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        guards,
        [
            ("close", "mark/popup", "color_share"),
            ("open", "check/clear", "composite"),
        ]
    );
}

#[test]
fn color_share_k3_one_that_does_not_pass_is_a_definite_non_match() {
    let evaluator = run_evaluator();
    let scene = |state: [u8; 3]| {
        let row = [[HOME; 20], [state; 20]].concat();
        Scene::from_rgb8(SIZE.0, SIZE.1, &row.repeat(20).concat()).expect("a frame")
    };
    let state =
        |shown: [u8; 3]| target_state(&evaluator.evaluate_target(&scene(shown), "mark/popup"));
    assert_eq!(state(GREY), TargetState::Matched);
    assert_eq!(state(DARK), TargetState::Unmatched);
    assert!(Listed::Gone.holds(state(DARK)));
    assert_eq!(
        target_state(&Ok(TargetEvaluation::not_evaluated(
            "mark/popup",
            TargetKind::ColorShare
        ))),
        TargetState::Unknown
    );

    // The recognised target names the rectangle it read, passed or not.
    for shown in [GREY, DARK] {
        let evaluation = evaluator
            .evaluate_target(&scene(shown), "mark/popup")
            .expect("evaluated");
        assert_eq!(
            recognized_target_region(&evaluator, &evaluation).expect("its region"),
            Some(actingcommand_contract::page_projection::Rect {
                x: 20,
                y: 0,
                width: 20,
                height: 20
            })
        );
    }
}

// ---- A field list's conditions ----------------------------------------------------------------

#[test]
fn color_share_k4_a_field_lists_start_and_end_take_it_and_no_digest() {
    let declared = json!({
        "mode": "fields_v1", "page_ids": ["item", "last"],
        "fields": [
            {"id": "name", "group": "row", "target_id": "text/name", "required": false,
             "privacy": "public", "trim": "whitespace_v1",
             "value": {"type": "dictionary_entry", "dictionary": {"path": "names.json"}}},
            {"id": "amount", "group": "row", "target_id": "text/amount", "required": false,
             "privacy": "public", "trim": "whitespace_v1",
             "value": {"type": "unsigned_integer", "min": 0, "max": 999}}
        ],
        "limits": {"max_frames": 8, "max_items": 64, "max_string_bytes": 64,
                   "max_total_bytes": 4096, "max_truth_entries": 8},
        "outcome_key": "fields_recorded"
    });
    let fields = PreparedOcrFields {
        declaration: serde_json::from_value(declared.clone()).expect("fields"),
        dictionaries: BTreeMap::new(),
    };
    let evaluator = evaluator(
        SIZE,
        json!([
            share("mark/first", right(), GREY),
            {"type": "color_digest", "id": "mark/digest", "region": right(),
             "algorithm": "color_digest.v1", "columns": 2, "rows": 2,
             "cells": "000000000000000000000000", "exclude_cells": [], "max_mean_milli": 100}
        ]),
    );
    let admitted = |target: &str| {
        let mut program: TaskProgram = serde_json::from_value(json!({
            "schema_version": "0.9", "task_id": "task", "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": SIZE.0, "height": SIZE.1},
            "target_page": "last",
            "post_admission_ocr": declared,
            "scheduling_outcome": {"mappings": [{"outcome_key": "fields_recorded",
                "effect": "no_designated_effect", "terminal_pages": ["last"]}]},
            "field_lists": [{
                "id": "list_a", "group": "row", "key_field": "name", "key_column": "id",
                "columns": [{"column": "count", "field": "amount"}],
                "minimum_confidence_milli": 900,
                "fact_key": "inventory.list.example", "valid_for_ms": 86_400_000,
                "start": {"required": [target]},
                "end": {"page_ids": ["last"], "forbidden": [target]}
            }],
            "operations": [{"id": "next", "from": "item", "to": ["item", "last"],
                            "click": {"kind": "point", "x": 7, "y": 0},
                            "unguarded_trusted_coordinate": true}]
        }))
        .expect("task program");
        prepare_field_lists(&mut program, "neutral", &evaluator, Some(&fields))
    };
    admitted("mark/first").expect("a share as a list's condition");
    let error = admitted("mark/digest").expect_err("a digest is no condition");
    assert_eq!(error.detail(), Some("list_a:start/required/0"));
}

// ---- The offline readers ----------------------------------------------------------------------

#[test]
fn color_share_k5_recognize_answers_its_numbers_and_no_other_target_gains_a_member() {
    let evaluator = evaluator(
        SIZE,
        json!([
            share("mark/popup", right(), GREY),
            {"type": "color", "id": "mark/mean", "region": right(), "expected": GREY}
        ]),
    );
    let engine = crate::ReadonlyRecognitionEngine::new(evaluator, Vec::new());
    // Fifteen of the right half's twenty columns are grey.
    let row = [vec![HOME; 20], vec![GREY; 15], vec![DARK; 5]].concat();
    let scene = Scene::from_rgb8(SIZE.0, SIZE.1, &row.repeat(20).concat()).expect("a frame");
    let answered = |target: &str| {
        serde_json::to_value(engine.recognize(target, Some(&scene)).expect("recognised"))
            .expect("the answer encodes")
    };
    let share = answered("mark/popup");
    assert_eq!(share["passed"], json!(true));
    assert_eq!(
        share["evaluation"]["color_share"],
        json!({"region": rect(20, 0, 20, 20), "pixels": 400, "near_pixels": 300,
               "share_milli": 750, "min_milli": 700, "colors": [GREY], "tolerance": 16,
               "median": GREY})
    );
    assert_eq!(answered("mark/mean")["evaluation"].get("color_share"), None);
}
