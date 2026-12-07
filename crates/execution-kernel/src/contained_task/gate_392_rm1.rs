// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 RM-1 (`contracts/display-adapter.md` section 8, "A second comparison on a resampled
// frame"; the coordinator's rulings of 12-06, tests 1 to 10): on a frame the frame gate resampled,
// a template that did not reach its bar is compared once more by the same search, the region's gray
// plane and the template each smoothed by the one kernel, and its match counts when it reaches the
// same bar; a template compared at a fixed place is searched in its region widened by a pixel on
// each side. A frame of the base's size, a template that reaches its bar the first time and one
// that reaches it neither time are judged and recorded as before, byte for byte; so is every
// frame with the switch off, and a layout's region batch and enumeration on a resampled frame.
//
// The frames are synthetic: a 64 x 32 base of mid gray, the page mark (green, (0, 0) 2 x 2), a red
// patch at (12, 28) 4 x 4, and a 10 x 10 picture: the template's texture as it is, the same
// texture smoothed once (as a resampled frame softens it), or another texture. A resampled frame
// is the base drawn at twice its size, each pixel a 2 x 2 block, which the gate brings back to the
// base exactly; the scene of the base's own size is the identity's. Off the repository, the
// smoothed texture at (12, 10) scores about 0.61 as it is and 0.90 smoothed in the region (8, 6)
// 20 x 18 under `ccoeff_normed`, the other texture 0.30 and 0.39; the texture one pixel right of
// the fixed region (40, 8) 10 x 10 scores 0 there and 0.93 smoothed one pixel right, two pixels
// right 0.14 and 0.73. The thresholds lie between: 0.75 and, for the fixed place, 0.83.
//
// Fix round 1 (the coordinator's rulings of 12-06, items 11, 13 and 17; tests 13 and 14), also
// worked out off the repository: the smoothed texture's next places, smoothed, are (12, 11) 0.79 and
// (13, 10) 0.76, as it is 0.40 and 0.31, so at 0.55 only (12, 10) reaches the bar the first time
// (`dot/off`, whose one-pixel colour column 18 below the match a blue column one pixel right turns
// only for (13, 10)). Two copies of it, at (12, 10) and (30, 10) in (8, 6) 40 x 18, score 0.61 each
// as they are and 0.90 each smoothed. The mask 150 to 255 selects 39 pixels of the template as it
// is and 9 of it smoothed: selected as it is the second comparison scores 0.89, selected as
// smoothed 0.62 (0.46 the first time). The factor 900 scores 0.65 as it is and 0.88 smoothed, the
// factor 1000 0.61 and 0.90. Under `ccorr_normed` the template scores 0.950 as it is and 0.997
// smoothed, and on a flat window its flat-field score, 0.928 as it is and 0.991 smoothed: over a
// threshold of 0.99 (0.05 above the flat-field score) less an allowance of 30, 0.96, the second
// comparison would pass both.

use super::*;
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition::{MatchMetric, Rect as SceneRect, smoothing};
use actingcommand_recognition_pack::{
    AssetResolver, RecognitionPackError, RecognitionPackResult, TargetSearch,
    TargetUniquenessEvidence, TemplateSmoothingEvidence, load_pack_from_json_str,
};
use serde_json::json;

const BASE: (u32, u32) = (64, 32);
const SIDE: u32 = 10;
const BACKGROUND: u8 = 128;
const MARK: [u8; 3] = [0, 200, 0];
const RED: [u8; 3] = [200, 40, 40];
const BLUE: [u8; 3] = [40, 40, 200];
/// The picture's top left corner in the evaluation tests.
const AT: (u32, u32) = (12, 10);
/// The search region of every template target but `fixed`.
const REGION: PackRect = PackRect {
    x: 8,
    y: 6,
    width: 20,
    height: 18,
};
/// The top left corner of `fixed`'s region, as large as its template.
const FIXED_AT: (u32, u32) = (40, 8);
/// Every target of the pack.
const TARGETS: [&str; 10] = [
    "page/mark",
    "plain",
    "state/on",
    "state/off",
    "fixed",
    "unique",
    "masked",
    "scaled",
    "dot/off",
    "dot/off_exact",
];
/// The search region of `unique`, wide enough for a second place apart from the first.
const UNIQUE_REGION: PackRect = PackRect {
    x: 8,
    y: 6,
    width: 40,
    height: 18,
};
/// The blue of `dot/off` and of the column one pixel right of the red patch's first (test 14).
const BLUE_COLUMN_X: u32 = 13;
/// The evidence of a match the second comparison found inside its region.
const INSIDE: TemplateSmoothingEvidence = TemplateSmoothingEvidence {
    sigma_milli: 1000,
    scale_milli: 1000,
    dx: 0,
    dy: 0,
};

/// The template's texture: no two neighbours alike.
fn texture(x: u32, y: u32) -> u8 {
    (40 + (x * 53 + y * 97 + (x * y % 7) * 29 + ((x + 2 * y) % 5) * 41) % 176) as u8
}

/// Another texture, which the template does not match.
fn other(x: u32, y: u32) -> u8 {
    (40 + (x * 71 + y * 31 + (x * y % 5) * 47 + ((2 * x + y) % 3) * 59) % 176) as u8
}

/// A `SIDE` x `SIDE` picture's gray values, row-major.
fn picture(gray: fn(u32, u32) -> u8) -> Vec<u8> {
    (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| gray(x, y)))
        .collect()
}

/// The template's texture smoothed once by the kernel, as a resampled frame softens it.
fn softened() -> Vec<u8> {
    smoothing::smooth_gray_pixels(&picture(texture), (SIDE, SIDE)).expect("the softened texture")
}

