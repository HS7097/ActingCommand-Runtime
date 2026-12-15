// SPDX-License-Identifier: AGPL-3.0-only

// An OCR region between two templates (`contracts/ocr-fields.md`, "A region between two
// templates"). Synthetic 320 x 120 frames, black but for two gray noise icons, the left one and
// the right one, 16 x 12 when drawn at 1000; each anchor's threshold is 0.9 and it declares
// `unique` with a margin of 1 milli. As an anchor of the region a second place that reaches 0.9
// fails it; evaluated on its own only a second place within that margin of the best does. A left
// icon may be drawn faded, part of it replaced by noise of its own: kept 84 % it scores 0.982
// against its template, 72 % 0.931 and 62 % 0.852 (Pearson's correlation over its 192 pixels,
// worked out off line). A scripted provider reads `ALPHA` over whatever region it is given and
// logs each region. The region of most tests: the left inset 2, the right inset 3, the top the
// right icon's less 1, 14 tall, at least 10 wide.

use crate::*;
use actingcommand_contract::{OcrBetweenSide, ResourceDeclarationReason};
use actingcommand_recognition::resample::{resample_pixels, scaled_length};
use serde_json::{Value, json};
use std::sync::Mutex;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 120;
const ICON_WIDTH: u32 = 16;
const ICON_HEIGHT: u32 = 12;
const LEFT_SEED: u64 = 0x0b17_0001;
const RIGHT_SEED: u64 = 0x0b17_0002;
/// The noise a faded icon is mixed with.
const FADE_SEED: u64 = 0x0b17_0003;
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// An icon's gray values, row-major: neutral noise with no 0.
fn icon_values(seed: u64) -> Vec<u8> {
    let mut state = seed;
    (0..ICON_WIDTH * ICON_HEIGHT)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 33) % 255 + 1) as u8
        })
        .collect()
}

/// An icon's gray values with `kept` percent of each pixel its own and the rest the fade's
/// noise, rounded half up: the icon itself at 100.
fn faded_values(seed: u64, kept: u32) -> Vec<u8> {
    icon_values(seed)
        .into_iter()
        .zip(icon_values(FADE_SEED))
        .map(|(icon, noise)| {
            ((kept * u32::from(icon) + (100 - kept) * u32::from(noise) + 50) / 100) as u8
        })
        .collect()
}

/// One icon on a frame: which, its top-left corner, the factor it is drawn at and the percent of
/// it kept.
#[derive(Clone, Copy)]
struct Shown {
    seed: u64,
    x: u32,
    y: u32,
    factor: u32,
    kept: u32,
}

fn left(x: u32, y: u32) -> Shown {
    faded_left(x, y, 100)
}

/// The left icon, `kept` percent of it its own.
fn faded_left(x: u32, y: u32, kept: u32) -> Shown {
    Shown {
        seed: LEFT_SEED,
        x,
        y,
        factor: 1000,
        kept,
    }
}

fn right(x: u32, y: u32) -> Shown {
    Shown {
        seed: RIGHT_SEED,
        x,
        y,
        factor: 1000,
        kept: 100,
    }
}

/// The frame: black, each icon resampled by its factor as every search resamples a template.
fn scene(shown: &[Shown]) -> Scene {
    let mut pixels = vec![0_u8; (WIDTH * HEIGHT * 3) as usize];
    for icon in shown {
        let width = scaled_length(ICON_WIDTH, icon.factor);
        let height = scaled_length(ICON_HEIGHT, icon.factor);
        let values = resample_pixels(
            &faded_values(icon.seed, icon.kept),
            (ICON_WIDTH, ICON_HEIGHT),
            1,
            (width, height),
        )
        .expect("resampled icon");
        for y in 0..height {
            for x in 0..width {
                let start = (((icon.y + y) * WIDTH + icon.x + x) * 3) as usize;
                pixels[start..start + 3].copy_from_slice(&[values[(y * width + x) as usize]; 3]);
            }
        }
    }
    Scene::from_rgb8(WIDTH, HEIGHT, &pixels).expect("scene")
}

