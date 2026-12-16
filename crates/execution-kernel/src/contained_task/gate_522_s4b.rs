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
//
// Fix round 1 (the independent review of `3ce227b9` and the coordinator's ruling (a) on its item 1):
// with the anchors on the screen the anchor area is the scale frame itself, a room of 104 across,
// so a box kept to an edge lies one inset (30 device pixels) from where the safe area puts it and a
// box kept to the middle where it does. A page recognition reads no target its scene's placed copy
// leaves unread and judges a page by one only where the page's match depends on it; the page tests
// read a 2400x1080 frame by 1734 on the safe area that shows the page's colour and the probe under
// `top`, their unread probe (600, 650, 40, 30) under `center`. A run's entry recognition, a step
// plan's look for another page and an online observation judge alike.

use super::*;
use actingcommand_contract::page_projection::{FrameIdentity, FrameKind};
use actingcommand_contract::{
    CaptureInsets, DisplayMapKind, DisplayScaleBy, PageObservationStatus,
};
use actingcommand_device::CaptureBackendName;
use actingcommand_display_adapter::{DisplayMap, Point as MapPoint};
use actingcommand_recognition_pack::{
    AssetResolver, NnProviderLabel, NnProviderRequest, NnProviderResult, OcrProviderRequest,
    OcrProviderResult, OcrProviderTextBlock, PlacedEvaluator, RecognitionPack,
    RecognitionPackError, RecognitionPackResult, VisionProviderError, load_pack_from_json_str,
};
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use std::sync::Mutex;
use zip::{ZipWriter, write::FileOptions};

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
    // `Arc::clone` would take its type from the parameter, `Arc<dyn VisionProvider>`; the clone
    // of the reads' own `Arc` coerces to it.
    let provider: Arc<dyn VisionProvider> = reads.clone();
    RecognitionEvaluator::with_vision_provider(pack, Arc::new(MarkAsset(png)), provider)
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

/// Fix round 1 (the independent review's item 5): the same targets on the same 2400x1080 frame by
/// the factor 1734 with the anchors on the screen, whose anchor area is the scale frame itself,
/// (0, 0, 1384, 623): a room of 104 across, so a box kept to the end across moves by 104, one kept
/// to the start by nothing and one kept to the middle by 52, and down as on the safe area. Against
/// the safe area's anchor area, (17, 0, 1350, 623), a box kept to either edge across lies one inset
/// (30 device pixels, within one) further out: the text area under `right` at (616, 351) (the device
/// pixel 1068.1 by the formula) and the search region under `left` at (100, 151) (173.4); the probe
/// kept to the middle stays at (1306, 300) (2264.6), on the same device pixel.
#[test]
fn s4b_on_the_screen_a_box_kept_to_an_edge_moves_one_inset_and_one_kept_to_the_middle_does_not() {
    let frame = wide_frame();
    let gate = |anchor_area: &str, insets: Option<CaptureInsets>| {
        Resolution {
            width: BASE.0,
            height: BASE.1,
        }
        .validate_frame_with(&frame, Some(&by_factor(1734, anchor_area)), insets)
        .unwrap_or_else(|error| panic!("{anchor_area}: the frame passes the gate: {error:?}"))
    };
    let screen = gate("screen", None);
    let safe_area = gate("safe_area", Some(SAFE_AREA));
    let extent = screen.map().scale_frame_extent();
    assert_eq!((extent.width(), extent.height()), (1384, 623));
    let evaluator = evaluator(wide_targets(), &Arc::new(Reads::default()));
    let on_screen = placed_pack(&evaluator, &screen.scene().expect("the screen's scene"));
    let on_safe_area = placed_pack(
        &evaluator,
        &safe_area.scene().expect("the safe area's scene"),
    );
    for (id, expected) in [
        ("probe/top", rect(1306, 300, 20, 20)),
        ("text/right", rect(616, 351, 60, 30)),
        ("mark/left", rect(100, 151, 40, 40)),
        ("mark/inherit", rect(1004, 100, 40, 40)),
        ("field/left", rect(100, 451, 80, 30)),
        ("field/right", rect(1204, 451, 80, 30)),
    ] {
        assert_eq!(region_of(&on_screen, id), expected, "{id}");
    }
    assert_eq!(check_of(&on_screen, "mark/left"), rect(1304, 553, 60, 40));
    assert_eq!(check_of(&on_screen, "mark/inherit"), rect(804, 100, 20, 20));

    // The device pixel across of the target `id`'s placed box.
    let across = |map: &DisplayMap, pack: &RecognitionPack, id: &str| {
        let placed = region_of(pack, id);
        map.device_point(MapPoint::new(i64::from(placed.x), i64::from(placed.y)))
            .x
    };
    for (id, formula) in [
        ("probe/top", 22_646),
        ("text/right", 10_681),
        ("mark/left", 1_734),
    ] {
        let sent = across(screen.map(), &on_screen, id);
        assert!(
            (sent * 10 - formula).abs() <= 10,
            "{id}: the device pixel {sent} against {formula} tenths"
        );
    }
    for (id, inset) in [
        ("probe/top", 0),
        ("text/right", 30),
        ("field/right", 30),
        ("mark/left", -30),
        ("field/left", -30),
    ] {
        let moved =
            across(screen.map(), &on_screen, id) - across(safe_area.map(), &on_safe_area, id);
        assert!(
            (moved - inset).abs() <= 1,
            "{id}: moved {moved} device pixels against {inset}"
        );
    }
    assert_eq!(
        across(screen.map(), &on_screen, "probe/top"),
        across(safe_area.map(), &on_safe_area, "probe/top")
    );
}

