// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4b (`contracts/display-adapter.md` sections 3, 4 and 8, "A declared anchor";
// `contracts/resource-declarations.md`, "A box's display anchor"): through the kernel's frame gate,
// a recognition target's own box whose package declares its anchor (`display_anchor`) is placed
// with that anchor, whole; such a box that does not fit fails its own target alone, while a box
// without the member that does not fit fails the whole pack as before; the placed copies are kept
// per kind of rule; and on the base's display, a pure scale and a display within a pixel of the
// base's shape a package that writes the member everywhere it may reads byte for byte as one that
// writes it nowhere.
//
// The frames are synthetic and neutral, the base 1280x720 but for the last test's. On 2400x1080 an
// instance's rule by the factor 1734 (867/500) with its anchors on the safe area, insets of 30 left
// and right, gives the scale frame 1384x623 and the anchor area (17, 0, 1350, 623): rooms of 70
// across and -97 down, so an anchor moves a coordinate by 17 + 0, 35 or 70 across and by 0, -49 or
// -97 down. A scale-frame coordinate `v` is the device pixel round_half_up(v * 867 / 500). The
// places the measured layout put four boxes at, in tenths of a device pixel (the brief's formulas),
// are 22647 for x 1254 kept to the middle across, 10383 for x 512 kept to the end, 2034 for x 100
// kept to the start and 2626 for y 200 kept to the middle down. By the factor 8000 on the screen the
// scale frame is 300x135, where a box at x 400 lies wholly outside it, with an anchor or without.

use super::*;
use actingcommand_contract::{CaptureInsets, DisplayMapKind, DisplayScaleBy};
use actingcommand_device::CaptureBackendName;
use actingcommand_display_adapter::Point as MapPoint;
use actingcommand_recognition::SceneLayout;
use actingcommand_recognition_pack::{
    AssetResolver, NnProviderLabel, NnProviderRequest, NnProviderResult, OcrProviderRequest,
    OcrProviderResult, OcrProviderTextBlock, PlacedEvaluator, RecognitionPack,
    RecognitionPackError, RecognitionPackResult, VisionProviderError, load_pack_from_json_str,
};
use serde_json::{Value, json};
use std::sync::Mutex;

const BASE: (u32, u32) = (1280, 720);
const WIDE: (u32, u32) = (2400, 1080);
/// The insets of the safe area the wide display declares, in device pixels.
const SAFE_AREA: CaptureInsets = CaptureInsets {
    left: 30,
    top: 0,
    right: 30,
    bottom: 0,
};
/// The template's side.
const SIDE: u32 = 12;
const HOME: [u8; 3] = [200, 0, 0];
const PROBE: [u8; 3] = [0, 200, 0];
const PAGE: &str = "page/home";
const HOME_PAGE: &str = "neutral/home";
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The template's texture: no two neighbours alike.
fn texture(x: u32, y: u32) -> u8 {
    (40 + (x * 53 + y * 97 + (x * y % 7) * 29 + ((x + 2 * y) % 5) * 41) % 176) as u8
}

#[derive(Debug)]
struct MarkAsset(Vec<u8>);

impl AssetResolver for MarkAsset {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        if path == "mark.png" {
            Ok(self.0.clone())
        } else {
            Err(RecognitionPackError::fatal("no such fixture asset"))
        }
    }
}

/// A vision provider that reads "7" in every region it is asked for, keeping each region it reads,
/// and takes every region it classifies for "kind".
#[derive(Debug, Default)]
struct Reads(Mutex<Vec<PackRect>>);