/// The two icons' templates.
#[derive(Debug)]
struct Assets;

impl AssetResolver for Assets {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        let seed = match path {
            "left.png" => LEFT_SEED,
            "right.png" => RIGHT_SEED,
            _ => return Err(RecognitionPackError::fatal("no such fixture asset")),
        };
        let pixels = icon_values(seed)
            .into_iter()
            .flat_map(|value| [value; 3])
            .collect::<Vec<_>>();
        Ok(encode_png(ICON_WIDTH, ICON_HEIGHT, &pixels))
    }
}

/// Reads `ALPHA` over every region it is given, and logs each.
#[derive(Debug, Default)]
struct Reads(Mutex<Vec<PackRect>>);

impl Reads {
    fn regions(&self) -> Vec<PackRect> {
        self.0.lock().expect("region log").clone()
    }
}

impl VisionProvider for Reads {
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
        self.0.lock().expect("region log").push(request.region);
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: "ALPHA".to_owned(),
            blocks: vec![OcrProviderTextBlock {
                text: "ALPHA".to_owned(),
                rect: request.region,
                confidence: Some(0.875),
            }],
            confidence: Some(0.875),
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

fn rect(x: i32, y: i32, width: i32, height: i32) -> PackRect {
    PackRect {
        x,
        y,
        width,
        height,
    }
}

/// An icon's template over the whole frame, unique by 1 milli, searched at 1000 and 2000 when
/// `scales`.
fn anchor(id: &str, path: &str, scales: bool) -> Value {
    let mut target = json!({"type": "template", "id": id, "template_path": path,
                            "region": "full_frame", "threshold": 0.9,
                            "unique": {"margin_milli": 1}});
    if scales {
        target["scales"] = json!({"factors_milli": [1000, 2000]});
    }
    target
}

/// The region between the two icons.
fn between() -> Value {
    json!({"mode": "between_templates",
           "left": {"anchor_target_id": "icon/left", "inset": 2},
           "right": {"anchor_target_id": "icon/right", "inset": 3},
           "top": {"from": "right", "offset": -1}, "height": 14, "min_width": 10})
}

fn ocr(id: &str, region: Value) -> Value {
    json!({"type": "ocr", "id": id, "region": region, "languages": ["en"], "timeout_ms": 1000,
           "match_mode": "exact", "expected": ["ALPHA"], "case_sensitive": false,
           "minimum_confidence": 0.8, "model_ref": "PP-OCRv6_medium",
           "model_sha256": MODEL_SHA256})
}

/// The pack: the two anchors (targets 0 and 1), `text/between` over `region` (target 2) and the
/// check `check/any`, which passes with the left icon or the text.
fn pack(region: Value, scales: bool) -> Value {
    json!({
        "schema_version": "0.7",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"match_metric": "ccoeff_normed"},
        "targets": [
            anchor("icon/left", "left.png", scales),
            anchor("icon/right", "right.png", scales),
            ocr("text/between", region),
            {"type": "composite", "id": "check/any", "mode": "any_of",
             "members": ["icon/left", "text/between"]}
        ]
    })
}

/// An evaluator of `pack` read by `provider`, its searches on a clock that never moves (the logic
/// tests' epoch).
fn evaluator(pack: &Value, provider: &Arc<Reads>) -> RecognitionEvaluator {
    let pack = load_pack_from_json_str(&pack.to_string()).expect("pack loads");
    RecognitionEvaluator::with_vision_provider(pack, Arc::new(Assets), provider.clone())
        .expect("evaluator")
        .with_search_clock(SearchClock::new(crate::ocr_preprocess::test_epoch))
}

/// `text/between` evaluated over `region` on a frame of `shown`, and the regions read.
fn read(
    region: Value,
    scales: bool,
    shown: &[Shown],
) -> (RecognitionPackResult<TargetEvaluation>, Vec<PackRect>) {
    let provider = Arc::new(Reads::default());
    let result =
        evaluator(&pack(region, scales), &provider).evaluate_target(&scene(shown), "text/between");
    (result, provider.regions())
}