/// The base's pixels: mid gray, the page mark, the red patch and each picture (its gray values)
/// at its top left.
fn base_pixels(pictures: &[((u32, u32), &[u8])]) -> Vec<[u8; 3]> {
    let mut pixels = vec![[BACKGROUND; 3]; (BASE.0 * BASE.1) as usize];
    let mut put = |x: u32, y: u32, rgb: [u8; 3]| pixels[(y * BASE.0 + x) as usize] = rgb;
    for (x, y) in (0..2).flat_map(|y| (0..2).map(move |x| (x, y))) {
        put(x, y, MARK);
    }
    for (x, y) in (0..4).flat_map(|y| (0..4).map(move |x| (x, y))) {
        put(12 + x, 28 + y, RED);
    }
    for &((left, top), shown) in pictures {
        for (index, value) in shown.iter().enumerate() {
            let (x, y) = (index as u32 % SIDE, index as u32 / SIDE);
            put(left + x, top + y, [*value; 3]);
        }
    }
    pixels
}

/// The base drawn at `k` times its size, each pixel a `k` x `k` block.
fn device_pixels(k: u32, base: &[[u8; 3]]) -> Vec<u8> {
    (0..BASE.1 * k)
        .flat_map(|y| (0..BASE.0 * k).map(move |x| ((y / k) * BASE.0 + x / k) as usize))
        .flat_map(|index| base[index])
        .collect()
}

/// The scene a run recognises on a frame of the base drawn `k` times its size: through the frame
/// gate (`k` 1: the identity; 2: a pure scale, resampled to the base).
fn run_scene(k: u32, base: &[[u8; 3]]) -> Scene {
    let frame = Frame::from_pixels(
        BASE.0 * k,
        BASE.1 * k,
        device_pixels(k, base),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a device frame");
    Resolution {
        width: BASE.0,
        height: BASE.1,
    }
    .validate_frame(&frame, None)
    .expect("the identity or a pure scale")
    .scene()
    .expect("the scale frame's scene")
}

/// The scene the Lab reads of the same frame read back from its picture
/// (`lab_scene_on_base`), a frame larger than the base.
fn lab_scene(k: u32, base: &[[u8; 3]]) -> Scene {
    let picture =
        Scene::from_rgb8(BASE.0 * k, BASE.1 * k, &device_pixels(k, base)).expect("the picture");
    lab_scene_on_base(BASE, &picture)
        .expect("a pure scale")
        .expect("a frame larger than the base")
        .scene
}

/// The template's PNG: its texture in gray.
fn texture_png() -> Vec<u8> {
    super::unique_tests::encode_png(SIDE, SIDE, |x, y| [texture(x, y); 3])
}

#[derive(Debug)]
struct TextureAsset(Vec<u8>);

impl AssetResolver for TextureAsset {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        if path == "texture.png" {
            Ok(self.0.clone())
        } else {
            Err(RecognitionPackError::fatal("no such fixture asset"))
        }
    }
}

/// `region` as a pack's rectangle.
fn region_json(region: PackRect) -> serde_json::Value {
    json!({"x": region.x, "y": region.y, "width": region.width, "height": region.height})
}

/// The pack, `ccoeff_normed`: the page mark; the texture as `plain`, as the two states `state/on`
/// and `state/off` (one template, told apart by a relative colour 18 pixels below the match, red
/// or blue), as `masked` (gray 150 to 255) and `scaled` (factors 900 and 1000), each searched in
/// `REGION` at 0.75; as `unique` (margin 50), searched in `UNIQUE_REGION` at 0.75; as `fixed`,
/// searched in a region as large as itself at (40, 8), at 0.83; and as `dot/off` and
/// `dot/off_exact` (the same with the factor 1000 alone, so searched on exact maps), searched in
/// `REGION` at 0.55, whose relative colour is a one-pixel column 18 below the match, blue.
fn evaluator() -> RecognitionEvaluator {
    let template = |id: &str| {
        json!({"type": "template", "id": id, "template_path": "texture.png",
               "region": region_json(REGION), "threshold": 0.75})
    };
    let state = |id: &str, expected: [u8; 3]| {
        let mut target = template(id);
        target["color_check"] = json!({
            "region": {"mode": "template_relative", "anchor_target_id": id,
                       "offset": {"x": 0, "y": 18}, "width": 4, "height": 4},
            "expected": expected, "max_distance": 20.0
        });
        target
    };
    let dot = |id: &str| {
        let mut target = template(id);
        target["threshold"] = json!(0.55);
        target["color_check"] = json!({
            "region": {"mode": "template_relative", "anchor_target_id": id,
                       "offset": {"x": 0, "y": 18}, "width": 1, "height": 4},
            "expected": BLUE, "max_distance": 20.0
        });
        target
    };
    let mut unique = template("unique");
    unique["region"] = region_json(UNIQUE_REGION);
    unique["unique"] = json!({"margin_milli": 50});
    let mut masked = template("masked");
    masked["mask"] = json!({"type": "range", "lower": 150, "upper": 255});
    let mut scaled = template("scaled");
    scaled["scales"] = json!({"factors_milli": [900, 1000]});
    let mut dot_exact = dot("dot/off_exact");
    dot_exact["scales"] = json!({"factors_milli": [1000]});
    let pack = load_pack_from_json_str(
        &json!({
            "schema_version": "0.7",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": BASE.0, "height": BASE.1},
            "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
            "targets": [
                {"type": "color", "id": "page/mark", "region": {"x": 0, "y": 0, "width": 2, "height": 2},
                 "expected": MARK},
                template("plain"),
                state("state/on", RED),
                state("state/off", BLUE),
                {"type": "template", "id": "fixed", "template_path": "texture.png",
                 "region": {"x": FIXED_AT.0, "y": FIXED_AT.1, "width": SIDE, "height": SIDE},
                 "threshold": 0.83},
                unique,
                masked,
                scaled,
                dot("dot/off"),
                dot_exact
            ]
        })
        .to_string(),
    )
    .expect("recognition pack");
    RecognitionEvaluator::with_asset_resolver(pack, Arc::new(TextureAsset(texture_png())))
        .expect("recognition evaluator")
}