impl Reads {
    fn regions(&self) -> Vec<PackRect> {
        self.0.lock().expect("the regions read").clone()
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
        Ok(())
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        self.0
            .lock()
            .expect("the regions read")
            .push(request.region);
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: "7".to_owned(),
            blocks: vec![OcrProviderTextBlock {
                text: "7".to_owned(),
                rect: request.region,
                confidence: Some(0.9),
            }],
            confidence: Some(0.9),
            detection: None,
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Ok(NnProviderResult {
            labels: vec![NnProviderLabel {
                label: "kind".to_owned(),
                score: 0.9,
            }],
        })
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

/// A region of the pack, four numbers.
fn region(x: i32, y: i32, width: i32, height: i32) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

fn template(id: &str, area: Value) -> Value {
    json!({"type": "template", "id": id, "template_path": "mark.png", "region": area,
           "threshold": 0.9})
}

fn colour(id: &str, area: Value, expected: [u8; 3]) -> Value {
    json!({"type": "color", "id": id, "region": area, "expected": expected})
}

fn digest(id: &str, area: Value) -> Value {
    json!({"type": "color_digest", "id": id, "region": area, "algorithm": "color_digest.v1",
           "columns": 2, "rows": 2, "cells": "000000000000000000000000",
           "max_mean_milli": 100})
}

fn text(id: &str, area: Value) -> Value {
    json!({"type": "ocr", "id": id, "region": area, "languages": ["en"], "timeout_ms": 1000,
           "match_mode": "exact", "expected": ["7"], "case_sensitive": false,
           "minimum_confidence": 0.5, "model_ref": "PP-OCRv6_medium",
           "model_sha256": MODEL_SHA256})
}

fn kind(id: &str, area: Value) -> Value {
    json!({"type": "nn", "id": id, "region": area, "model_ref": "fixture-page-model",
           "model_sha256": MODEL_SHA256, "candidate_labels": ["kind"], "minimum_score": 0.5,
           "selection": "label", "expected_label": "kind", "timeout_ms": 1000})
}

/// `target` declaring the anchor `word`.
fn anchored(mut target: Value, word: &str) -> Value {
    target["display_anchor"] = json!(word);
    target
}

/// The 1280x720 evaluator of `targets`, its template the texture and its vision provider `reads`.
fn evaluator(targets: Vec<Value>, reads: &Arc<Reads>) -> RecognitionEvaluator {
    evaluator_on(BASE, targets, reads)
}

fn evaluator_on(base: (u32, u32), targets: Vec<Value>, reads: &Arc<Reads>) -> RecognitionEvaluator {
    let pack = load_pack_from_json_str(
        &json!({
            "schema_version": "0.7",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": base.0, "height": base.1},
            "defaults": {"color_max_distance": 4.0},
            "targets": targets
        })
        .to_string(),
    )
    .expect("recognition pack");
    let png = super::unique_tests::encode_png(SIDE, SIDE, |x, y| [texture(x, y); 3]);
    RecognitionEvaluator::with_vision_provider(pack, Arc::new(MarkAsset(png)), Arc::clone(reads))
        .expect("recognition evaluator")
}

/// A box of device pixels `(left, top, right, bottom)` and its colour.
type Painted = ((u32, u32, u32, u32), [u8; 3]);

/// A device frame of `size`, black but for each painted box in its colour.
fn frame(size: (u32, u32), painted: &[Painted]) -> Frame {
    let width = size.0 as usize;
    let mut pixels = vec![0_u8; width * size.1 as usize * 3];
    for &((left, top, right, bottom), colour) in painted {
        for y in top as usize..bottom as usize {
            for x in left as usize..right as usize {
                let at = (y * width + x) * 3;
                pixels[at..at + 3].copy_from_slice(&colour);
            }
        }
    }
    Frame::from_pixels(
        size.0,
        size.1,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a device frame")
}

/// An instance's rule by the factor `factor_milli`, its anchors on `anchor_area`.
fn by_factor(factor_milli: u32, anchor_area: &str) -> StandardPackDisplayLayout {
    let mut layout = by_height(anchor_area);
    layout.scale.by = DisplayScaleBy::Factor;
    layout.scale.factor_milli = Some(factor_milli);
    layout
}

/// A rule by height on the screen, its anchors on `anchor_area`.
fn by_height(anchor_area: &str) -> StandardPackDisplayLayout {
    serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": "neutral",
        "scale": {"by": "height", "area": "screen"},
        "anchor_area": anchor_area,
        "correction": {"radius_px": 16}
    }))
    .expect("display rule")
}

