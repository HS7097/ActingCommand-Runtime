// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4c (`contracts/display-adapter.md` sections 3, 4, 10 and 11;
// `contracts/resource-declarations.md`, "A box's display anchor"; `ledger` 17): the input that
// follows a recognition target that declares its anchor (`display_anchor`) takes that anchor. On a
// translation the box it follows (the target's own `click`, a box found of it, an offset from it)
// goes back to the base in the anchor's zones alone and leaves placed with it, strictly; the
// effect intent's sampling regions carry the anchor, so the host's exit, the task evidence and the
// Lab's press read one anchor. Under the identity, a pure scale and a display within a pixel of the
// base's shape nothing changes, byte for byte.
//
// The map is the one of the S4a and S4b gates: 2400x1080 for a 1280x720 base by the factor 1734
// (867/500) with its anchors on the safe area, insets of 30 left and right: the scale frame
// 1384x623, the anchor area (17, 0, 1350, 623), so an anchor moves a coordinate by 17 + 0, 35 or 70
// across and by 0, -49 or -97 down. A scale-frame coordinate `v` is the device pixel
// round_half_up(v * 867 / 500). Every device pixel below is worked out by hand, and each lies
// inside the inward device box of its box, so no point is moved to its box's nearest pixel.

use super::*;
use actingcommand_contract::{CaptureExtent, CaptureInsets, DisplayMapKind, DisplayScaleBy};
use actingcommand_display_adapter::{
    Anchor, DisplayMap, Rect as MapRect, RegionClass, sampled_input_boxes,
};
use serde_json::json;

const BASE: (u32, u32) = (1280, 720);
const WIDE: (u32, u32) = (2400, 1080);
/// The insets of the safe area the wide display declares, in device pixels.
const SAFE_AREA: CaptureInsets = CaptureInsets {
    left: 30,
    top: 0,
    right: 30,
    bottom: 0,
};

/// The instance's rule by the factor 1734, its anchors on the safe area.
fn by_factor() -> StandardPackDisplayLayout {
    let mut layout: StandardPackDisplayLayout = serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": "neutral",
        "scale": {"by": "height", "area": "screen"},
        "anchor_area": "safe_area",
        "correction": {"radius_px": 16}
    }))
    .expect("display rule");
    layout.scale.by = DisplayScaleBy::Factor;
    layout.scale.factor_milli = Some(1734);
    layout
}

/// The wide display's map, as a run's frame and a Lab request's frame take it.
fn wide_map() -> DisplayMap {
    let map = lab_display_map_under(BASE, WIDE, Some(&by_factor()), Some(SAFE_AREA))
        .unwrap_or_else(|error| panic!("the wide map: {error:?}"));
    assert_eq!(map.kind(), DisplayMapKind::Translate);
    let extent = map.scale_frame_extent();
    assert_eq!((extent.width(), extent.height()), (1384, 623));
    map
}

fn extent(size: (u32, u32)) -> Option<CaptureExtent> {
    CaptureExtent::new(size.0, size.1)
}

fn map_rect((x, y, width, height): (i64, i64, i64, i64)) -> MapRect {
    MapRect::new(x, y, width, height)
}

fn tap(x: i32, y: i32) -> InputAction {
    InputAction::Tap { x, y }
}

/// A template target `mark` whose match is `found` (scale-frame pixels).
fn found((x, y, width, height): (i32, i32, i32, i32)) -> TargetEvaluation {
    TargetEvaluation {
        id: "mark".to_owned(),
        kind: TargetKind::Template,
        passed: true,
        template: Some(actingcommand_recognition_pack::TemplateEvaluation {
            x,
            y,
            width,
            height,
            raw_score: 1.0,
            score: 1.0,
            threshold: 0.9,
            scale_milli: None,
            luma: None,
            allowance: None,
            smoothed: None,
        }),
        color: None,
        ocr: None,
        nn: None,
        color_digest: None,
        composite: None,
        sample_evaluations: Vec::new(),
        sampling: None,
        message: "matched".to_owned(),
        failure: None,
        value_test: None,
        uniqueness: None,
    }
}

