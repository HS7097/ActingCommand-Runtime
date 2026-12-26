// SPDX-License-Identifier: AGPL-3.0-only

// The share of an area's pixels near a few colors (`package` 58; `contracts/resource-declarations.md`,
// "a share of an area's pixels"), as the recognition pack reads and evaluates it.
// - Where a mean fails and a share holds: a glyph over a fifth of the block, and the block a pixel
//   off. Where a share does not hold either, pinned: every channel shifted by 39.
// - The evaluation carries its numbers whether it passed or not, and no failure code; no other
//   target's evaluation gains a member.
// - The reader refuses a share in an older pack schema, a member it does not know, and what the one
//   rule of a declared share refuses. A color's region past the coordinate space is refused as well.
// - A fixed slot reads a share by its verdict and by its thousandths; a feature at an offset, a
//   feature's consensus and a target consensus take none; it is never clicked.
// - The read regions of the pack list it by its own kind.
// Frames are synthetic, 64x24, the block of 40x16 at (10, 4) in a dark ground.

use crate::*;
use actingcommand_contract::candidate_projection::CandidateFeature;
use actingcommand_contract::{ResourceDeclarationReason, TaskDiagnosticColorShareData};
use serde_json::{Value, json};
use std::path::PathBuf;

const GROUND: [u8; 3] = [20, 20, 20];
const GLYPH: [u8; 3] = [40, 40, 40];
const YELLOW: [u8; 3] = [250, 210, 60];
/// [`YELLOW`] with 39 added to every channel, cut at 255.
const SHIFTED: [u8; 3] = [255, 249, 99];

fn block() -> Value {
    json!({"x": 10, "y": 4, "width": 40, "height": 16})
}

fn mean() -> Value {
    json!({"type": "color", "id": "block/mean", "region": block(), "expected": YELLOW})
}

fn share() -> Value {
    json!({"type": "color_share", "id": "block/share", "region": block(),
           "colors": [YELLOW], "tolerance": 16, "min_milli": 700})
}

fn pack(schema: &str, targets: Vec<Value>) -> Value {
    json!({
        "schema_version": schema,
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 64, "height": 24},
        "targets": targets
    })
}

fn load(pack: &Value) -> RecognitionPackResult<RecognitionEvaluator> {
    RecognitionEvaluator::new(PathBuf::new(), load_pack_from_json_str(&pack.to_string())?)
}

fn both() -> RecognitionEvaluator {
    load(&pack("0.7", vec![mean(), share()])).expect("a pack with both probes")
}

/// A frame whose pixels are `color(x, y)`.
fn frame(color: impl Fn(i32, i32) -> [u8; 3]) -> Scene {
    let pixels = (0..24)
        .flat_map(|y| (0..64).map(move |x| (x, y)))
        .flat_map(|(x, y)| color(x, y))
        .collect::<Vec<_>>();
    Scene::from_rgb8(64, 24, &pixels).expect("a frame")
}

/// The block of `color` with its corner at `(left, top)`.
fn block_at(left: i32, top: i32, color: [u8; 3]) -> Scene {
    frame(|x, y| {
        if (left..left + 40).contains(&x) && (top..top + 16).contains(&y) {
            color
        } else {
            GROUND
        }
    })
}

fn passed(evaluator: &RecognitionEvaluator, scene: &Scene, id: &str) -> bool {
    evaluator
        .evaluate_target(scene, id)
        .unwrap_or_else(|error| panic!("{id}: {error}"))
        .passed
}

fn numbers(evaluator: &RecognitionEvaluator, scene: &Scene) -> TaskDiagnosticColorShareData {
    let evaluation = evaluator
        .evaluate_target(scene, "block/share")
        .expect("the share is evaluated");
    assert_eq!(evaluation.kind, TargetKind::ColorShare);
    assert_eq!(evaluation.failure, None);
    assert_eq!(evaluation.color, None);
    *evaluation.color_share.expect("the share's numbers")
}