/// The copy of `evaluator` placed for `scene`'s layout, its pack.
fn placed_pack(evaluator: &RecognitionEvaluator, scene: &Scene) -> RecognitionPack {
    match evaluator.on_scene(scene) {
        Ok(PlacedEvaluator::Placed(placed)) => placed.pack().clone(),
        Ok(PlacedEvaluator::Base(_)) => panic!("a translated scene is read by a placed copy"),
        Err(error) => panic!("the pack is placed: {error:?}"),
    }
}

/// The region, four numbers, of the target `id` of `pack`.
fn region_of(pack: &RecognitionPack, id: &str) -> PackRect {
    let region = pack.targets.iter().find_map(|target| match target {
        RecognitionTarget::Template(target) if target.id == id => Some(target.region.clone()),
        RecognitionTarget::Ocr(target) if target.id == id => Some(target.region.clone()),
        RecognitionTarget::Nn(target) if target.id == id => Some(target.region.clone()),
        RecognitionTarget::Color(target) if target.id == id => {
            Some(PackRegion::Rect(target.region))
        }
        RecognitionTarget::ColorDigest(target) if target.id == id => {
            Some(PackRegion::Rect(target.region))
        }
        _ => None,
    });
    match region {
        Some(PackRegion::Rect(rect)) => rect,
        other => panic!("{id}: {other:?}"),
    }
}

/// The colour check's region, four numbers, of the template target `id` of `pack`.
fn check_of(pack: &RecognitionPack, id: &str) -> PackRect {
    let region = pack.targets.iter().find_map(|target| match target {
        RecognitionTarget::Template(target) if target.id == id => target
            .color_check
            .as_ref()
            .map(|check| check.region.clone()),
        _ => None,
    });
    match region {
        Some(PackRegion::Rect(rect)) => rect,
        other => panic!("{id}: {other:?}"),
    }
}

/// The targets of the wide display: a colour probe under `top`, a text area under `right`, a
/// template under `left` whose colour check names `bottom_right`, a template under `top_right`
/// whose colour check names none, and the two fields of one reading, each its own OCR target, one
/// under `left` and one under `right`.
fn wide_targets() -> Vec<Value> {
    let mut left = anchored(template("mark/left", region(100, 200, 40, 40)), "left");
    left["color_check"] = json!({"region": region(1200, 650, 60, 40), "expected": PROBE,
                                 "display_anchor": "bottom_right"});
    let mut inherit = anchored(
        template("mark/inherit", region(900, 100, 40, 40)),
        "top_right",
    );
    inherit["color_check"] = json!({"region": region(700, 100, 20, 20), "expected": PROBE});
    vec![
        anchored(colour("probe/top", region(1254, 300, 20, 20), PROBE), "top"),
        anchored(text("text/right", region(512, 400, 60, 30)), "right"),
        left,
        inherit,
        anchored(text("field/left", region(100, 500, 80, 30)), "left"),
        anchored(text("field/right", region(1100, 500, 80, 30)), "right"),
    ]
}

/// The wide frame: black, with the probe's colour over the device box that covers the scale
/// frame's (1300, 294) .. (1332, 326), the probe's place under `top` and 6 pixels around it.
fn wide_frame() -> Frame {
    frame(WIDE, &[((2254, 509, 2310, 566), PROBE)])
}