/// The base input `click` draws for `target` on a frame under `map`, its target declaring
/// `anchor`, drawn uniformly with the seed 7.
fn drawn(
    click: serde_json::Value,
    map: &DisplayMap,
    target: &TargetEvaluation,
    anchor: Option<DisplayAnchor>,
) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskError> {
    let click: TaskClick = serde_json::from_value(click).expect("a click");
    click
        .draw_input_anchored::<std::convert::Infallible>(
            &Resolution {
                width: BASE.0,
                height: BASE.1,
            },
            Some(map),
            Some(target),
            anchor,
            PointDraw::uniform(Some(7)),
            &mut no_touch_choice,
        )
        .map_err(uniform_draw_error)
}

/// What the host's exit sends for `action` and its `sampling` under `map` on a frame of `frame`:
/// the boxes and the anchors its sampling regions carry, by the one reading the task evidence takes.
fn sent(
    map: &DisplayMap,
    action: &InputAction,
    sampling: Option<&InputSamplingEvidence>,
    frame: (u32, u32),
) -> InputAction {
    let (boxes, anchors) = sampled_input_boxes(sampling);
    map.send_input_anchored(action, &boxes, &anchors, extent(frame))
        .unwrap_or_else(|error| panic!("{action:?} is sent: {error:?}"))
}

/// `error` is `display_map_unresolved` with `problem` at stage `display_input_map`.
fn assert_unresolved(error: &ContainedTaskError, problem: &str) {
    assert_eq!(error.code().as_str(), "display_map_unresolved", "{error:?}");
    let outcome = error.outcome();
    assert_eq!(
        outcome.value("display_problem"),
        Some(&json!(problem)),
        "{error:?}"
    );
    assert_eq!(
        outcome.value("stage"),
        Some(&json!("display_input_map")),
        "{error:?}"
    );
}

/// A target's own `click`, the box the Lab's projection places on the scale frame and its press
/// brings back: the box centred on x 1254 under `top` lands at the device column 2265, the one on
/// x 512 under `right` at 1039 and the one on x 100 under `left` at 203 (2264.6, 1038.7 and 202.9),
/// its box coming back to itself and its tap to its centre. The same targets without the member
/// land where they land today, each box moved with the zones of its centre: (2325, 453),
/// (978, 626) and (203, 364).
#[test]
fn s4c_a_targets_own_click_lands_in_its_anchor_and_without_it_where_it_landed() {
    let map = wide_map();
    for (anchor, click, point, anchored, plain) in [
        (
            DisplayAnchor::Top,
            (1244, 300, 20, 20),
            (1254, 310),
            (2265, 538),
            (2325, 453),
        ),
        (
            DisplayAnchor::Right,
            (502, 400, 20, 20),
            (512, 410),
            (1039, 626),
            (978, 626),
        ),
        (
            DisplayAnchor::Left,
            (90, 200, 20, 20),
            (100, 210),
            (203, 279),
            (203, 364),
        ),
    ] {
        let click = map_rect(click);
        let projected = map
            .map_region(click, Some(Anchor::from(anchor)), RegionClass::Positional)
            .unwrap_or_else(|error| panic!("{anchor:?}: {error:?}"));
        let (base, (x, y)) = lab_found_box_on_base_anchored(&map, projected, Some(anchor))
            .unwrap_or_else(|error| panic!("{anchor:?}: {error:?}"));
        assert_eq!((base, (x, y)), (click, point), "{anchor:?}");
        let pressed = map
            .send_input_anchored(
                &tap(x, y),
                &[base],
                &[Some(Anchor::from(anchor))],
                extent(WIDE),
            )
            .unwrap_or_else(|error| panic!("{anchor:?}: {error:?}"));
        assert_eq!(pressed, tap(anchored.0, anchored.1), "{anchor:?}");

        let projected = map
            .map_region(click, None, RegionClass::Positional)
            .unwrap_or_else(|error| panic!("{anchor:?} without: {error:?}"));
        let (base, (x, y)) = lab_found_box_on_base(&map, projected)
            .unwrap_or_else(|error| panic!("{anchor:?} without: {error:?}"));
        assert_eq!((base, (x, y)), (click, point), "{anchor:?} without");
        let pressed = map
            .send_input(&tap(x, y), &[base], extent(WIDE))
            .unwrap_or_else(|error| panic!("{anchor:?} without: {error:?}"));
        assert_eq!(pressed, tap(plain.0, plain.1), "{anchor:?} without");
    }
}