const LOW: &str = "probe/low";
const LOW_TEXT: &str = "text/low";
const ABSENT: &str = "mark/absent";
const OTHER_PAGE: &str = "neutral/other";

/// What the page tests' device frame on 2400x1080 shows: the page's colour at its top left (the
/// scale frame's (0, 0) .. (55, 13), where the page's colour (0, 0, 4, 4), kept to the start, is
/// read at (17, 0)) and the probe's colour where the probe under `top` is read.
const SHOWN: [Painted; 2] = [((0, 0, 96, 24), HOME), ((2254, 509, 2310, 566), PROBE)];

/// The targets of the page tests: the page's colour, the probe under `top` the frame shows, a probe
/// without an anchor the frame does not show (read at (117, 20)), and targets under `center` that do
/// not fit the scale frame on 2400x1080 by 1734: the probe (600, 650, 40, 30), which lands at
/// 601 .. 631 down, and, when `located`, a text located in (600, 680, 80, 30), which lands wholly
/// below it.
fn page_targets(located: bool) -> Vec<Value> {
    let mut targets = vec![
        colour(PAGE, region(0, 0, 4, 4), HOME),
        anchored(colour("probe/top", region(1254, 300, 20, 20), PROBE), "top"),
        colour(ABSENT, region(100, 20, 20, 20), PROBE),
        anchored(colour(LOW, region(600, 650, 40, 30), PROBE), "center"),
    ];
    if located {
        let mut low = anchored(text(LOW_TEXT, region(600, 680, 80, 30)), "center");
        low["locate"] = json!({"normalize": "identity_v1", "blocks": "detect",
                               "line_merge": {"gap_factor": 0}});
        targets.push(low);
    }
    targets
}

/// The page tests' frame through the gate on 2400x1080 by the factor 1734 on the safe area (insets
/// of 30 left and right): its scale frame's scene.
fn page_scene() -> Scene {
    let frame = frame(WIDE, &SHOWN);
    let scale = Resolution {
        width: BASE.0,
        height: BASE.1,
    }
    .validate_frame_with(&frame, Some(&by_factor(1734, "safe_area")), Some(SAFE_AREA))
    .unwrap_or_else(|error| panic!("the frame passes the gate: {error:?}"));
    assert_eq!(scale.map().kind(), DisplayMapKind::Translate);
    scale.scene().expect("the scale frame's scene")
}

/// The page `id` whose rule (its `required`, `any_of`, `optional` and `forbidden`) is `rule`.
fn page(id: &str, mut rule: Value) -> Value {
    rule["id"] = json!(id);
    rule
}

/// The detector of the pages `definitions`.
fn page_set(definitions: Value) -> PageDetector {
    PageDetector::new(
        serde_json::from_value(json!({"schema_version": "0.6", "pages": definitions}))
            .expect("page set"),
    )
    .expect("page detector")
}

/// The detector of the home page alone, its rule `rule`.
fn one_page(rule: Value) -> PageDetector {
    page_set(json!([page(HOME_PAGE, rule)]))
}