/// On 2400x1080 by the factor 1734 with the anchors on the safe area, each declared box lands
/// where its anchor puts it, whole, its size kept: the colour probe (1254, 300, 20, 20) under `top`
/// at (1306, 300), the text area (512, 400, 60, 30) under `right` at (599, 351), the search region
/// (100, 200, 40, 40) under `left` at (117, 151) and not grown by the factor, its colour check
/// (1200, 650, 60, 40) under its own `bottom_right` at (1287, 553), a colour check (700, 100, 20,
/// 20) that names no anchor under its template's `top_right` at (787, 100), and the two fields of a
/// reading each under its own, (117, 451) and (1187, 451). Their device pixels lie within one of the
/// brief's formulas. The probe reads its colour there, and the same probe without the member, placed
/// with the zones of its centre (the end across, the middle down: (1341, 251)), does not; the OCR
/// provider is asked for exactly the placed text areas.
#[test]
fn s4b_on_2400x1080_by_1734_each_declared_box_lands_where_its_anchor_puts_it() {
    let frame = wide_frame();
    let scale = Resolution {
        width: BASE.0,
        height: BASE.1,
    }
    .validate_frame_with(&frame, Some(&by_factor(1734, "safe_area")), Some(SAFE_AREA))
    .unwrap_or_else(|error| panic!("the frame passes the gate: {error:?}"));
    assert_eq!(scale.map().kind(), DisplayMapKind::Translate);
    let extent = scale.map().scale_frame_extent();
    assert_eq!((extent.width(), extent.height()), (1384, 623));
    let scene = scale.scene().expect("the scale frame's scene");
    let reads = Arc::new(Reads::default());
    let evaluator = evaluator(wide_targets(), &reads);

    let placed = placed_pack(&evaluator, &scene);
    for (id, expected) in [
        ("probe/top", rect(1306, 300, 20, 20)),
        ("text/right", rect(599, 351, 60, 30)),
        ("mark/left", rect(117, 151, 40, 40)),
        ("mark/inherit", rect(987, 100, 40, 40)),
        ("field/left", rect(117, 451, 80, 30)),
        ("field/right", rect(1187, 451, 80, 30)),
    ] {
        assert_eq!(region_of(&placed, id), expected, "{id}");
    }
    assert_eq!(check_of(&placed, "mark/left"), rect(1287, 553, 60, 40));
    assert_eq!(check_of(&placed, "mark/inherit"), rect(787, 100, 20, 20));

    let device = |x: i32, y: i32| {
        scale
            .map()
            .device_point(MapPoint::new(i64::from(x), i64::from(y)))
    };
    for (case, sent, formula) in [
        ("probe/top across", device(1306, 300).x, 22_647),
        ("text/right across", device(599, 351).x, 10_383),
        ("mark/left across", device(117, 151).x, 2_034),
        ("mark/left down", device(117, 151).y, 2_626),
    ] {
        assert!(
            (sent * 10 - formula).abs() <= 10,
            "{case}: the device pixel {sent} against {formula} tenths"
        );
    }

    let probe = evaluator
        .evaluate_target(&scene, "probe/top")
        .expect("the probe reads");
    assert!(probe.passed, "{probe:?}");
    let without = evaluator_on(
        BASE,
        vec![colour("probe/top", region(1254, 300, 20, 20), PROBE)],
        &reads,
    );
    assert_eq!(
        region_of(&placed_pack(&without, &scene), "probe/top"),
        rect(1341, 251, 20, 20)
    );
    let probe = without
        .evaluate_target(&scene, "probe/top")
        .expect("the probe without the member reads");
    assert!(!probe.passed, "{probe:?}");

    for id in ["text/right", "field/left", "field/right"] {
        let read = evaluator
            .evaluate_target(&scene, id)
            .unwrap_or_else(|error| panic!("{id}: {error:?}"));
        assert!(read.passed, "{id}: {read:?}");
    }
    assert_eq!(
        reads.regions(),
        [
            rect(599, 351, 60, 30),
            rect(117, 451, 80, 30),
            rect(1187, 451, 80, 30)
        ]
    );
    for id in ["mark/left", "mark/inherit"] {
        evaluator
            .evaluate_target(&scene, id)
            .unwrap_or_else(|error| panic!("{id}: {error:?}"));
    }
}