fn region_of(evaluation: &TargetEvaluation) -> &OcrRegionEvidence {
    &evaluation.ocr.as_ref().expect("OCR evidence").region
}

fn icon_box(x: i32, y: i32, width: i32, height: i32) -> OcrRegionRect {
    OcrRegionRect {
        x,
        y,
        width,
        height,
    }
}

// The bounds: the left icon's right edge plus 2, the right icon's left edge less 3; the top the
// right icon's less 1 (or the left icon's, `top.from` left). A short and a long text alike: the
// width is what the two icons leave. The evidence names both anchors and no single one.
#[test]
fn between_reads_from_the_left_icons_right_edge_to_the_right_icons_left_edge() {
    for (right_x, right_y, expected) in [
        (60, 41, rect(38, 40, 19, 14)),
        (200, 43, rect(38, 42, 159, 14)),
    ] {
        let (result, regions) = read(between(), false, &[left(20, 40), right(right_x, right_y)]);
        let evaluation = result.expect("evaluated");
        assert!(evaluation.passed, "{expected:?}: {}", evaluation.message);
        assert_eq!(regions, [expected]);
        let region = region_of(&evaluation);
        assert_eq!(region.roi, Some(OcrRegionRect::from(expected)));
        assert_eq!((region.width, region.height), (expected.width, 14));
        assert_eq!(region.unresolved, None);
        assert_eq!(region.anchor_target_id, None);
        assert_eq!(region.anchor_match, None);
        assert_eq!(region.offset, None);
        let between = region.between.as_ref().expect("both anchors");
        assert_eq!(between.left.anchor_target_id, "icon/left");
        assert_eq!(between.left.anchor_match.rect, icon_box(20, 40, 16, 12));
        assert_eq!(between.right.anchor_target_id, "icon/right");
        assert_eq!(
            between.right.anchor_match.rect,
            icon_box(right_x as i32, right_y as i32, 16, 12)
        );
        assert!(between.left.anchor_match.passed && between.right.anchor_match.passed);
        assert_eq!(
            (
                between.left.inset,
                between.right.inset,
                between.top_from,
                between.top_offset,
                between.min_width
            ),
            (2, 3, OcrBetweenSide::Right, -1, 10)
        );
    }

    let mut from_left = between();
    from_left["top"]["from"] = json!("left");
    let (result, regions) = read(from_left, false, &[left(20, 40), right(60, 47)]);
    assert!(result.expect("evaluated").passed);
    assert_eq!(regions, [rect(38, 39, 19, 14)]);

    // Exactly the least width is read.
    let (result, regions) = read(between(), false, &[left(20, 40), right(51, 41)]);
    assert!(result.expect("evaluated").passed);
    assert_eq!(regions, [rect(38, 40, 10, 14)]);
}