#[test]
fn color_share_p1_a_glyph_over_a_fifth_and_a_pixel_off_fail_a_mean_and_not_a_share() {
    let evaluator = both();
    let clean = block_at(10, 4, YELLOW);
    assert!(passed(&evaluator, &clean, "block/mean"));
    assert_eq!(
        numbers(&evaluator, &clean),
        TaskDiagnosticColorShareData {
            region: actingcommand_contract::OcrRegionRect {
                x: 10,
                y: 4,
                width: 40,
                height: 16
            },
            pixels: 640,
            near_pixels: 640,
            share_milli: 1000,
            min_milli: 700,
            colors: vec![YELLOW],
            tolerance: 16,
            median: YELLOW,
        }
    );

    // Eight of the forty columns are a glyph's: 512 of 640 pixels are left.
    let covered = frame(|x, y| match (x, y) {
        (18..26, 4..20) => GLYPH,
        (10..50, 4..20) => YELLOW,
        _ => GROUND,
    });
    assert!(!passed(&evaluator, &covered, "block/mean"));
    assert!(passed(&evaluator, &covered, "block/share"));
    let share = numbers(&evaluator, &covered);
    assert_eq!((share.near_pixels, share.share_milli), (512, 800));
    assert_eq!(share.median, YELLOW);

    // A pixel off across and down: 39 x 15 of them are left.
    let off = block_at(11, 5, YELLOW);
    assert!(!passed(&evaluator, &off, "block/mean"));
    assert!(passed(&evaluator, &off, "block/share"));
    let share = numbers(&evaluator, &off);
    assert_eq!((share.near_pixels, share.share_milli), (585, 914));
}

#[test]
fn color_share_p2_a_shift_of_39_on_every_channel_is_not_near() {
    let evaluator = both();
    let shifted = block_at(10, 4, SHIFTED);
    assert!(!passed(&evaluator, &shifted, "block/share"));
    let share = numbers(&evaluator, &shifted);
    assert_eq!((share.near_pixels, share.share_milli), (0, 0));
    // The median says that another color is there.
    assert_eq!(share.median, SHIFTED);
}

#[test]
fn color_share_p3_no_other_evaluation_gains_a_member() {
    let evaluator = both();
    let scene = block_at(10, 4, YELLOW);
    let written = |id: &str| {
        serde_json::to_value(evaluator.evaluate_target(&scene, id).expect("evaluated"))
            .expect("the evaluation encodes")
    };
    assert_eq!(written("block/mean").get("color_share"), None);
    let share = written("block/share");
    assert_eq!(share["kind"], "color_share");
    assert_eq!(share["color"], Value::Null);
    assert_eq!(share["color_share"]["share_milli"], 1000);
}

#[test]
fn color_share_p4_the_reader_holds_a_share_to_its_schema_its_members_and_its_rule() {
    let refused = |pack: Value| {
        let error = load(&pack).expect_err("the pack is refused");
        let issue = error
            .declaration_issue()
            .unwrap_or_else(|| panic!("a declaration issue: {error}"));
        (issue.field_path.clone(), issue.reason)
    };
    assert_eq!(
        refused(pack("0.6", vec![share()])),
        (
            "/targets/0/type".to_owned(),
            ResourceDeclarationReason::InvalidValue
        )
    );
    let mut most = share();
    most["max_milli"] = json!(900);
    assert_eq!(
        refused(pack("0.7", vec![most])),
        (
            "/targets/0/max_milli".to_owned(),
            ResourceDeclarationReason::UnknownField
        )
    );
    for (member, value, said) in [
        ("colors", json!([]), "0 colors, 1 to 8"),
        (
            "colors",
            json!([YELLOW, YELLOW]),
            "repeats an earlier color",
        ),
        ("tolerance", json!(33), "a tolerance is 0 to 32, not 33"),
        ("min_milli", json!(0), "1 to 999 thousandths, not 0"),
        ("min_milli", json!(1000), "1 to 999 thousandths, not 1000"),
        // 39 x 15 of 40 x 16.
        ("min_milli", json!(915), "is lost by one pixel"),
        (
            "region",
            json!({"x": 30, "y": 4, "width": 40, "height": 16}),
            "target[0].region exceeds coordinate_space 64x24",
        ),
        (
            "region",
            json!({"x": 10, "y": 4, "width": 3, "height": 12}),
            "is lost by one pixel",
        ),
    ] {
        let mut target = share();
        target[member] = value;
        let error = load(&pack("0.7", vec![target])).expect_err(said);
        assert!(error.message().contains(said), "{said}: {error}");
    }
    let mut held = share();
    held["min_milli"] = json!(914);
    load(&pack("0.7", vec![held])).expect("the most a pixel off leaves");
}