/// The same pack with one more colour probe, (600, 650, 40, 30) under `center`, which lands at
/// 601 .. 631 down, past the scale frame's 623: that target alone is not read, its every
/// evaluation the display adapter's `display_map_unresolved` (`outside_frame`, stage
/// `display_region_map`) naming it, while the pack is placed and every other target is placed and
/// read as without it.
#[test]
fn s4b_a_declared_box_that_does_not_fit_fails_its_own_target_alone() {
    let frame = wide_frame();
    let scale = Resolution {
        width: BASE.0,
        height: BASE.1,
    }
    .validate_frame_with(&frame, Some(&by_factor(1734, "safe_area")), Some(SAFE_AREA))
    .unwrap_or_else(|error| panic!("the frame passes the gate: {error:?}"));
    let scene = scale.scene().expect("the scale frame's scene");
    let mut targets = wide_targets();
    targets.push(anchored(
        colour("probe/low", region(600, 650, 40, 30), PROBE),
        "center",
    ));
    let with_low = evaluator(targets, &Arc::new(Reads::default()));
    let without_low = evaluator(wide_targets(), &Arc::new(Reads::default()));

    let error = with_low
        .evaluate_target(&scene, "probe/low")
        .expect_err("the box does not fit the scale frame");
    let outcome = error.outcome().expect("the display adapter's outcome");
    assert_eq!(outcome.code().as_str(), "display_map_unresolved");
    assert_eq!(
        outcome.value("display_problem"),
        Some(&json!("outside_frame"))
    );
    assert_eq!(outcome.value("stage"), Some(&json!("display_region_map")));
    assert_eq!(outcome.value("target_id"), Some(&json!("probe/low")));
    assert!(error.message().contains("'probe/low' region"), "{error}");

    let placed = placed_pack(&with_low, &scene);
    let alone = placed_pack(&without_low, &scene);
    for id in [
        "probe/top",
        "text/right",
        "mark/left",
        "mark/inherit",
        "field/left",
        "field/right",
    ] {
        assert_eq!(region_of(&placed, id), region_of(&alone, id), "{id}");
        let read = |evaluator: &RecognitionEvaluator| {
            let evaluation = evaluator
                .evaluate_target(&scene, id)
                .unwrap_or_else(|error| panic!("{id}: {error:?}"));
            serde_json::to_string(&evaluation).expect("the evaluation's JSON")
        };
        assert_eq!(read(&with_low), read(&without_low), "{id}");
    }
}