// A region that cannot be placed is not read and says why, with both anchors in its evidence:
// an icon missing or shown twice is `anchor_not_matched`, bounds that crossed or lie 9 apart are
// `region_too_narrow`. Asked whether it passed it did not (`ocr_region_unresolved`, no error);
// read as an observation it is the error `ocr_region_unresolved`. No provider call.
#[test]
fn between_a_region_that_cannot_be_placed_is_not_read_and_says_why() {
    use actingcommand_contract::OcrRegionUnresolvedReason::{AnchorNotMatched, RegionTooNarrow};
    for (case, shown, reason, passed) in [
        (
            "no left icon",
            vec![right(60, 41)],
            AnchorNotMatched,
            (false, true),
        ),
        (
            "no right icon",
            vec![left(20, 40)],
            AnchorNotMatched,
            (true, false),
        ),
        (
            "the left icon twice",
            vec![left(20, 40), left(120, 80), right(60, 41)],
            AnchorNotMatched,
            (false, true),
        ),
        (
            "crossed",
            vec![left(100, 40), right(10, 41)],
            RegionTooNarrow,
            (true, true),
        ),
        (
            "9 wide",
            vec![left(20, 40), right(50, 41)],
            RegionTooNarrow,
            (true, true),
        ),
    ] {
        let provider = Arc::new(Reads::default());
        let evaluator = evaluator(&pack(between(), false), &provider);
        let frame = scene(&shown);

        let evaluation = evaluator
            .evaluate_target(&frame, "text/between")
            .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert!(!evaluation.passed, "{case}");
        assert!(
            evaluation
                .failure
                .as_ref()
                .is_some_and(|failure| failure.is(RecognitionPackCode::OcrRegionUnresolved)),
            "{case}"
        );
        let region = region_of(&evaluation);
        assert_eq!(region.unresolved, Some(reason), "{case}");
        assert_eq!(region.roi, None, "{case}");
        assert_eq!((region.width, region.height), (10, 14), "{case}: declared");
        let between = region.between.as_ref().expect("both anchors");
        assert_eq!(
            (
                between.left.anchor_match.passed,
                between.right.anchor_match.passed
            ),
            passed,
            "{case}"
        );

        let error = evaluator
            .evaluate_ocr_observation(&frame, "text/between")
            .expect_err("an observation of a region not placed");
        assert_eq!(
            error.code(),
            RecognitionPackErrorCode::RegionUnresolved,
            "{case}"
        );
        assert_eq!(
            error.region().and_then(|region| region.unresolved),
            Some(reason),
            "{case}"
        );
        assert!(provider.regions().is_empty(), "{case}: no provider call");
    }
}

// The left icon at 0.982 and a second, fainter copy at 0.931, both over the anchor's threshold
// 0.9 and 51 milli apart, far more than its margin of 1. As the region's anchor it is not unique:
// the region is `anchor_not_matched` and nothing is read, whichever of the two would have been
// picked. Evaluated on its own, as a page rule or a check member evaluates it, the same anchor on
// the same frame still passes by its margin, its match the brighter copy and no second place
// recorded, before or after the region on one frame alike.
#[test]
fn between_an_anchor_with_a_second_place_at_its_bar_does_not_place_the_region() {
    let frame = scene(&[
        faded_left(20, 40, 84),
        faded_left(120, 80, 72),
        right(60, 41),
    ]);
    let provider = Arc::new(Reads::default());
    let evaluator = evaluator(&pack(between(), false), &provider);

    let evaluation = evaluator
        .evaluate_target(&frame, "text/between")
        .expect("evaluated");
    assert!(!evaluation.passed);
    let region = region_of(&evaluation);
    assert_eq!(
        region.unresolved,
        Some(OcrRegionUnresolvedReason::AnchorNotMatched)
    );
    assert_eq!(region.roi, None);
    let anchors = region.between.as_ref().expect("both anchors");
    assert!(!anchors.left.anchor_match.passed);
    assert!(anchors.right.anchor_match.passed);
    assert_eq!(anchors.left.anchor_match.rect, icon_box(20, 40, 16, 12));
    assert!(
        (0.975..0.99).contains(&anchors.left.anchor_match.score),
        "{}",
        anchors.left.anchor_match.score
    );
    let error = evaluator
        .evaluate_ocr_observation(&frame, "text/between")
        .expect_err("an observation of a region not placed");
    assert_eq!(
        error.region().and_then(|region| region.unresolved),
        Some(OcrRegionUnresolvedReason::AnchorNotMatched)
    );
    assert!(provider.regions().is_empty(), "no provider call");

    let alone = evaluator
        .evaluate_target(&frame, "icon/left")
        .expect("evaluated");
    assert!(alone.passed, "{}", alone.message);
    let template = alone.template.expect("the match");
    assert_eq!((template.x, template.y), (20, 40));
    let uniqueness = alone.uniqueness.expect("the uniqueness check");
    assert_eq!(
        (uniqueness.margin_milli, uniqueness.second_score_milli),
        (1, None)
    );

    for region_first in [true, false] {
        let context = evaluator.scene_context(&frame);
        let order: [&str; 2] = if region_first {
            ["text/between", "icon/left"]
        } else {
            ["icon/left", "text/between"]
        };
        let mut passed = order.map(|target| {
            (
                target,
                context.evaluate_target(target).expect("evaluated").passed,
            )
        });
        passed.sort_unstable();
        assert_eq!(
            passed,
            [("icon/left", true), ("text/between", false)],
            "region first: {region_first}"
        );
    }
    assert!(provider.regions().is_empty(), "no provider call");
}