/// The pack of test 13: no metric declared, so `ccorr_normed`; the texture as `plain`, as
/// `state/on` (the red relative colour) and as `scaled` (the factor 1000 alone) in `REGION`, and as
/// `flat` in the flat region (40, 8) 20 x 18, each at 0.99, judged under an allowance of 30.
fn ccorr_evaluator() -> RecognitionEvaluator {
    let template = |id: &str, region: PackRect| {
        json!({"type": "template", "id": id, "template_path": "texture.png",
               "region": region_json(region), "threshold": 0.99})
    };
    let mut state = template("state/on", REGION);
    state["color_check"] = json!({
        "region": {"mode": "template_relative", "anchor_target_id": "state/on",
                   "offset": {"x": 0, "y": 18}, "width": 4, "height": 4},
        "expected": RED, "max_distance": 20.0
    });
    let mut scaled = template("scaled", REGION);
    scaled["scales"] = json!({"factors_milli": [1000]});
    let pack = load_pack_from_json_str(
        &json!({
            "schema_version": "0.7",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": BASE.0, "height": BASE.1},
            "defaults": {"color_max_distance": 0.0},
            "targets": [
                template("plain", REGION),
                state,
                scaled,
                template("flat", FLAT_REGION)
            ]
        })
        .to_string(),
    )
    .expect("recognition pack");
    RecognitionEvaluator::with_asset_resolver(pack, Arc::new(TextureAsset(texture_png())))
        .expect("recognition evaluator")
        .with_template_allowance(TemplateAllowance::from_milli(30))
}

/// The flat region of test 13: mid gray only.
const FLAT_REGION: PackRect = PackRect {
    x: 40,
    y: 8,
    width: 20,
    height: 18,
};

fn evaluate(evaluator: &RecognitionEvaluator, scene: &Scene, target: &str) -> TargetEvaluation {
    evaluator
        .evaluate_target(scene, target)
        .unwrap_or_else(|error| panic!("{target}: {error}"))
}

/// What a record and an answer carry of an evaluation.
fn bytes(evaluation: &TargetEvaluation) -> String {
    serde_json::to_string(evaluation).expect("an evaluation serializes")
}

fn template_of(
    evaluation: &TargetEvaluation,
) -> actingcommand_recognition_pack::TemplateEvaluation {
    evaluation
        .template
        .unwrap_or_else(|| panic!("{}: template evidence", evaluation.id))
}

fn scene_region() -> SceneRect {
    scene_rect(REGION)
}

fn scene_rect(region: PackRect) -> SceneRect {
    SceneRect {
        x: region.x,
        y: region.y,
        width: region.width,
        height: region.height,
    }
}

// Test 1: a frame of the base's size is the identity's, unmarked; every target is judged and
// serialized byte for byte as on the same pixels built directly, with the switch on and off.
#[test]
fn rm1_t1_a_frame_of_the_base_size_is_judged_as_before_with_the_switch_on_or_off() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let base = run_scene(1, &shown);
    assert_eq!(base.resampled_from(), None);
    let direct = Scene::from_rgb8(BASE.0, BASE.1, &shown.concat()).expect("the direct scene");
    assert_eq!(base.rgb8_pixels(), direct.rgb8_pixels());
    let on = evaluator();
    let off = evaluator().with_smoothed_retry(false);
    assert!(on.smoothed_retry());
    assert!(!off.smoothed_retry());
    for target in TARGETS {
        let reference = evaluate(&off, &direct, target);
        for (judge, case) in [(&on, "on"), (&off, "off")] {
            let judged = evaluate(judge, &base, target);
            assert_eq!(judged, reference, "{target} {case}");
            assert_eq!(bytes(&judged), bytes(&reference), "{target} {case}");
            assert!(!bytes(&judged).contains("smoothed"), "{target} {case}");
        }
    }
    let plain = evaluate(&on, &base, "plain");
    assert!(!plain.passed);
    assert!(template_of(&plain).score < 0.7, "{plain:?}");
}

// Test 2: on a resampled frame a template that reaches its bar the first time is judged, scored,
// boxed and serialized as on the base's pixels, and no second comparison is recorded.
#[test]
fn rm1_t2_a_template_that_reaches_its_bar_on_a_resampled_frame_is_judged_as_before() {
    let shown = base_pixels(&[(AT, picture(texture).as_slice())]);
    let resampled = run_scene(2, &shown);
    let base = run_scene(1, &shown);
    assert_eq!(resampled.resampled_from(), Some((128, 64)));
    assert_eq!(resampled.rgb8_pixels(), base.rgb8_pixels());
    let evaluator = evaluator();
    for target in ["plain", "state/on", "unique", "masked", "scaled"] {
        let judged = evaluate(&evaluator, &resampled, target);
        assert!(judged.passed, "{target}: {judged:?}");
        assert_eq!(judged, evaluate(&evaluator, &base, target), "{target}");
        assert_eq!(
            bytes(&judged),
            bytes(&evaluate(&evaluator, &base, target)),
            "{target}"
        );
        assert_eq!(template_of(&judged).smoothed, None, "{target}");
        assert!(!bytes(&judged).contains("smoothed"), "{target}");
    }
}