/// A box found at (450, 100, 20, 20) of the scale frame, its centre 460 between the start's
/// stretch and the middle's: without the member a `target_center` click is `between_zones`, as
/// before; its target under `top` taps the base box's centre (408, 110), drawn as the one-pixel box
/// there whose region carries `top`, and the host sends it at (798, 191), the found centre (460,
/// 110) of the scale frame. A `target` click on the same box is drawn in the base box
/// (398, 100, 20, 20), its region carrying `top`, and lands inside the box as found.
#[test]
fn s4c_a_found_box_of_an_anchored_target_is_clicked_where_it_was_found() {
    let map = wide_map();
    let target = found((450, 100, 20, 20));
    let centre = json!({"kind": "target_center", "target_id": "mark"});
    let error = drawn(centre.clone(), &map, &target, None).expect_err("between two stretches");
    assert_unresolved(&error, "between_zones");

    let (action, sampling) = drawn(centre, &map, &target, Some(DisplayAnchor::Top))
        .unwrap_or_else(|error| panic!("the anchored centre: {error:?}"));
    assert_eq!(action, tap(408, 110));
    let sampling = sampling.expect("the centre's one-pixel region");
    let region = sampling.source_regions()[0];
    assert_eq!(
        (region.x(), region.y(), region.width(), region.height()),
        (408, 110, 1, 1)
    );
    assert_eq!(region.display_anchor(), Some(DisplayAnchor::Top));
    assert_eq!(sent(&map, &action, Some(&sampling), WIDE), tap(798, 191));

    let (action, sampling) = drawn(
        json!({"kind": "target", "target_id": "mark"}),
        &map,
        &target,
        Some(DisplayAnchor::Top),
    )
    .unwrap_or_else(|error| panic!("the anchored box: {error:?}"));
    let sampling = sampling.expect("the box's region");
    let region = sampling.source_regions()[0];
    assert_eq!(
        (region.x(), region.y(), region.width(), region.height()),
        (398, 100, 20, 20)
    );
    assert_eq!(region.display_anchor(), Some(DisplayAnchor::Top));
    // The box as found is 780.3 .. 815.0 across and 173.4 .. 208.1 down on the device.
    let InputAction::Tap { x, y } = sent(&map, &action, Some(&sampling), WIDE) else {
        panic!("a tap")
    };
    assert!((781..815).contains(&x), "{x}");
    assert!((174..208).contains(&y), "{y}");
}

/// Strictly placed: an `offset` click (0, 20, 20, 20) from a box found at (600, 600, 20, 20) under
/// `center` is (600, 620, 20, 20) of the scale frame, past its 623 rows, so it is
/// `display_map_unresolved` (`outside_frame`) at `display_input_map` before anything is drawn or
/// recorded, and nothing is sent. A target's own `click` (600, 650, 40, 30) under `center`, which
/// lands at 601 .. 631 down, is refused the same way, as the Lab's projection and press place it.
#[test]
fn s4c_an_anchored_box_that_does_not_fit_the_scale_frame_is_outside_frame_and_sends_nothing() {
    let map = wide_map();
    let error = drawn(
        json!({"kind": "offset", "target_id": "mark",
               "offset": {"x": 0, "y": 20, "width": 20, "height": 20}}),
        &map,
        &found((600, 600, 20, 20)),
        Some(DisplayAnchor::Center),
    )
    .expect_err("the offset box does not fit");
    assert_unresolved(&error, "outside_frame");

    let refused = map
        .map_input_box(map_rect((600, 650, 40, 30)), Some(Anchor::Center))
        .expect_err("the click does not fit");
    let error =
        ContainedTaskError::new(actingcommand_display_adapter::DisplayCode::MapUnresolved.code())
            .with_values(refused.outcome());
    assert_unresolved(&error, "outside_frame");
}