// The left icon at 0.982 and a fainter copy at 0.852, below the anchor's threshold 0.9; the
// anchor's margin widened to 200 milli. As the region's anchor it is unique (one place reaches its
// bar) and the region is read from the brighter copy, as from a single icon. Evaluated on its own
// the same anchor fails by its margin, the fainter copy its second place.
#[test]
fn between_an_anchor_alone_at_its_bar_places_the_region_whatever_its_margin() {
    let frame = scene(&[
        faded_left(20, 40, 84),
        faded_left(120, 80, 62),
        right(60, 41),
    ]);
    let mut wide = pack(between(), false);
    wide["targets"][0]["unique"]["margin_milli"] = json!(200);
    let provider = Arc::new(Reads::default());
    let evaluator = evaluator(&wide, &provider);

    let evaluation = evaluator
        .evaluate_target(&frame, "text/between")
        .expect("evaluated");
    assert!(evaluation.passed, "{}", evaluation.message);
    assert_eq!(provider.regions(), [rect(38, 40, 19, 14)]);
    let region = region_of(&evaluation);
    assert_eq!(region.roi, Some(icon_box(38, 40, 19, 14)));
    let anchors = region.between.as_ref().expect("both anchors");
    assert!(anchors.left.anchor_match.passed && anchors.right.anchor_match.passed);
    assert_eq!(anchors.left.anchor_match.rect, icon_box(20, 40, 16, 12));

    let alone = evaluator
        .evaluate_target(&frame, "icon/left")
        .expect("evaluated");
    assert!(!alone.passed);
    assert!(
        alone
            .failure
            .as_ref()
            .is_some_and(|failure| failure.is(RecognitionPackCode::TargetMatchNotUnique)),
        "{}",
        alone.message
    );
    let uniqueness = alone.uniqueness.expect("the uniqueness check");
    assert_eq!(uniqueness.margin_milli, 200);
    assert_eq!(uniqueness.second_rect, Some(rect(120, 80, 16, 12)));
}

// A region placed past the frame's bottom (`out_of_frame`, its rectangle kept) stays an error
// where a pass is asked, as a `template_relative` region's does, and is not read. So does one
// whose top lies the largest offset the declaration admits (the frame's height, 120) below its
// anchor: its rectangle is kept and it never overflows (an offset past it is refused, see the
// declaration's rules).
#[test]
fn between_out_of_the_frame_stays_an_error_even_at_the_largest_offset() {
    let provider = Arc::new(Reads::default());
    let error = evaluator(&pack(between(), false), &provider)
        .evaluate_target(&scene(&[left(20, 100), right(60, 108)]), "text/between")
        .expect_err("out of the frame");
    assert_eq!(error.code(), RecognitionPackErrorCode::RegionUnresolved);
    let region = error.region().expect("region evidence");
    assert_eq!(
        region.unresolved,
        Some(OcrRegionUnresolvedReason::OutOfFrame)
    );
    assert_eq!(region.roi, Some(icon_box(38, 107, 19, 14)));
    assert_eq!((region.width, region.height), (19, 14));

    let mut far = between();
    far["top"]["offset"] = json!(120);
    let error = evaluator(&pack(far, false), &provider)
        .evaluate_target(&scene(&[left(20, 40), right(60, 108)]), "text/between")
        .expect_err("out of the frame");
    let region = error.region().expect("region evidence");
    assert_eq!(
        region.unresolved,
        Some(OcrRegionUnresolvedReason::OutOfFrame)
    );
    assert_eq!(region.roi, Some(icon_box(38, 228, 19, 14)));
    assert!(provider.regions().is_empty(), "no provider call");
}