// Test 3: the softened texture falls short of 0.75 as it is and reaches it smoothed: on the
// resampled frame the target passes with the second comparison's score and box and its evidence
// (σ 1000, factor 1000, inside the region); on the base's pixels it fails at the first score. The
// Lab's scene of the same frame, read back from its picture, is marked alike and judged with the
// same score and box, and the Lab's answer carries the evidence.
#[test]
fn rm1_t3_a_template_short_of_its_bar_reaches_it_smoothed_and_the_lab_reads_the_same() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let run = run_scene(2, &shown);
    let lab = lab_scene(2, &shown);
    assert_eq!(lab.resampled_from(), Some((128, 64)));
    assert_eq!(lab.rgb8_pixels(), run.rgb8_pixels());
    let evaluator = evaluator();

    let judged = evaluate(&evaluator, &run, "plain");
    assert!(judged.passed, "{judged:?}");
    let template = template_of(&judged);
    assert_eq!(
        (template.x, template.y, template.width, template.height),
        (12, 10, 10, 10)
    );
    assert!(
        template.score > 0.85 && template.score >= template.threshold,
        "{template:?}"
    );
    assert_eq!(template.smoothed, Some(INSIDE));
    assert!(
        bytes(&judged)
            .contains(r#""smoothed":{"sigma_milli":1000,"scale_milli":1000,"dx":0,"dy":0}"#),
        "{}",
        bytes(&judged)
    );

    let first = evaluate(&evaluator, &run_scene(1, &shown), "plain");
    assert!(!first.passed);
    assert!(template_of(&first).score < 0.7, "{first:?}");
    assert_eq!(template_of(&first).smoothed, None);

    let read = evaluate(&evaluator, &lab, "plain");
    assert_eq!(read, judged, "the Lab reads the run's score and box");
    assert_eq!(template_of(&read).score.to_bits(), template.score.to_bits());
    let answer =
        serde_json::to_value(crate::target_evaluation_response(&read)).expect("the answer");
    assert_eq!(
        answer["template"]["smoothed"],
        json!({"sigma_milli": 1000, "scale_milli": 1000, "dx": 0, "dy": 0})
    );
}

// Test 4: the other texture falls short of 0.75 both times: on the resampled frame the target fails
// as on the base's pixels, byte for byte, its score the first comparison's and no second
// comparison recorded.
#[test]
fn rm1_t4_a_template_short_of_its_bar_both_times_is_judged_and_recorded_as_before() {
    let shown = base_pixels(&[(AT, picture(other).as_slice())]);
    let resampled = run_scene(2, &shown);
    let evaluator = evaluator();
    let judged = evaluate(&evaluator, &resampled, "plain");
    let before = evaluate(&evaluator, &run_scene(1, &shown), "plain");
    assert!(!judged.passed);
    assert_eq!(judged, before);
    assert_eq!(bytes(&judged), bytes(&before));
    assert_eq!(template_of(&judged).smoothed, None);
    let png = texture_png();
    let metric = MatchMetric::CorrelationCoefficientNormalized;
    let first = resampled
        .match_template_with_metric(&png, Some(scene_region()), metric)
        .expect("the first comparison");
    assert_eq!(template_of(&judged).score.to_bits(), first.score.to_bits());
    let second = resampled
        .smoothed_match_template_with_metric(&png, Some(scene_region()), metric)
        .expect("the second comparison");
    assert!(second.score < 0.75, "{second:?}");
}

// Test 5: a page that forbids the texture: on the resampled frame the softened texture reaches its
// bar on the second comparison, so the forbidden mark is present and the page does not match; on
// the base's pixels, and on the resampled frame with the switch off, it is absent and the page
// matches.
#[test]
fn rm1_t5_a_forbidden_mark_that_reaches_its_bar_smoothed_is_present() {
    let pages = PageDetector::new(
        serde_json::from_value(json!({"schema_version": "0.6", "pages": [
            {"id": "neutral/clear", "required": ["page/mark"], "forbidden": ["plain"]}
        ]}))
        .expect("page set"),
    )
    .expect("page detector");
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let evaluator = evaluator();
    let forbidden = |page: &PageEvaluation| {
        page.target_results
            .iter()
            .find(|target| target.target_id == "plain")
            .expect("the forbidden mark's row")
            .evaluation
            .clone()
    };

    let present = pages
        .evaluate_page(&evaluator, &resampled, "neutral/clear")
        .expect("the page");
    assert!(!present.matched, "{present:?}");
    assert_eq!(present.forbidden_passed, 1);
    let row = forbidden(&present);
    assert!(row.passed);
    assert_eq!(template_of(&row).smoothed, Some(INSIDE));

    let absent = pages
        .evaluate_page(&evaluator, &run_scene(1, &shown), "neutral/clear")
        .expect("the page");
    assert!(absent.matched, "{absent:?}");
    assert_eq!(absent.forbidden_passed, 0);
    let off = pages
        .evaluate_page(
            &evaluator.clone().with_smoothed_retry(false),
            &resampled,
            "neutral/clear",
        )
        .expect("the page");
    assert!(off.matched, "{off:?}");
    assert_eq!(forbidden(&off), forbidden(&absent));
}

// Test 6: `fixed`'s region is as large as its template. The texture one pixel right of it scores
// 0 there; the second comparison searches the region widened by a pixel on each side and finds it
// one pixel right, its evidence `dx` 1 and `dy` 0. Two pixels right it is not found: judged as on
// the base's pixels, at the first comparison's place and score.
#[test]
fn rm1_t6_a_template_at_a_fixed_place_is_found_one_pixel_off_and_not_two() {
    let evaluator = evaluator();
    for (shift, found) in [(1, true), (2, false)] {
        let pattern = picture(texture);
        let shown = base_pixels(&[((FIXED_AT.0 + shift, FIXED_AT.1), pattern.as_slice())]);
        let resampled = run_scene(2, &shown);
        let judged = evaluate(&evaluator, &resampled, "fixed");
        let before = evaluate(&evaluator, &run_scene(1, &shown), "fixed");
        assert!(!before.passed, "{shift}: {before:?}");
        let first = template_of(&before);
        assert_eq!((first.x, first.y), (40, 8), "{shift}");
        if found {
            assert!(judged.passed, "{shift}: {judged:?}");
            let template = template_of(&judged);
            assert_eq!(
                (template.x, template.y, template.width, template.height),
                (41, 8, 10, 10)
            );
            assert!(template.score >= template.threshold, "{template:?}");
            assert_eq!(
                template.smoothed,
                Some(TemplateSmoothingEvidence { dx: 1, ..INSIDE })
            );
        } else {
            assert!(!judged.passed, "{shift}: {judged:?}");
            assert_eq!(judged, before, "{shift}");
            assert_eq!(bytes(&judged), bytes(&before), "{shift}");
        }
    }
}

