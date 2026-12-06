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
const TARGETS: [&str; 8] = [
    "page/mark",
    "plain",
    "state/on",
    "state/off",
    "fixed",
    "unique",
    "masked",
    "scaled",
];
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

/// The pack, `ccoeff_normed`: the page mark; the texture as `plain`, as the two states `state/on`
/// and `state/off` (one template, told apart by a relative colour 18 pixels below the match, red
/// or blue), as `unique` (margin 50), `masked` (gray 60 to 255) and `scaled` (factor 1000 alone),
/// each searched in `REGION` at 0.75; and as `fixed`, searched in a region as large as itself at
/// (40, 8), at 0.83.
fn evaluator() -> RecognitionEvaluator {
    let region =
        json!({"x": REGION.x, "y": REGION.y, "width": REGION.width, "height": REGION.height});
    let template = |id: &str| {
        json!({"type": "template", "id": id, "template_path": "texture.png", "region": region,
               "threshold": 0.75})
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
    let mut unique = template("unique");
    unique["unique"] = json!({"margin_milli": 50});
    let mut masked = template("masked");
    masked["mask"] = json!({"type": "range", "lower": 60, "upper": 255});
    let mut scaled = template("scaled");
    scaled["scales"] = json!({"factors_milli": [1000]});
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
                scaled
            ]
        })
        .to_string(),
    )
    .expect("recognition pack");
    RecognitionEvaluator::with_asset_resolver(pack, Arc::new(TextureAsset(texture_png())))
        .expect("recognition evaluator")
}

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
    SceneRect {
        x: REGION.x,
        y: REGION.y,
        width: REGION.width,
        height: REGION.height,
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

// Test 8: a template that declares `unique`, one that declares a mask and one that declares
// scales take their exact search the second time too: each reaches 0.75 only smoothed on the
// resampled frame and passes with the evidence, `unique` with its second place checked (none
// within its margin), `scaled` with its factor; on the base's pixels each fails.
#[test]
fn rm1_t8_unique_masked_and_scaled_templates_take_their_own_search_the_second_time() {
    let shown = base_pixels(&[(AT, softened().as_slice())]);
    let resampled = run_scene(2, &shown);
    let base = run_scene(1, &shown);
    let evaluator = evaluator();
    for target in ["unique", "masked", "scaled"] {
        let judged = evaluate(&evaluator, &resampled, target);
        assert!(judged.passed, "{target}: {judged:?}");
        let template = template_of(&judged);
        assert_eq!((template.x, template.y), AT_I32, "{target}");
        assert_eq!(template.smoothed, Some(INSIDE), "{target}");
        let first = evaluate(&evaluator, &base, target);
        assert!(!first.passed, "{target}: {first:?}");
        assert_eq!(template_of(&first).smoothed, None, "{target}");
    }
    let unique = evaluate(&evaluator, &resampled, "unique");
    assert_eq!(
        unique.uniqueness,
        Some(TargetUniquenessEvidence {
            score_milli: actingcommand_recognition::score_milli(template_of(&unique).score),
            second_score_milli: None,
            margin_milli: 50,
            second_rect: None,
        })
    );
    assert_eq!(
        template_of(&evaluate(&evaluator, &resampled, "scaled")).scale_milli,
        Some(1000)
    );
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