#[test]
fn color_share_p5_a_colors_region_past_the_coordinate_space_is_refused_when_the_pack_is_read() {
    for schema in ["0.6", "0.7"] {
        for region in [
            json!({"x": 60, "y": 4, "width": 5, "height": 4}),
            json!({"x": 4, "y": 20, "width": 4, "height": 5}),
        ] {
            let mut target = mean();
            target["region"] = region;
            let error = load(&pack(schema, vec![target])).expect_err("a region past the space");
            assert!(
                error
                    .message()
                    .contains("target[0].region exceeds coordinate_space 64x24"),
                "{error}"
            );
        }
        let mut target = mean();
        target["region"] = json!({"x": 60, "y": 20, "width": 4, "height": 4});
        load(&pack(schema, vec![target])).expect("a region that ends where the space does");
    }
}

/// A pack whose layout `choices` reads `feature` in its one slot, over the block.
fn with_layout(feature: Value, slot_targets: Value) -> Value {
    let mut pack = pack("0.7", vec![mean(), share()]);
    pack["candidate_layouts"] = json!([{
        "id": "choices", "page_id": "neutral/home", "kind": "fixed_slots",
        "features": [feature],
        "slots": [{"rect": {"x": 8, "y": 2, "width": 44, "height": 20},
                   "click": block(), "targets": slot_targets}]
    }]);
    pack
}

#[test]
fn color_share_p6_a_slot_reads_it_and_an_offset_a_consensus_and_a_click_do_not() {
    let slot = json!({"lit": "block/share"});
    for (value, expected) in [
        (
            "passed",
            CandidateFeature::Boolean {
                value: true,
                confidence: None,
            },
        ),
        (
            "measure_milli",
            CandidateFeature::Integer {
                value: 914,
                confidence: None,
            },
        ),
    ] {
        let evaluator = load(&with_layout(
            json!({"name": "lit", "value": value}),
            slot.clone(),
        ))
        .expect("a slot that names the share");
        let projection = evaluator
            .scene_context(&block_at(11, 5, YELLOW))
            .project_candidates("choices")
            .expect("the slot is read");
        assert_eq!(
            projection.candidates()[0].features.get("lit"),
            Some(&expected),
            "{value}"
        );
    }

    let consensus = json!({"samples": [{}, {"dx": 1}], "aggregate": {"kind": "k_of_n", "k": 1}});
    let mut sampled = pack("0.7", vec![share()]);
    sampled["target_consensus"] =
        json!({"block/share": {"samples": [{}, {"dx": 1}], "k": 1, "sample_interval_ms": 0}});
    for (case, refused, said) in [
        (
            "a feature at an offset",
            with_layout(
                json!({"name": "lit", "value": "passed", "target": "block/share",
                       "offset": {"x": 2, "y": 2}}),
                json!({}),
            ),
            "cannot be read at an offset",
        ),
        (
            "a feature's consensus",
            with_layout(
                json!({"name": "lit", "value": "passed", "consensus": consensus}),
                slot,
            ),
            "consensus supports OCR, template, color and color_digest targets",
        ),
        (
            "a target consensus",
            sampled,
            "consensus supports OCR, template, color and color_digest targets",
        ),
    ] {
        let error = load(&refused).expect_err(case);
        assert!(error.message().contains(said), "{case}: {error}");
    }

    let error = both()
        .get_click_target("block/share")
        .expect_err("a share is never clicked");
    assert!(error.message().contains("has no click field"), "{error}");
}

#[test]
fn color_share_p7_the_read_regions_list_it_by_its_kind() {
    let pack = load_pack_from_json_str(&pack("0.7", vec![mean(), share()]).to_string())
        .expect("the pack is read");
    let regions = pack.reads(&PackReadingDeclarations::default()).regions;
    let area = PackRect {
        x: 10,
        y: 4,
        width: 40,
        height: 16,
    };
    assert_eq!(
        regions
            .iter()
            .map(|region| (
                region.target.as_str(),
                region.kind,
                region.area,
                region.reach
            ))
            .collect::<Vec<_>>(),
        [
            (
                "block/mean",
                PackReadKind::Color,
                PackReadArea::Rect(area),
                Some(area)
            ),
            (
                "block/share",
                PackReadKind::ColorShare,
                PackReadArea::Rect(area),
                Some(area)
            ),
        ]
    );
}
