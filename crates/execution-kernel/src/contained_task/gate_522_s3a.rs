// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S3a (`contracts/display-adapter.md` sections 3 and 4): through the kernel's frame
// gate, a template whose search box lies in the first third of the base, drawn by the game where
// the middle zone moves it, is recognised under a rule by `factor` and, as before, not under a rule
// by `height` that gives the same map.
//
// The frames are synthetic and neutral. A 120x60 base holds one template target, `mark`, a 12x12
// texture searched in (10, 20, 28, 20), both of whose corners lie in the first third across
// (3 · 38 < 120), at 0.9 under `ccoeff_normed`. The device frame, 320x120, shows a 160x60 scale
// frame of mid gray, each of its pixels a 2x2 block, which the gate's one resample brings back
// exactly. By the factor 2 (an instance's rule) and by height on the screen alike the scale frame
// is 160x60 and the anchor area all of it: a room of 40 across (the middle moves by 20, the end by
// 40) and none down. The mark's base place is (26, 24), inside its search box; the frame draws it
// at (26, 24) or, as the game moves it with the middle zone, at (46, 24), 8 pixels right of the
// search box's end as placed corner by corner. By the factor the search hint is (10, 20, 68, 20),
// the box grown by the room towards the end; by height it is (10, 20, 28, 20), as before.

use super::*;
use actingcommand_contract::{DisplayMapKind, DisplayScaleBy};
use actingcommand_device::CaptureBackendName;
use actingcommand_display_adapter::{Rect as MapRect, RegionClass};
use actingcommand_recognition_pack::{
    AssetResolver, RecognitionPackError, RecognitionPackResult, load_pack_from_json_str,
};
use serde_json::json;

const BASE: (u32, u32) = (120, 60);
const SCALE_FRAME: (u32, u32) = (160, 60);
/// The template's side.
const SIDE: u32 = 12;
const BACKGROUND: u8 = 128;
/// The template's search box in the base, as `x, y, width, height`.
const REGION: (i64, i64, i64, i64) = (10, 20, 28, 20);
/// Where the frame draws the mark: at its base place, or where the middle zone moves it.
const AT_BASE: (u32, u32) = (26, 24);
const AT_MIDDLE: (u32, u32) = (46, 24);

/// The template's texture: no two neighbours alike.
fn texture(x: u32, y: u32) -> u8 {
    (40 + (x * 53 + y * 97 + (x * y % 7) * 29 + ((x + 2 * y) % 5) * 41) % 176) as u8
}

/// The device frame: the scale frame, mid gray with the mark at `at`, drawn at twice its size.
fn frame_with_mark_at(at: (u32, u32)) -> Frame {
    let (width, height) = (SCALE_FRAME.0 * 2, SCALE_FRAME.1 * 2);
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x / 2, y / 2)))
        .flat_map(|(x, y)| {
            let inside = (at.0..at.0 + SIDE).contains(&x) && (at.1..at.1 + SIDE).contains(&y);
            let gray = if inside {
                texture(x - at.0, y - at.1)
            } else {
                BACKGROUND
            };
            [gray; 3]
        })
        .collect();
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a device frame")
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

/// The pack: the one template target `mark`.
fn evaluator() -> RecognitionEvaluator {
    let pack = load_pack_from_json_str(
        &json!({
            "schema_version": "0.7",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": BASE.0, "height": BASE.1},
            "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
            "targets": [
                {"type": "template", "id": "mark", "template_path": "mark.png",
                 "region": {"x": REGION.0, "y": REGION.1, "width": REGION.2, "height": REGION.3},
                 "threshold": 0.9}
            ]
        })
        .to_string(),
    )
    .expect("recognition pack");
    let png = super::unique_tests::encode_png(SIDE, SIDE, |x, y| [texture(x, y); 3]);
    RecognitionEvaluator::with_asset_resolver(pack, Arc::new(MarkAsset(png)))
        .expect("recognition evaluator")
}

/// The rule: by height on the screen, or an instance's rule by the factor 2 on the screen.
fn layout(by: DisplayScaleBy) -> StandardPackDisplayLayout {
    let mut layout: StandardPackDisplayLayout = serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": "neutral",
        "scale": {"by": "height", "area": "screen"},
        "anchor_area": "screen",
        "correction": {"radius_px": 16}
    }))
    .expect("display declaration");
    if by == DisplayScaleBy::Factor {
        layout.scale.by = DisplayScaleBy::Factor;
        layout.scale.factor_milli = Some(2000);
    }
    layout
}

/// The frame with the mark at `at` through the gate under the rule by `by`: the search hint its
/// map places and the mark's evaluation on its scale frame.
fn read(at: (u32, u32), by: DisplayScaleBy) -> (MapRect, TargetEvaluation) {
    let frame = frame_with_mark_at(at);
    let scale = Resolution {
        width: BASE.0,
        height: BASE.1,
    }
    .validate_frame(&frame, Some(&layout(by)))
    .unwrap_or_else(|error| panic!("{by:?} passes the gate: {error:?}"));
    assert_eq!(scale.map().kind(), DisplayMapKind::Translate, "{by:?}");
    let extent = scale.map().scale_frame_extent();
    assert_eq!((extent.width(), extent.height()), SCALE_FRAME, "{by:?}");
    let hint = scale
        .map()
        .map_region(
            MapRect::new(REGION.0, REGION.1, REGION.2, REGION.3),
            None,
            RegionClass::SearchHint,
        )
        .unwrap_or_else(|refused| panic!("{by:?}: {refused:?}"));
    let scene = scale.scene().expect("the scale frame's scene");
    let mark = evaluator()
        .evaluate_target(&scene, "mark")
        .unwrap_or_else(|error| panic!("{by:?}: {error:?}"));
    (hint, mark)
}

/// The mark drawn where the middle zone moves it, (46, 24): by the factor its search hint is
/// (10, 20, 68, 20) and it is recognised there, its match at (46, 24) of the scale frame; by height
/// its search hint is (10, 20, 28, 20), as before, and it is not recognised.
#[test]
fn s3a_a_mark_searched_in_the_first_third_and_drawn_at_the_middle_is_found_by_a_factor_only() {
    let (hint, mark) = read(AT_MIDDLE, DisplayScaleBy::Factor);
    assert_eq!(hint, MapRect::new(10, 20, 68, 20));
    assert!(mark.passed, "{mark:?}");
    let found = mark.template.as_ref().expect("the mark's match");
    assert_eq!((found.x, found.y), (46, 24), "{mark:?}");
    assert!(found.score > 0.99, "{mark:?}");

    let (hint, mark) = read(AT_MIDDLE, DisplayScaleBy::Height);
    assert_eq!(hint, MapRect::new(10, 20, 28, 20));
    assert!(!mark.passed, "{mark:?}");
}

/// The mark drawn at its base place, (26, 24): recognised there under either rule, the search hint
/// by the factor still holding the place its corners put it.
#[test]
fn s3a_a_mark_drawn_at_its_base_place_is_found_under_either_rule() {
    for by in [DisplayScaleBy::Factor, DisplayScaleBy::Height] {
        let (_, mark) = read(AT_BASE, by);
        assert!(mark.passed, "{by:?}: {mark:?}");
        let found = mark.template.as_ref().expect("the mark's match");
        assert_eq!((found.x, found.y), (26, 24), "{by:?}: {mark:?}");
    }
}