/// Fix round 1 (the coordinator's ruling (a) on the independent review's item 1): a page
/// recognition reads no target the scene's placed copy leaves unread, and judges a page by one only
/// where the page's match depends on it. In `optional` it never does: the page matches by its
/// colour. In `required` and in an `any_of` group it does only while no other target ruled the page
/// out: beside a required probe the frame does not show the page does not match, and a group whose
/// other probe passed passes. In `forbidden` it does only where the page would match otherwise:
/// beside that probe it does not. Each such page has the match, the results and the message of the
/// same page without the target. Where the page depends on it (beside the page's colour, in
/// `required`, in a group whose other probe failed and in `forbidden`) the page is the target's
/// refusal, named with its place (`display_map_unresolved`, `outside_frame`, `display_region_map`,
/// its `target_id`). A located text that does not fit stays a lazy target, read neither in
/// `optional` nor on a page a required probe ruled out, so the provider is asked for nothing.
#[test]
fn s4b_a_page_depends_on_an_unplaced_target_only_where_its_match_does() {
    let scene = page_scene();
    let reads = Arc::new(Reads::default());
    let evaluator = evaluator(page_targets(true), &reads);
    let placed =
        super::display_gate::placed_evaluator(&evaluator, &scene).expect("the placed copy");
    for id in [LOW, LOW_TEXT] {
        let refused = placed
            .unplaced_refusal(id)
            .unwrap_or_else(|| panic!("{id} does not fit the scale frame"));
        assert_eq!(
            refused
                .outcome()
                .and_then(|outcome| outcome.value("target_id")),
            Some(&json!(id))
        );
    }
    assert!(placed.unplaced_refusal("probe/top").is_none());
    assert!(placed.evaluates_lazily(LOW_TEXT));
    let read = |rule: Value| one_page(rule).evaluate_page(&evaluator, &scene, HOME_PAGE);

    for (rule, without, matched) in [
        (
            json!({"required": [PAGE], "optional": ["probe/top", LOW, LOW_TEXT]}),
            json!({"required": [PAGE], "optional": ["probe/top"]}),
            true,
        ),
        (
            json!({"required": [ABSENT, LOW]}),
            json!({"required": [ABSENT]}),
            false,
        ),
        (
            json!({"required": [ABSENT], "optional": [LOW_TEXT]}),
            json!({"required": [ABSENT]}),
            false,
        ),
        (
            json!({"required": [PAGE], "any_of": [["probe/top", LOW]]}),
            json!({"required": [PAGE], "any_of": [["probe/top"]]}),
            true,
        ),
        (
            json!({"required": [ABSENT], "forbidden": [LOW]}),
            json!({"required": [ABSENT]}),
            false,
        ),
    ] {
        let page = read(rule.clone()).unwrap_or_else(|error| panic!("{rule}: {error:?}"));
        let alone = read(without).unwrap_or_else(|error| panic!("{rule} alone: {error:?}"));
        assert_eq!(page.matched, matched, "{rule}");
        assert_eq!(page.target_results, alone.target_results, "{rule}");
        assert_eq!(page.message, alone.message, "{rule}");
    }
    let ruled_out = read(json!({"required": [ABSENT], "any_of": [[LOW]]}))
        .unwrap_or_else(|error| panic!("a required probe rules the page out: {error:?}"));
    assert!(!ruled_out.matched);
    assert_eq!(
        ruled_out.message,
        format!("required target failed: {ABSENT}")
    );

    for (rule, role) in [
        (json!({"required": [PAGE, LOW]}), PageTargetRole::Required),
        (
            json!({"required": [PAGE], "any_of": [[ABSENT, LOW]]}),
            PageTargetRole::AnyOf,
        ),
        (
            json!({"required": [PAGE], "forbidden": [LOW]}),
            PageTargetRole::Forbidden,
        ),
    ] {
        let error = read(rule.clone()).expect_err("the page depends on the probe");
        let failed = error
            .unplaced_target()
            .unwrap_or_else(|| panic!("{rule}: {error:?}"));
        assert_eq!(
            (failed.target_id.as_str(), failed.role),
            (LOW, role),
            "{rule}"
        );
        let outcome = failed
            .cause
            .outcome()
            .expect("the display adapter's outcome");
        assert_eq!(outcome.code().as_str(), "display_map_unresolved", "{rule}");
        assert_eq!(
            outcome.value("display_problem"),
            Some(&json!("outside_frame")),
            "{rule}"
        );
        assert_eq!(
            outcome.value("stage"),
            Some(&json!("display_region_map")),
            "{rule}"
        );
        assert_eq!(outcome.value("target_id"), Some(&json!(LOW)), "{rule}");
    }
    assert!(reads.regions().is_empty(), "{:?}", reads.regions());
}

/// A device that shows the page tests' frame on 2400x1080 at every capture, under the rule by the
/// factor 1734 on the safe area with insets of 30 left and right, and takes every input.
struct WideDevice(StandardPackDisplayLayout);