// Test 7: the two states are one template in gray: on the resampled frame both reach 0.75 only
// smoothed. The relative colour, read on the frame's own pixels, tells them apart: the red state
// passes with the second comparison's evidence and the red patch's colour; the blue state finds no
// candidate whose colour holds and is judged as on the base's pixels.
#[test]
fn rm1_t7_two_states_that_both_reach_the_bar_smoothed_are_told_apart_by_their_colour() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let evaluator = evaluator();
    let second = resampled
        .smoothed_match_template_with_metric(
            &texture_png(),
            Some(scene_region()),
            MatchMetric::CorrelationCoefficientNormalized,
        )
        .expect("the second comparison");
    assert!(second.score >= 0.75, "{second:?}");

    let on = evaluate(&evaluator, &resampled, "state/on");
    assert!(on.passed, "{on:?}");
    assert_eq!(template_of(&on).smoothed, Some(INSIDE));
    let colour = on.color.expect("the relative colour");
    assert_eq!(colour.mean, RED);
    assert!(colour.distance <= colour.max_distance);

    let off = evaluate(&evaluator, &resampled, "state/off");
    assert!(!off.passed, "{off:?}");
    assert_eq!(
        off,
        evaluate(&evaluator, &run_scene(1, &shown), "state/off")
    );
    assert_eq!(template_of(&off).smoothed, None);
}

// Test 8 (fix round 1, item 17): a template that declares `unique`, one that declares a mask and
// one that declares scales take their exact search the second time too.
// - `unique`: two copies of the softened texture apart in its region score 0.61 each the first
//   time and 0.90 each smoothed: the second comparison finds the first copy, and its second place
//   is the other copy on the smoothed maps, within the margin, so the target fails not unique with
//   the second comparison's evidence and both scores the smoothed ones.
// - `masked` (150 to 255): its pixels are selected by the template as it is, as the first time,
//   so the second comparison reaches 0.89 and passes; selected as smoothed it would reach 0.62.
// - `scaled` (900 and 1000): the first time the factor 900 is best (0.65) and neither reaches the
//   bar; the second time both factors are searched again and 1000 is best (0.90) and passes.
// On the base's pixels each fails, with no second comparison.
#[test]
fn rm1_t8_unique_masked_and_scaled_templates_take_their_own_search_the_second_time() {
    let evaluator = evaluator();
    let soft = softened();

    let twice = base_pixels(&[(AT, soft.as_slice()), ((30, 10), soft.as_slice())]);
    let unique = evaluate(&evaluator, &run_scene(2, &twice), "unique");
    assert!(!unique.passed, "{unique:?}");
    assert_eq!(unique.message, "target match not unique");
    let template = template_of(&unique);
    assert_eq!((template.x, template.y), AT_I32);
    assert!(template.score > 0.85, "{template:?}");
    assert_eq!(template.smoothed, Some(INSIDE));
    let best = actingcommand_recognition::score_milli(template.score);
    assert_eq!(
        unique.uniqueness,
        Some(TargetUniquenessEvidence {
            score_milli: best,
            second_score_milli: Some(best),
            margin_milli: 50,
            second_rect: Some(PackRect {
                x: 30,
                y: 10,
                width: 10,
                height: 10,
            }),
        })
    );
    let first = evaluate(&evaluator, &run_scene(1, &twice), "unique");
    assert!(!first.passed, "{first:?}");
    assert!(template_of(&first).score < 0.7, "{first:?}");
    assert_eq!(first.uniqueness, None);

    let shown = base_pixels(&[(AT, soft.as_slice())]);
    let resampled = run_scene(2, &shown);
    let base = run_scene(1, &shown);
    let masked = evaluate(&evaluator, &resampled, "masked");
    assert!(masked.passed, "{masked:?}");
    let template = template_of(&masked);
    assert_eq!((template.x, template.y), AT_I32);
    assert!(template.score > 0.85, "{template:?}");
    assert_eq!(template.smoothed, Some(INSIDE));
    let first = evaluate(&evaluator, &base, "masked");
    assert!(!first.passed, "{first:?}");
    assert!(template_of(&first).score < 0.6, "{first:?}");

    let scaled = evaluate(&evaluator, &resampled, "scaled");
    assert!(scaled.passed, "{scaled:?}");
    let template = template_of(&scaled);
    assert_eq!(
        (template.x, template.y, template.width, template.height),
        (12, 10, 10, 10)
    );
    assert_eq!(template.scale_milli, Some(1000));
    assert_eq!(template.smoothed, Some(INSIDE));
    let first = evaluate(&evaluator, &base, "scaled");
    assert!(!first.passed, "{first:?}");
    let first = template_of(&first);
    assert_eq!(first.scale_milli, Some(900));
    assert_eq!((first.width, first.height), (9, 9));
    assert_eq!(first.smoothed, None);
}

/// `AT` as a match's top left corner.
const AT_I32: (i32, i32) = (AT.0 as i32, AT.1 as i32);