/// By the factor 8000 on the screen (the scale frame 300x135), a colour probe (400, 100, 20, 20)
/// lies wholly outside the frame. Without the member, as before: the pack is not placed, its
/// refusal names no target, and every target of the pack, the probe (100, 20, 20, 20) that fits
/// too, answers it. With the member on the far probe alone (`top_left`), only that target fails,
/// naming itself, and the near probe is placed and read.
#[test]
fn s4b_a_box_without_the_member_that_does_not_fit_still_fails_the_whole_pack() {
    let frame = frame(WIDE, &[]);
    let scale = Resolution {
        width: BASE.0,
        height: BASE.1,
    }
    .validate_frame(&frame, Some(&by_factor(8000, "screen")))
    .unwrap_or_else(|error| panic!("the frame passes the gate: {error:?}"));
    let extent = scale.map().scale_frame_extent();
    assert_eq!((extent.width(), extent.height()), (300, 135));
    let scene = scale.scene().expect("the scale frame's scene");
    let reads = Arc::new(Reads::default());
    let near = colour("probe/near", region(100, 20, 20, 20), PROBE);
    let far = colour("probe/far", region(400, 100, 20, 20), PROBE);

    let whole = evaluator(vec![near.clone(), far.clone()], &reads);
    let refused = whole.on_scene(&scene).expect_err("the pack is not placed");
    assert!(
        refused
            .message()
            .starts_with("'probe/far' region is not placed on the scene"),
        "{refused}"
    );
    let outcome = refused.outcome().expect("the display adapter's outcome");
    assert_eq!(outcome.code().as_str(), "display_map_unresolved");
    assert_eq!(
        outcome.value("display_problem"),
        Some(&json!("outside_frame"))
    );
    assert_eq!(outcome.value("stage"), Some(&json!("display_region_map")));
    assert_eq!(outcome.value("target_id"), None);
    for id in ["probe/near", "probe/far"] {
        let error = whole
            .evaluate_target(&scene, id)
            .expect_err("every target answers the pack's refusal");
        assert_eq!(error, refused, "{id}");
    }

    let alone = evaluator(vec![near, anchored(far, "top_left")], &reads);
    assert_eq!(
        region_of(&placed_pack(&alone, &scene), "probe/near"),
        rect(100, 20, 20, 20)
    );
    let error = alone
        .evaluate_target(&scene, "probe/far")
        .expect_err("the far probe does not fit");
    let outcome = error.outcome().expect("the display adapter's outcome");
    assert_eq!(
        outcome.value("display_problem"),
        Some(&json!("outside_frame"))
    );
    assert_eq!(outcome.value("target_id"), Some(&json!("probe/far")));
    alone
        .evaluate_target(&scene, "probe/near")
        .expect("the near probe reads");
}

/// One evaluator reads a 320x120 frame of a 120x60 base by the factor 2 and by height, both on the
/// screen: the same map (the scale frame 160x60, a room of 40 across), but Workflow #522 S3a grows a
/// search hint without an anchor by the factor alone, so the two scenes' layouts have two keys and
/// each its own placed copy: the template's search region (10, 20, 28, 20) is (10, 20, 68, 20) by
/// the factor and (10, 20, 28, 20) by height, whichever was read first.
#[test]
fn s4b_a_placed_copy_is_kept_per_kind_of_rule() {
    let base = (120, 60);
    let frame = frame((320, 120), &[]);
    let gate = |rule: &StandardPackDisplayLayout| {
        let scale = Resolution {
            width: base.0,
            height: base.1,
        }
        .validate_frame(&frame, Some(rule))
        .unwrap_or_else(|error| panic!("the frame passes the gate: {error:?}"));
        assert_eq!(scale.map().kind(), DisplayMapKind::Translate);
        scale.scene().expect("the scale frame's scene")
    };
    let by_the_factor = gate(&by_factor(2000, "screen"));
    let by_the_height = gate(&by_height("screen"));
    let key = |scene: &Scene| scene.layout().expect("a translated scene's layout").key();
    assert_ne!(key(&by_the_factor), key(&by_the_height));

    let evaluator = evaluator_on(
        base,
        vec![template("mark", region(10, 20, 28, 20))],
        &Arc::new(Reads::default()),
    );
    for (scene, expected) in [
        (&by_the_factor, rect(10, 20, 68, 20)),
        (&by_the_height, rect(10, 20, 28, 20)),
        (&by_the_factor, rect(10, 20, 68, 20)),
    ] {
        assert_eq!(region_of(&placed_pack(&evaluator, scene), "mark"), expected);
    }
}