impl ContainedTaskRuntime for WideDevice {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        Ok(frame(WIDE, &SHOWN).into())
    }

    fn input(
        &mut self,
        _action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn record(&mut self, _trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        Ok(())
    }

    fn display_layout(&self) -> Option<&StandardPackDisplayLayout> {
        Some(&self.0)
    }

    fn read_back_safe_insets(&self) -> Option<CaptureInsets> {
        Some(SAFE_AREA)
    }
}

fn wide_device() -> WideDevice {
    WideDevice(by_factor(1734, "safe_area"))
}

/// A navigable task of the page targets (no located text) whose pages are `definitions` and whose
/// required entry is `entry`.
fn page_task(definitions: Value, entry: &[&str]) -> PreparedContainedTask {
    let space = json!({"width": BASE.0, "height": BASE.1});
    let control: TaskControl = serde_json::from_value(json!({
        "schema_version": CONTROL_SCHEMA,
        "package_id": "neutral.anchor.task",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 5000
    }))
    .expect("task control");
    let program: TaskProgram = serde_json::from_value(json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "target_page": "other",
        "operations": [
            {"id": "open_other", "from": "home", "to": "other",
             "click": {"kind": "point", "x": 1, "y": 0},
             "unguarded_trusted_coordinate": true, "retryable": false}
        ]
    }))
    .expect("task program");
    let evaluator = evaluator(page_targets(false), &Arc::new(Reads::default()));
    let detector = page_set(definitions);
    detector.validate(&evaluator).expect("the pages' targets");
    PreparedContainedTask {
        control,
        program,
        evaluator,
        detector,
        entry_page: Some(RequiredEntryPages {
            pages: entry.iter().map(|id| (*id).to_owned()).collect(),
            phases: vec![0; entry.len()],
        }),
        scheduling_outcome: None,
        post_admission_ocr: None,
        post_admission_fields: None,
        entry_count: 1,
        task_count: 1,
    }
}

/// `error` is `display_map_unresolved` naming the probe that does not fit, with its place.
fn assert_unplaced_probe(error: &ContainedTaskError) {
    assert_eq!(error.code().as_str(), "display_map_unresolved", "{error:?}");
    let outcome = error.outcome();
    assert_eq!(
        outcome.value("display_problem"),
        Some(&json!("outside_frame")),
        "{error:?}"
    );
    assert_eq!(
        outcome.value("stage"),
        Some(&json!("display_region_map")),
        "{error:?}"
    );
    assert_eq!(outcome.value("target_id"), Some(&json!(LOW)), "{error:?}");
}

/// Fix round 1 (the coordinator's ruling (a), item 1): a run's entry recognition on the wide frame
/// judges as a page recognition does. Of one entry page, a home page that holds the unread probe in
/// `optional` is entered, and one that requires it beside its colour ends the check with the
/// probe's `display_map_unresolved`, its values kept, not with `contained_task_recognition_failed`.
/// Of an entry page set, another page that forbids the probe beside a probe the frame does not show
/// does not depend on it, and the home page is entered; a home page that forbids it beside its
/// colour ends the check so.
#[test]
fn s4b_the_entry_recognition_ends_display_map_unresolved_only_where_a_page_depends_on_it() {
    let home = |rule: Value| page(HOME_PAGE, rule);
    let other = |rule: Value| page(OTHER_PAGE, rule);
    let entered = |task: PreparedContainedTask| {
        task.recognize_required_entry(&mut wide_device())
            .unwrap_or_else(|error| panic!("the entry is recognised: {error:?}"))
    };
    let refused =
        |task: PreparedContainedTask| match task.recognize_required_entry(&mut wide_device()) {
            Err(ContainedTaskRunError::Task(error)) => assert_unplaced_probe(&error),
            other => panic!("expected display_map_unresolved, got {other:?}"),
        };

    let one = |rule: Value| page_task(json!([home(rule)]), &[HOME_PAGE]);
    assert_eq!(
        entered(one(json!({"required": [PAGE], "optional": [LOW]}))).as_deref(),
        Some(HOME_PAGE)
    );
    refused(one(json!({"required": [PAGE, LOW]})));

    let set = |home_rule: Value, other_rule: Value| {
        page_task(
            json!([home(home_rule), other(other_rule)]),
            &[HOME_PAGE, OTHER_PAGE],
        )
    };
    assert_eq!(
        entered(set(
            json!({"required": [PAGE]}),
            json!({"required": [ABSENT], "forbidden": [LOW]})
        ))
        .as_deref(),
        Some(HOME_PAGE)
    );
    refused(set(
        json!({"required": [PAGE], "forbidden": [LOW]}),
        json!({"required": [ABSENT]}),
    ));
}