// Test 9: a layout's region batch and its `repeated_anchor` enumeration are not compared a second
// time: on the resampled frame both answer as on the base's pixels (nothing reaches 0.75), while
// the target's own evaluation there finds the softened texture smoothed.
#[test]
fn rm1_t9_a_region_batch_and_an_enumeration_on_a_resampled_frame_answer_as_before() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let base = run_scene(1, &shown);
    let evaluator = evaluator();
    for target in ["plain", "state/on"] {
        let batch = evaluator
            .evaluate_template_regions(&resampled, target, &[REGION])
            .expect("the batch");
        assert_eq!(
            batch,
            evaluator
                .evaluate_template_regions(&base, target, &[REGION])
                .expect("the batch on the base"),
            "{target}"
        );
        assert!(!batch.rows[0].passed, "{target}");
    }
    let all = evaluator
        .scene_context(&resampled)
        .evaluate_target_all("plain", 0)
        .expect("the enumeration");
    assert_eq!(
        all,
        evaluator
            .scene_context(&base)
            .evaluate_target_all("plain", 0)
            .expect("the enumeration on the base")
    );
    assert_eq!(all, TargetSearch::Complete(Vec::new()));
    assert!(evaluate(&evaluator, &resampled, "plain").passed);
}

// Test 10: with the switch off every target on the resampled frame is judged and serialized as on
// the base's pixels; turned on again, the next evaluation compares a second time.
#[test]
fn rm1_t10_the_switch_off_judges_a_resampled_frame_as_before_and_on_again_it_follows() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let base = run_scene(1, &shown);
    let off = evaluator().with_smoothed_retry(false);
    for target in TARGETS {
        let judged = evaluate(&off, &resampled, target);
        let before = evaluate(&off, &base, target);
        assert_eq!(judged, before, "{target}");
        assert_eq!(bytes(&judged), bytes(&before), "{target}");
    }
    assert!(!evaluate(&off, &resampled, "plain").passed);
    let on = off.with_smoothed_retry(true);
    let judged = evaluate(&on, &resampled, "plain");
    assert!(judged.passed, "{judged:?}");
    assert_eq!(template_of(&judged).smoothed, Some(INSIDE));
}

// Test 13 (fix round 1, item 11): a pack that declares no metric compares by `ccorr_normed`, under
// which a flat window scores the template's flat-field score. On the resampled frame its texture
// (0.950 as it is) and its flat region (0.928) both fall short of 0.96, a threshold of 0.99 less
// an allowance of 30, and both would reach it smoothed (0.997, 0.991); yet each target, the plain
// one, the one with a relative colour, the one with a factor and the one in the flat region, is
// judged and serialized as with the switch off and as on the base's pixels, with no second
// comparison.
#[test]
fn rm1_t13_a_ccorr_pack_on_a_resampled_frame_is_judged_as_before() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let base = run_scene(1, &shown);
    let png = texture_png();
    let metric = MatchMetric::CrossCorrelationNormalized;
    for (target, region) in [("plain", REGION), ("flat", FLAT_REGION)] {
        let first = resampled
            .match_template_with_metric(&png, Some(scene_rect(region)), metric)
            .expect("the first comparison");
        let second = resampled
            .smoothed_match_template_with_metric(&png, Some(scene_rect(region)), metric)
            .expect("the second comparison");
        assert!(
            first.score < 0.955 && second.score > 0.965,
            "{target}: {first:?} {second:?}"
        );
    }
    let on = ccorr_evaluator();
    let off = ccorr_evaluator().with_smoothed_retry(false);
    assert_eq!(on.default_match_metric(), metric);
    for target in ["plain", "state/on", "scaled", "flat"] {
        let judged = evaluate(&on, &resampled, target);
        assert!(!judged.passed, "{target}: {judged:?}");
        let switched_off = evaluate(&off, &resampled, target);
        let before = evaluate(&on, &base, target);
        assert_eq!(judged, switched_off, "{target}");
        assert_eq!(judged, before, "{target}");
        assert_eq!(bytes(&judged), bytes(&switched_off), "{target}");
        assert!(!bytes(&judged).contains("smoothed"), "{target}");
    }
}

/// Test 14's frame: the softened texture at `AT`, and the red patch's second column blue, so that
/// `dot/off`'s colour column is red below (12, 10) and blue below (13, 10).
fn dot_frame() -> Vec<[u8; 3]> {
    let mut shown = base_pixels(&[(AT, softened().as_slice())]);
    for y in 28..32 {
        shown[(y * BASE.0 + BLUE_COLUMN_X) as usize] = BLUE;
    }
    shown
}

/// Test 14 for `target`: the first search reaches 0.55 in gray at (12, 10) alone, whose colour is
/// red, so it is refused; the smoothed search would reach 0.55 at (13, 10) too, whose colour is
/// blue. On the resampled frame the target is judged as on the base's pixels, byte for byte: not
/// found, at the first search's place and score, its colour the red one, and no second comparison.
fn assert_a_refused_gray_match_is_not_compared_again(target: &str) {
    let shown = dot_frame();
    let resampled = run_scene(2, &shown);
    let base = run_scene(1, &shown);
    let png = texture_png();
    let metric = MatchMetric::CorrelationCoefficientNormalized;
    let first = resampled
        .match_template_with_metric(&png, Some(scene_region()), metric)
        .expect("the first comparison");
    assert_eq!((first.x, first.y), AT_I32);
    assert!(first.score > 0.58 && first.score < 0.7, "{first:?}");
    let beside = resampled
        .smoothed_match_template_with_filter(&png, Some(scene_region()), metric, 0.55, |found| {
            Ok((found.x, found.y) == (13, 10))
        })
        .expect("the smoothed search")
        .accepted
        .expect("(13, 10) reaches 0.55 smoothed");
    assert!(beside.score > 0.6, "{beside:?}");

    let evaluator = evaluator();
    let judged = evaluate(&evaluator, &resampled, target);
    let before = evaluate(&evaluator, &base, target);
    assert!(!judged.passed, "{target}: {judged:?}");
    assert_eq!(judged, before, "{target}");
    assert_eq!(bytes(&judged), bytes(&before), "{target}");
    let template = template_of(&judged);
    assert_eq!((template.x, template.y), AT_I32, "{target}");
    assert_eq!(template.score.to_bits(), first.score.to_bits(), "{target}");
    assert_eq!(template.smoothed, None, "{target}");
    assert_eq!(
        judged.color.map(|colour| colour.mean),
        Some(RED),
        "{target}"
    );
}