// Workflow #390 R-10: a check that holds the region as a member is judged, not refused, when the
// region cannot be placed: it passes by its other member (the left icon) or not at all.
#[test]
fn between_a_check_member_that_cannot_be_placed_does_not_pass() {
    for (case, shown, check_passed) in [
        ("no left icon", vec![right(60, 41)], false),
        ("9 wide", vec![left(20, 40), right(50, 41)], true),
    ] {
        let provider = Arc::new(Reads::default());
        let check = evaluator(&pack(between(), false), &provider)
            .evaluate_target(&scene(&shown), "check/any")
            .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(check.passed, check_passed, "{case}");
        assert!(provider.regions().is_empty(), "{case}: no provider call");
    }
}

// Anchors that declare `scales`: the left inset follows the left icon's factor (1000: 2), the
// right inset the right icon's (2000: 6), and the top's offset, the height and the least width
// the right icon's, `top.from` (2000: -2, 28 and 20). The evidence keeps what was declared.
#[test]
fn between_each_inset_follows_its_own_anchor_and_the_rest_the_top_ones() {
    let large_right = |x: u32| Shown {
        seed: RIGHT_SEED,
        x,
        y: 41,
        factor: 2000,
        kept: 100,
    };
    let (result, regions) = read(between(), true, &[left(20, 40), large_right(100)]);
    let evaluation = result.expect("evaluated");
    assert!(evaluation.passed, "{}", evaluation.message);
    assert_eq!(regions, [rect(38, 39, 56, 28)]);
    let region = region_of(&evaluation);
    assert_eq!((region.width, region.height), (56, 28));
    let anchors = region.between.as_ref().expect("both anchors");
    assert_eq!(anchors.left.anchor_match.rect, icon_box(20, 40, 16, 12));
    assert_eq!(anchors.right.anchor_match.rect, icon_box(100, 41, 32, 24));
    assert_eq!(
        (
            anchors.left.inset,
            anchors.right.inset,
            anchors.top_offset,
            anchors.min_width
        ),
        (2, 3, -1, 10)
    );

    // 19 wide is read at 1000 and too narrow at 2000.
    let (result, regions) = read(between(), true, &[left(20, 40), large_right(63)]);
    let evaluation = result.expect("evaluated");
    assert!(!evaluation.passed);
    assert_eq!(
        region_of(&evaluation).unresolved,
        Some(OcrRegionUnresolvedReason::RegionTooNarrow)
    );
    assert!(regions.is_empty());
}

// A `template_relative` region reads and records as before: its evidence holds exactly the nine
// members it held, no `between`.
#[test]
fn between_a_region_beside_one_anchor_records_what_it_recorded() {
    let beside = json!({"mode": "template_relative", "anchor_target_id": "icon/left",
                        "offset": {"x": 18, "y": 0}, "width": 19, "height": 14});
    let (result, regions) = read(beside, false, &[left(20, 40), right(60, 41)]);
    let evaluation = result.expect("evaluated");
    assert!(evaluation.passed, "{}", evaluation.message);
    assert_eq!(regions, [rect(38, 40, 19, 14)]);
    let region = region_of(&evaluation);
    assert_eq!(region.between, None);
    let value = serde_json::to_value(region).expect("serialized");
    let mut keys = value
        .as_object()
        .expect("object")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    keys.sort();
    assert_eq!(
        keys,
        [
            "anchor_match",
            "anchor_target_id",
            "frame_height",
            "frame_width",
            "height",
            "offset",
            "roi",
            "unresolved",
            "width"
        ]
    );
    let text = serde_json::to_string(region).expect("serialized");
    let again: OcrRegionEvidence = serde_json::from_str(&text).expect("reads");
    assert_eq!(serde_json::to_string(&again).expect("serialized"), text);
}