/// Fix round 1 (the coordinator's ruling (a), item 1): a step plan's look for another page of the
/// package on the frame it would pin judges as a page recognition does. Another page that holds the
/// unread probe in a group beside a required probe the frame does not show is not shown (before,
/// the evaluation's error made it `check_failed`); one whose group's other probe passed is
/// `other_page_shown`; one whose group's other probe failed depends on it and is `check_failed`,
/// its evaluation the probe's `display_map_unresolved`.
#[test]
fn s4b_a_step_plans_other_page_depends_on_an_unplaced_target_only_where_its_match_does() {
    let scene = page_scene();
    let with_other = |rule: Value| {
        page_task(
            json!([
                page(HOME_PAGE, json!({"required": [PAGE]})),
                page(OTHER_PAGE, rule)
            ]),
            &[HOME_PAGE],
        )
    };
    for (rule, shown) in [
        (json!({"required": [ABSENT], "any_of": [[LOW]]}), None),
        (
            json!({"required": [PAGE], "any_of": [["probe/top", LOW]]}),
            Some(ConfirmationProblem::OtherPageShown),
        ),
        (
            json!({"required": [PAGE], "any_of": [[ABSENT, LOW]]}),
            Some(ConfirmationProblem::CheckFailed),
        ),
    ] {
        let task = with_other(rule.clone());
        assert_eq!(task.another_page_on(&[HOME_PAGE], &scene), shown, "{rule}");
    }
    let error = with_other(json!({"required": [PAGE], "any_of": [[ABSENT, LOW]]}))
        .matching_pages_on_scene(&scene, &[OTHER_PAGE])
        .expect_err("the other page depends on the probe");
    assert_unplaced_probe(&error);
}

/// The page tests' package for an online observation (the Lab's resource layout, no located text),
/// its one page the home page of `rule`.
fn observation_package(rule: Value) -> Vec<u8> {
    let json_bytes = |value: Value| serde_json::to_vec(&value).expect("JSON");
    let entries = [
        (
            "control.json",
            json_bytes(json!({"game": "neutral", "server": "test",
                              "package_id": "neutral.anchor", "entry_task_id": "task"})),
        ),
        (
            "resources/manifest.json",
            json_bytes(json!({"entry_task_id": "task"})),
        ),
        (
            "resources/operations/task/task.json",
            json_bytes(json!({"task_id": "task"})),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            json_bytes(json!({
                "schema_version": "0.7",
                "game": "neutral",
                "server": "test",
                "coordinate_space": {"width": BASE.0, "height": BASE.1},
                "defaults": {"color_max_distance": 4.0},
                "targets": page_targets(false)
            })),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json_bytes(json!({"schema_version": "0.6", "pages": [page(HOME_PAGE, rule)]})),
        ),
        (
            "resources/navigation/neutral.test.navigation.json",
            json_bytes(json!({"navigation": []})),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&bytes).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// Fix round 1 (the coordinator's ruling (a), item 1): an online observation of the wide frame
/// under the instance's rule (by 1734 on the safe area, insets of 30) judges as a page recognition
/// does. A home page that holds the unread probe in `optional` is recognised, and one that forbids
/// it beside a probe the frame does not show is no match, each a complete observation (before, the
/// page's evaluation error left both partial); one that forbids it beside its colour depends on it,
/// and the observation is partial, its page an error.
#[test]
fn s4b_an_online_observation_judges_a_page_by_an_unplaced_target_only_where_its_match_does() {
    let png = frame(WIDE, &SHOWN)
        .encode_png_fast()
        .expect("the frame's PNG");
    let observe = |rule: Value| {
        crate::PreparedPageObservation::load("node.a", &observation_package(rule), &[], None)
            .unwrap_or_else(|error| {
                panic!(
                    "the package is admitted for online observation: {error} ({})",
                    error.cause()
                )
            })
            .with_display_layout(Some(by_factor(1734, "safe_area")), Some(SAFE_AREA))
            .evaluate_frames(
                &[png.as_slice()],
                FrameIdentity {
                    kind: FrameKind::Rgb8,
                    sha256: "0".repeat(64),
                    width: WIDE.0,
                    height: WIDE.1,
                },
                crate::ObservationMode::Inspect,
            )
            .unwrap_or_else(|error| panic!("the observation: {error} ({})", error.cause()))
            .status
    };
    assert_eq!(
        observe(json!({"required": [PAGE], "optional": [LOW]})),
        PageObservationStatus::Recognized
    );
    assert_eq!(
        observe(json!({"required": [ABSENT], "forbidden": [LOW]})),
        PageObservationStatus::NoMatch
    );
    assert_eq!(
        observe(json!({"required": [PAGE], "forbidden": [LOW]})),
        PageObservationStatus::Partial
    );
}