/// Every target a package may give an anchor, once with the member everywhere it may stand and once
/// with it nowhere: a template's search region with its colour check's own, a template whose colour
/// check takes its template's, a colour probe, a colour digest, a plain text area, a region a text is
/// located in and an NN region, beside the page's colour that names none.
fn every_target(anchors: bool) -> Vec<Value> {
    let word = |target: Value, anchor: &str| {
        if anchors {
            anchored(target, anchor)
        } else {
            target
        }
    };
    let mut checked = word(template("mark/top", region(560, 300, 160, 120)), "top");
    checked["color_check"] = json!({"region": region(600, 340, 20, 20), "expected": PROBE});
    if anchors {
        checked["color_check"]["display_anchor"] = json!("center");
    }
    let mut inherit = word(
        template("mark/inherit", region(900, 100, 40, 40)),
        "top_right",
    );
    inherit["color_check"] = json!({"region": region(950, 110, 20, 20), "expected": PROBE});
    let mut located = word(
        text("text/located", region(100, 560, 300, 100)),
        "bottom_left",
    );
    located["locate"] = json!({"normalize": "identity_v1", "blocks": "detect",
                               "line_merge": {"gap_factor": 0}});
    vec![
        colour(PAGE, region(0, 0, 4, 4), HOME),
        checked,
        inherit,
        word(
            colour("probe/left", region(100, 300, 20, 20), PROBE),
            "left",
        ),
        word(digest("shade/right", region(1100, 300, 40, 40)), "right"),
        word(text("text/bottom", region(600, 600, 80, 30)), "bottom"),
        located,
        word(kind("kind/centre", region(600, 300, 80, 80)), "center"),
    ]
}

/// The home page: its colour, and every other target optional.
fn detector() -> PageDetector {
    PageDetector::new(
        serde_json::from_value(json!({
            "schema_version": "0.6",
            "pages": [{"id": HOME_PAGE, "required": [PAGE],
                       "optional": ["mark/top", "mark/inherit", "probe/left", "shade/right",
                                    "text/bottom", "text/located", "kind/centre"]}]
        }))
        .expect("page set"),
    )
    .expect("page detector")
}

/// On the base's display (the identity), on 1920x1080 (a pure scale) and on 1334x750 (within a
/// pixel of the base's shape, each axis its own factor), none of which places a region, the home
/// page of the package that writes the member everywhere it may and of the one that writes it
/// nowhere: the same match, every target's evaluation byte for byte, the same evidence in device
/// pixels and the same regions read by the OCR provider.
#[test]
fn s4b_with_every_anchor_written_the_base_a_pure_scale_and_a_near_shape_read_byte_for_byte() {
    for size in [(1280, 720), (1920, 1080), (1334, 750)] {
        let frame = frame(size, &[((0, 0, 40, 40), HOME)]);
        let scale = Resolution {
            width: BASE.0,
            height: BASE.1,
        }
        .validate_frame(&frame, None)
        .unwrap_or_else(|error| panic!("{size:?} passes the gate: {error:?}"));
        assert_ne!(scale.map().kind(), DisplayMapKind::Translate, "{size:?}");
        let scene = scale.scene().expect("the scale frame's scene");
        let read = |anchors: bool| {
            let reads = Arc::new(Reads::default());
            let evaluator = evaluator(every_target(anchors), &reads);
            let evaluation = detector()
                .evaluate_page(&evaluator, &scene, HOME_PAGE)
                .unwrap_or_else(|error| panic!("{size:?}: {error:?}"));
            let placed = super::display_gate::placed_evaluator(&evaluator, &scene)
                .unwrap_or_else(|error| panic!("{size:?}: {error:?}"));
            let targets = scale
                .device_targets(
                    recognized_targets(&placed, &evaluation)
                        .unwrap_or_else(|error| panic!("{size:?}: {error:?}")),
                )
                .unwrap_or_else(|error| panic!("{size:?}: {error:?}"));
            let evaluations = evaluation
                .target_results
                .iter()
                .map(|result| {
                    serde_json::to_string(&result.evaluation).expect("the evaluation's JSON")
                })
                .collect::<Vec<_>>();
            (
                evaluation.matched,
                evaluations,
                serde_json::to_string(&targets).expect("the evidence's JSON"),
                reads.regions(),
            )
        };
        let (matched, evaluations, evidence, regions) = read(true);
        assert!(matched, "{size:?}");
        assert_eq!(evaluations.len(), 8, "{size:?}");
        assert_eq!(
            (matched, evaluations, evidence, regions),
            read(false),
            "{size:?}"
        );
    }
}