// Test 14 (fix round 1, item 13), the joint search: a candidate whose gray reached the bar and
// whose colour refused it is not compared again.
#[test]
fn rm1_t14_a_joint_candidate_refused_by_its_colour_is_not_compared_again() {
    assert_a_refused_gray_match_is_not_compared_again("dot/off");
}

// Test 14 (fix round 1, item 13), the exact search (the same target with the factor 1000 alone).
#[test]
fn rm1_t14_an_exact_candidate_refused_by_its_colour_is_not_compared_again() {
    assert_a_refused_gray_match_is_not_compared_again("dot/off_exact");
}

// Workflow #392 RM-1b: a template the evaluator reads from one of the instance's template variants,
// an image already cut for its display, is compared once on a resampled frame, its region not
// widened; a template it reads at its own path is compared a second time as above. Every image of
// these tests is the template's texture itself, so the scores worked out above hold: only whether a
// variant holds a target's image tells the targets apart.

/// The variant that holds an image of `texture.png`.
const NARROW: &str = "narrow";
/// The variant that holds an image of `own.png` alone.
const WIDE: &str = "wide";

/// RM-1b's images, each the template's texture: `texture.png`, `own.png`, `narrow`'s image of
/// `texture.png` and `wide`'s of `own.png`.
#[derive(Debug)]
struct VariantAssets(Vec<u8>);

impl AssetResolver for VariantAssets {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        match path {
            "texture.png"
            | "own.png"
            | "template_variants/narrow/texture.png"
            | "template_variants/wide/own.png" => Ok(self.0.clone()),
            _ => Err(RecognitionPackError::fatal("no such fixture asset")),
        }
    }
}

/// RM-1b's pack, `ccoeff_normed`, read for an instance that names `variants`: `texture.png` as
/// `plain`, as `state/on` (the red relative colour) and as `scaled` (factors 900 and 1000), each
/// searched in `REGION` at 0.75, and as `fixed`, searched in a region as large as itself at (40, 8)
/// at 0.83; `own.png` as `own`, searched in `REGION` at 0.75.
fn variant_evaluator(variants: &[&str]) -> RecognitionEvaluator {
    let template = |id: &str, path: &str| {
        json!({"type": "template", "id": id, "template_path": path,
               "region": region_json(REGION), "threshold": 0.75})
    };
    let mut state = template("state/on", "texture.png");
    state["color_check"] = json!({
        "region": {"mode": "template_relative", "anchor_target_id": "state/on",
                   "offset": {"x": 0, "y": 18}, "width": 4, "height": 4},
        "expected": RED, "max_distance": 20.0
    });
    let mut scaled = template("scaled", "texture.png");
    scaled["scales"] = json!({"factors_milli": [900, 1000]});
    let pack = load_pack_from_json_str(
        &json!({
            "schema_version": "0.7",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": BASE.0, "height": BASE.1},
            "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
            "targets": [
                template("plain", "texture.png"),
                state,
                scaled,
                {"type": "template", "id": "fixed", "template_path": "texture.png",
                 "region": {"x": FIXED_AT.0, "y": FIXED_AT.1, "width": SIDE, "height": SIDE},
                 "threshold": 0.83},
                template("own", "own.png")
            ]
        })
        .to_string(),
    )
    .expect("recognition pack");
    let variants: Vec<String> = variants.iter().map(|name| (*name).to_owned()).collect();
    RecognitionEvaluator::with_asset_resolver(pack, Arc::new(VariantAssets(texture_png())))
        .expect("recognition evaluator")
        .with_template_variants(&variants)
}

/// The targets of RM-1b's tests 1 and 2: the default search, the joint one and the exact one.
const SEARCHES: [&str; 3] = ["plain", "state/on", "scaled"];

// RM-1b test 1: on a resampled frame, the switch on and the pack `ccoeff_normed`, `plain`,
// `state/on` and `scaled` read `texture.png` from `narrow`. The softened texture falls short of 0.75
// as it is and reaches it smoothed (tests 3, 7 and 8), yet each is not found, judged and serialized
// as with the switch off and as on the base's pixels, with no `smoothed`; `plain`'s score is the
// first comparison's.
#[test]
fn rm1b_t1_a_template_read_from_a_variant_is_not_compared_again() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let base = run_scene(1, &shown);
    let png = texture_png();
    let metric = MatchMetric::CorrelationCoefficientNormalized;
    let first = resampled
        .match_template_with_metric(&png, Some(scene_region()), metric)
        .expect("the first comparison");
    let second = resampled
        .smoothed_match_template_with_metric(&png, Some(scene_region()), metric)
        .expect("the second comparison");
    assert!(
        first.score < 0.75 && second.score >= 0.75,
        "{first:?} {second:?}"
    );

    let narrow = variant_evaluator(&[NARROW]);
    assert!(narrow.smoothed_retry());
    let off = variant_evaluator(&[NARROW]).with_smoothed_retry(false);
    for target in SEARCHES {
        assert_eq!(narrow.template_variant(target), Some(NARROW), "{target}");
        let judged = evaluate(&narrow, &resampled, target);
        assert!(!judged.passed, "{target}: {judged:?}");
        assert_eq!(template_of(&judged).smoothed, None, "{target}");
        assert!(!bytes(&judged).contains("smoothed"), "{target}");
        let switched_off = evaluate(&off, &resampled, target);
        assert_eq!(judged, switched_off, "{target}");
        assert_eq!(bytes(&judged), bytes(&switched_off), "{target}");
        assert_eq!(judged, evaluate(&narrow, &base, target), "{target}");
    }
    let plain = evaluate(&narrow, &resampled, "plain");
    assert_eq!(template_of(&plain).score.to_bits(), first.score.to_bits());
}