/// On the base's display, on 1920x1080 (a pure scale) and on 1334x750 (within a pixel of the
/// base's shape), a `target`, a `target_center` and an `offset` click of a target that declares
/// `top` draw, record and send byte for byte as the same clicks of a target that declares none:
/// the anchor moves nothing there and no region carries it.
#[test]
fn s4c_the_base_a_pure_scale_and_a_near_shape_take_no_anchor_byte_for_byte() {
    let target = found((450, 100, 20, 20));
    for size in [(1280, 720), (1920, 1080), (1334, 750)] {
        let map = lab_display_map(BASE, size).unwrap_or_else(|error| panic!("{size:?}: {error:?}"));
        assert_ne!(map.kind(), DisplayMapKind::Translate, "{size:?}");
        for click in [
            json!({"kind": "target", "target_id": "mark"}),
            json!({"kind": "target_center", "target_id": "mark"}),
            json!({"kind": "offset", "target_id": "mark",
                   "offset": {"x": 4, "y": 4, "width": 8, "height": 8}}),
        ] {
            let with = drawn(click.clone(), &map, &target, Some(DisplayAnchor::Top))
                .unwrap_or_else(|error| panic!("{size:?} {click}: {error:?}"));
            let without = drawn(click.clone(), &map, &target, None)
                .unwrap_or_else(|error| panic!("{size:?} {click}: {error:?}"));
            let record = |drawn: &(InputAction, Option<InputSamplingEvidence>)| {
                serde_json::to_string(&drawn.1).expect("the sampling's JSON")
            };
            assert_eq!(with, without, "{size:?} {click}");
            assert_eq!(record(&with), record(&without), "{size:?} {click}");
            assert!(
                !record(&with).contains("display_anchor"),
                "{size:?} {click}"
            );
            if !map.is_plain_identity() {
                assert_eq!(
                    sent(&map, &with.0, with.1.as_ref(), size),
                    sent(&map, &without.0, without.1.as_ref(), size),
                    "{size:?} {click}"
                );
            }
        }
    }
}

/// A sampling region with an anchor is written with `display_anchor` and read back the same; a
/// record written before it, whose regions name none, reads back with none and is written again
/// byte for byte.
#[test]
fn s4c_a_sampling_regions_anchor_round_trips_and_an_older_record_reads_without_one() {
    let region = InputSamplingRegion::new(408, 110, 1, 1)
        .expect("a region")
        .with_display_anchor(Some(DisplayAnchor::Top));
    let evidence = InputSamplingEvidence::new(7, vec![region]).expect("the evidence");
    let written = serde_json::to_string(&evidence).expect("the evidence's JSON");
    assert!(written.contains(r#""display_anchor":"top""#), "{written}");
    let read: InputSamplingEvidence = serde_json::from_str(&written).expect("read back");
    assert_eq!(read, evidence);
    assert_eq!(serde_json::to_string(&read).expect("again"), written);

    let older = r#"{"algorithm":"xorshift64_uniform_rect_v1","action_seed":7,"source_regions":[{"x":408,"y":110,"width":1,"height":1}]}"#;
    let read: InputSamplingEvidence = serde_json::from_str(older).expect("an older record");
    assert_eq!(read.source_regions()[0].display_anchor(), None);
    assert_eq!(serde_json::to_string(&read).expect("again"), older);
}