/// The refusal of `pack`, loaded and admitted as an evaluator is.
fn refusal(pack: &Value) -> RecognitionPackError {
    match load_pack_from_json_str(&pack.to_string())
        .and_then(|pack| RecognitionEvaluator::with_asset_resolver(pack, Arc::new(Assets)))
    {
        Ok(_) => panic!("admitted: {pack}"),
        Err(error) => error,
    }
}

// The declaration: each member and each side's exactly; the two anchors distinct static
// templates of the pack that declare `unique`; the insets, the height and the least width within
// the coordinate space, the top's offset within its height either way (so that a region placed
// from an anchor on the frame never leaves the `i32` range); never located, never a color check's
// region, never sampled, and neither anchor sampled.
#[test]
fn between_each_broken_rule_of_the_declaration_is_refused() {
    let region_pack = |change: &dyn Fn(&mut Value)| {
        let mut region = between();
        change(&mut region);
        pack(region, false)
    };
    for (pointer, change) in [
        (
            "/targets/2/region/left/edge",
            &(|region: &mut Value| region["left"]["edge"] = json!("right")) as &dyn Fn(&mut Value),
        ),
        ("/targets/2/region/max_width", &|region: &mut Value| {
            region["max_width"] = json!(40)
        }),
        ("/targets/2/region/top/inset", &|region: &mut Value| {
            region["top"]["inset"] = json!(0)
        }),
    ] {
        let error = refusal(&region_pack(change));
        let issue = error.declaration_issue().expect("a declaration refusal");
        assert_eq!(issue.field_path, pointer);
        assert_eq!(issue.reason, ResourceDeclarationReason::UnknownField);
    }

    let parse = "failed to parse recognition pack JSON";
    for (case, change, words) in [
        (
            "no least width",
            &(|region: &mut Value| {
                region.as_object_mut().expect("region").remove("min_width");
            }) as &dyn Fn(&mut Value),
            parse,
        ),
        (
            "a third side",
            &|region: &mut Value| region["top"]["from"] = json!("middle"),
            parse,
        ),
        (
            "one anchor twice",
            &|region: &mut Value| region["right"]["anchor_target_id"] = json!("icon/left"),
            "names one anchor on both sides",
        ),
        (
            "a negative inset",
            &|region: &mut Value| region["left"]["inset"] = json!(-1),
            "left.inset must be in 0..=320",
        ),
        (
            "an inset past the width",
            &|region: &mut Value| region["right"]["inset"] = json!(321),
            "right.inset must be in 0..=320",
        ),
        (
            "a top offset above the frame's height",
            &|region: &mut Value| region["top"]["offset"] = json!(-121),
            "top.offset must be in -120..=120",
        ),
        (
            "a top offset past the frame's height",
            &|region: &mut Value| region["top"]["offset"] = json!(121),
            "top.offset must be in -120..=120",
        ),
        (
            "a top offset that would overflow",
            &|region: &mut Value| region["top"]["offset"] = json!(i32::MAX),
            "top.offset must be in -120..=120",
        ),
        (
            "no height",
            &|region: &mut Value| region["height"] = json!(0),
            "height must be in 1..=120",
        ),
        (
            "a height past the frame",
            &|region: &mut Value| region["height"] = json!(121),
            "height must be in 1..=120",
        ),
        (
            "no least width at all",
            &|region: &mut Value| region["min_width"] = json!(0),
            "min_width must be in 1..=320",
        ),
        (
            "a least width past the frame",
            &|region: &mut Value| region["min_width"] = json!(321),
            "min_width must be in 1..=320",
        ),
        (
            "an anchor that is no template",
            &|region: &mut Value| region["right"]["anchor_target_id"] = json!("check/any"),
            "must name a static template target",
        ),
        (
            "an anchor the pack lacks",
            &|region: &mut Value| region["left"]["anchor_target_id"] = json!("icon/none"),
            "must name a static template target",
        ),
    ] {
        let error = refusal(&region_pack(change));
        assert!(
            error.message().contains(words),
            "{case}: {}",
            error.message()
        );
    }

    let mut plain_anchor = pack(between(), false);
    plain_anchor["targets"][1]
        .as_object_mut()
        .expect("anchor")
        .remove("unique");
    let error = refusal(&plain_anchor);
    assert!(
        error
            .message()
            .contains("right anchor 'icon/right' must declare unique"),
        "{}",
        error.message()
    );

    let mut located = pack(between(), false);
    located["targets"][2]["locate"] =
        json!({"normalize": "identity_v1", "blocks": "detect", "line_merge": {"gap_factor": 0}});
    let error = refusal(&located);
    let issue = error.declaration_issue().expect("a declaration refusal");
    assert_eq!(issue.field_path, "/targets/2/locate");
    assert_eq!(issue.reason, ResourceDeclarationReason::InvalidValue);
    assert!(
        error
            .message()
            .contains("a region between two templates is read, never located"),
        "{}",
        error.message()
    );

    let mut checked = pack(between(), false);
    checked["targets"][0]["color_check"] = json!({"region": between(), "expected": [255, 0, 0]});
    let error = refusal(&checked);
    let issue = error.declaration_issue().expect("a declaration refusal");
    assert_eq!(issue.field_path, "/targets/0/color_check/region/mode");
    assert_eq!(issue.reason, ResourceDeclarationReason::InvalidValue);

    for (sampled, words) in [
        (
            "text/between",
            "a region between two templates cannot be sampled",
        ),
        (
            "icon/right",
            "its per-frame template anchors cannot declare target consensus",
        ),
    ] {
        let mut consensus = pack(between(), false);
        consensus["target_consensus"] = json!({sampled: {"samples": [{}], "k": 1}});
        let error = refusal(&consensus);
        assert!(
            error.message().contains(words),
            "{sampled}: {}",
            error.message()
        );
    }
}