// RM-1b test 2: the same pack read for an instance that names no variant: on the same frame the
// same targets read `texture.png` at its own path and reach their bar by the second comparison,
// carrying `smoothed`; what test 1 holds back is the variant alone.
#[test]
fn rm1b_t2_without_the_variant_the_same_templates_are_compared_again() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let own_path = variant_evaluator(&[]);
    for target in SEARCHES {
        assert_eq!(own_path.template_variant(target), None, "{target}");
        let judged = evaluate(&own_path, &resampled, target);
        assert!(judged.passed, "{target}: {judged:?}");
        let template = template_of(&judged);
        assert_eq!((template.x, template.y), AT_I32, "{target}");
        assert_eq!(template.smoothed, Some(INSIDE), "{target}");
    }
}

// RM-1b test 3: one evaluator read for `narrow` judges two targets of the same texture on the same
// resampled frame: `plain`, whose `texture.png` the variant holds, is compared once and not found;
// `own`, whose `own.png` it does not hold, is read at its own path and found by the second
// comparison, as the evaluator read for no variant finds it.
#[test]
fn rm1b_t3_in_one_evaluator_only_the_template_read_from_a_variant_is_compared_once() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let narrow = variant_evaluator(&[NARROW]);
    assert_eq!(narrow.template_variant("plain"), Some(NARROW));
    assert_eq!(narrow.template_variant("own"), None);

    let held = evaluate(&narrow, &resampled, "plain");
    assert!(!held.passed, "{held:?}");
    assert_eq!(template_of(&held).smoothed, None);

    let own = evaluate(&narrow, &resampled, "own");
    assert!(own.passed, "{own:?}");
    let template = template_of(&own);
    assert_eq!(
        (template.x, template.y, template.width, template.height),
        (12, 10, 10, 10)
    );
    assert_eq!(template.smoothed, Some(INSIDE));
    let without = evaluate(&variant_evaluator(&[]), &resampled, "own");
    assert_eq!(own, without);
    assert_eq!(bytes(&own), bytes(&without));
}

// RM-1b test 4: read for `wide`, which holds an image of `own.png` alone, or for `absent`, which
// holds none, `plain` has no image in the variant named: it is read at `texture.png` and found by
// the second comparison, judged and serialized as by the evaluator read for no variant.
#[test]
fn rm1b_t4_a_variant_named_without_an_image_of_the_template_leaves_it_compared_again() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let reference = evaluate(&variant_evaluator(&[]), &resampled, "plain");
    assert!(reference.passed, "{reference:?}");
    let wide = variant_evaluator(&[WIDE]);
    assert_eq!(wide.template_variant("own"), Some(WIDE));
    for named in [WIDE, "absent"] {
        let evaluator = variant_evaluator(&[named]);
        assert_eq!(evaluator.template_variant("plain"), None, "{named}");
        let judged = evaluate(&evaluator, &resampled, "plain");
        assert!(judged.passed, "{named}: {judged:?}");
        assert_eq!(template_of(&judged).smoothed, Some(INSIDE), "{named}");
        assert_eq!(judged, reference, "{named}");
        assert_eq!(bytes(&judged), bytes(&reference), "{named}");
    }
}

// RM-1b test 5: `fixed`'s region is as large as its template and the texture lies one pixel right
// of it, which the second comparison finds in the region widened by a pixel (test 6). Read from
// `narrow`, `fixed` is compared once in its own region: not found, at the first comparison's place
// and score, judged and serialized as with the switch off and as on the base's pixels. Read for no
// variant, the same frame finds it one pixel right.
#[test]
fn rm1b_t5_a_template_at_a_fixed_place_read_from_a_variant_is_not_widened() {
    let pattern = picture(texture);
    let shown = base_pixels(&[((FIXED_AT.0 + 1, FIXED_AT.1), pattern.as_slice())]);
    let resampled = run_scene(2, &shown);
    let narrow = variant_evaluator(&[NARROW]);
    assert_eq!(narrow.template_variant("fixed"), Some(NARROW));
    let judged = evaluate(&narrow, &resampled, "fixed");
    assert!(!judged.passed, "{judged:?}");
    let template = template_of(&judged);
    assert_eq!((template.x, template.y), (40, 8));
    assert_eq!(template.smoothed, None);
    let own_region = SceneRect {
        x: FIXED_AT.0 as i32,
        y: FIXED_AT.1 as i32,
        width: SIDE as i32,
        height: SIDE as i32,
    };
    let first = resampled
        .match_template_with_metric(
            &texture_png(),
            Some(own_region),
            MatchMetric::CorrelationCoefficientNormalized,
        )
        .expect("the first comparison");
    assert_eq!(template.score.to_bits(), first.score.to_bits());
    let off = variant_evaluator(&[NARROW]).with_smoothed_retry(false);
    let switched_off = evaluate(&off, &resampled, "fixed");
    assert_eq!(judged, switched_off);
    assert_eq!(bytes(&judged), bytes(&switched_off));
    assert_eq!(judged, evaluate(&narrow, &run_scene(1, &shown), "fixed"));

    let widened = evaluate(&variant_evaluator(&[]), &resampled, "fixed");
    assert!(widened.passed, "{widened:?}");
    assert_eq!(
        template_of(&widened).smoothed,
        Some(TemplateSmoothingEvidence { dx: 1, ..INSIDE })
    );
}