// A candidate layout never reads the region. A fixed slot whose target is the region, or the
// check that holds it as a member, is refused at the slot target's pointer; a feature that would
// read the region at an offset is refused too, since only a rectangle region moves.
#[test]
fn between_a_candidate_layout_never_reads_the_region() {
    let layout = |feature: Value, slot_targets: Value| {
        let mut slotted = pack(between(), false);
        slotted["candidate_layouts"] = json!([{
            "id": "choices", "page_id": "neutral/list", "kind": "fixed_slots",
            "features": [feature],
            "slots": [{"rect": {"x": 40, "y": 20, "width": 120, "height": 60},
                       "click": {"x": 40, "y": 20, "width": 120, "height": 60},
                       "targets": slot_targets}]
        }]);
        slotted
    };
    for target in ["text/between", "check/any"] {
        let error = refusal(&layout(
            json!({"name": "business_id", "value": "passed"}),
            json!({"business_id": target}),
        ));
        let words = format!(
            "/candidate_layouts/0/slots/0/targets/business_id: target '{target}' reads between two templates"
        );
        assert!(error.message().contains(&words), "{}", error.message());
    }

    let error = refusal(&layout(
        json!({"name": "business_id", "value": "passed",
               "target": "text/between", "offset": {"x": 0, "y": 0}}),
        json!({}),
    ));
    assert!(
        error.message().contains(
            "/candidate_layouts/0/features/0/target: OCR target 'text/between' read at an offset needs a rectangle region"
        ),
        "{}",
        error.message()
    );
}

/// An uncompressed RGB PNG.
fn encode_png(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let mut scanlines = Vec::new();
    for row in pixels.chunks((width * 3) as usize) {
        scanlines.push(0);
        scanlines.extend_from_slice(row);
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    let mut zlib = vec![0x78, 0x01];
    let blocks = scanlines.chunks(65_535).collect::<Vec<_>>();
    for (index, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(index + 1 == blocks.len()));
        let length = block.len() as u16;
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in &scanlines {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let mut crc = 0xffff_ffff_u32;
    for byte in kind.iter().chain(data) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    png.extend_from_slice(&(!crc).to_be_bytes());
}
