// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4d (`contracts/display-adapter.md` section 10, "An operation's own anchor";
// `contracts/resource-declarations.md`, "A box's display anchor"; `package` 51): a click with boxes
// or a point of its own names the one anchor they all move with (`display_anchor`). On a
// translation each of its boxes (a point, and a long press without a box, as the one-pixel box at
// its point) is placed strictly with that anchor, and every sampling region of its input carries
// it, so the host's exit and the task evidence, which both read the effect intent by
// `sampled_input_boxes`, send and pair it in the anchor's zones. Under the identity, a pure scale and
// a display within a pixel of the base's shape nothing changes, byte for byte.
//
// The map is the one of the S4a, S4b and S4c gates: 2400x1080 for a 1280x720 base by the factor 1734
// (867/500) with its anchors on the safe area, insets of 30 left and right: the scale frame
// 1384x623, the anchor area (17, 0, 1350, 623), so an anchor moves a coordinate by 17 + 0, 35 or 70
// across and by 0, -49 or -97 down. A scale-frame coordinate `v` is the device pixel
// round_half_up(v * 867 / 500); a box one pixel wide (or tall) whose exact device range holds a
// whole pixel keeps that pixel, and a point that rounds outside it goes to it (DA-NEAREST). Each box
// below is one pixel wide along the axis a case reads, so the drawn coordinate there is the box's
// own. Every device pixel is worked out by hand, never by the code under test.

use super::*;
use actingcommand_contract::{CaptureExtent, CaptureInsets, DisplayMapKind, DisplayScaleBy};
use actingcommand_display_adapter::{DisplayMap, sampled_input_boxes};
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

fn resolution() -> Resolution {
    Resolution {
        width: BASE.0,
        height: BASE.1,
    }
}

/// The click `click` as the kernel reads it from a task file.
fn task_click(click: serde_json::Value) -> TaskClick {
    serde_json::from_value(click).expect("a click")
}

/// The base input the click `click` (no target) draws on a frame under `map`, drawn uniformly with
/// the seed 7.
fn drawn(
    click: serde_json::Value,
    map: &DisplayMap,
) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskError> {
    task_click(click)
        .draw_input_anchored::<std::convert::Infallible>(
            &resolution(),
            Some(map),
            None,
            None,
            PointDraw::uniform(Some(7)),
            &mut no_touch_choice,
        )
        .map_err(uniform_draw_error)
}

/// What the host's exit sends for `action` and its `sampling` under `map` on a frame of `frame`:
/// the boxes and the anchors its sampling regions carry, by the one reading the task evidence
/// takes (`sampled_input_boxes`).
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

/// `sampling`'s regions are `boxes`, each carrying `anchor`.
fn assert_regions(
    sampling: &InputSamplingEvidence,
    boxes: &[(i32, i32, i32, i32)],
    anchor: DisplayAnchor,
) {
    let regions = sampling
        .source_regions()
        .iter()
        .map(|region| {
            (
                (region.x(), region.y(), region.width(), region.height()),
                region.display_anchor(),
            )
        })
        .collect::<Vec<_>>();
    let expected = boxes
        .iter()
        .map(|rect| (*rect, Some(anchor)))
        .collect::<Vec<_>>();
    assert_eq!(regions, expected);
}

/// The JSON a sampling evidence is recorded as, `null` without one.
fn record(sampling: Option<&InputSamplingEvidence>) -> String {
    serde_json::to_string(&sampling).expect("the sampling's JSON")
}

/// `click` with `display_anchor` `word`.
fn with_anchor(mut click: serde_json::Value, word: &str) -> serde_json::Value {
    click["display_anchor"] = json!(word);
    click
}

/// An operation's own `rect`: in the box one pixel wide at x 1254 under `top` the point lands at the
/// device column 2265 (1306 · 1.734 = 2264.6), at x 512 under `right` at 1039 (599 · 1.734 =
/// 1038.7) and at x 100 under `left` at 203 (117 · 1.734 = 202.9); in the box one pixel tall at y 200
/// under `center` at the device row 262 (151 · 1.734 = 261.8). Each input's one sampling region is
/// its box, carrying the word. The same clicks without the member land where they land today, each
/// box moved with the zones of its centre: the first at 2326 (its centre in the last third, at 1341:
/// 2325.3 rounds to 2325, outside the box's one device column 2326, so it goes there), the second
/// at 978 (the middle, at 564), the third at 203 (the first third, at 117) and the fourth at the
/// row 347 (the first third down, at 200), and their regions carry no anchor.
#[test]
fn s4d_an_operations_own_rect_lands_in_its_anchor_and_without_it_where_it_landed() {
    let map = wide_map();
    for (word, (x, y, width, height), across, anchored, plain) in [
        ("top", (1254, 290, 1, 20), true, 2265, 2326),
        ("right", (512, 290, 1, 20), true, 1039, 978),
        ("left", (100, 290, 1, 20), true, 203, 203),
        ("center", (600, 200, 20, 1), false, 262, 347),
    ] {
        let read = |action: &InputAction| match action {
            InputAction::Tap { x: column, .. } if across => *column,
            InputAction::Tap { y: row, .. } => *row,
            other => panic!("{word}: a tap, got {other:?}"),
        };
        let anchor = DisplayAnchor::from_word(word).expect("an anchor word");
        let click = json!({"kind": "rect", "x": x, "y": y, "width": width, "height": height});

        let (action, sampling) = drawn(with_anchor(click.clone(), word), &map)
            .unwrap_or_else(|error| panic!("{word}: {error:?}"));
        assert_eq!(read(&action), if across { x } else { y }, "{word}");
        let sampling = sampling.unwrap_or_else(|| panic!("{word}: its box's region"));
        assert_regions(&sampling, &[(x, y, width, height)], anchor);
        assert_eq!(
            read(&sent(&map, &action, Some(&sampling), WIDE)),
            anchored,
            "{word}"
        );

        let (action, sampling) =
            drawn(click, &map).unwrap_or_else(|error| panic!("{word} without: {error:?}"));
        assert!(
            !record(sampling.as_ref()).contains("display_anchor"),
            "{word} without"
        );
        assert_eq!(
            read(&sent(&map, &action, sampling.as_ref(), WIDE)),
            plain,
            "{word} without"
        );
    }
}

/// A `point` under `top` is drawn as the one-pixel box at (1254, 310), its region carrying `top`,
/// and sent at (2265, 538) (310 down under `top` stays 310: 537.5); without the member it has no
/// region, as before, and goes by its own zones, the last third across and the middle down, to
/// (2325, 453) (1341 and 261: 2325.3 and 452.6). A long press without a box at (512, 410) under
/// `right` is held as the one-pixel box there and sent at (1039, 626) (599 and 361: 1038.7 and
/// 626.0); without it, by its own zones (the middle both ways), at (978, 626). A drag from the box one
/// pixel wide at x 100 to the one at x 1254 under `top` carries `top` on both its regions and moves
/// both ends by the middle's 52 across: x 152 and 1306, the device columns 264 and 2265 (263.6 and
/// 2264.6); without it each end moves with its own box's centre, to 203 and 2326, as an operation's
/// `rect` above.
#[test]
fn s4d_a_point_a_long_press_and_a_drag_carry_their_clicks_anchor_on_every_region() {
    let map = wide_map();

    let point = json!({"kind": "point", "x": 1254, "y": 310});
    let (action, sampling) = drawn(with_anchor(point.clone(), "top"), &map)
        .unwrap_or_else(|error| panic!("the point: {error:?}"));
    assert_eq!(action, InputAction::Tap { x: 1254, y: 310 });
    let sampling = sampling.expect("the point's one-pixel region");
    assert_regions(&sampling, &[(1254, 310, 1, 1)], DisplayAnchor::Top);
    assert_eq!(
        sent(&map, &action, Some(&sampling), WIDE),
        InputAction::Tap { x: 2265, y: 538 }
    );
    let (action, sampling) =
        drawn(point, &map).unwrap_or_else(|error| panic!("the plain point: {error:?}"));
    assert_eq!(
        (action.clone(), sampling),
        (InputAction::Tap { x: 1254, y: 310 }, None)
    );
    assert_eq!(
        sent(&map, &action, None, WIDE),
        InputAction::Tap { x: 2325, y: 453 }
    );

    let long_press = json!({"kind": "long_press", "x": 512, "y": 410, "duration_ms": 600});
    let (action, sampling) = drawn(with_anchor(long_press.clone(), "right"), &map)
        .unwrap_or_else(|error| panic!("the long press: {error:?}"));
    assert_eq!(
        action,
        InputAction::LongTap {
            x: 512,
            y: 410,
            duration_ms: 600
        }
    );
    let sampling = sampling.expect("the long press's one-pixel region");
    assert_regions(&sampling, &[(512, 410, 1, 1)], DisplayAnchor::Right);
    assert_eq!(
        sent(&map, &action, Some(&sampling), WIDE),
        InputAction::LongTap {
            x: 1039,
            y: 626,
            duration_ms: 600
        }
    );
    let (action, sampling) =
        drawn(long_press, &map).unwrap_or_else(|error| panic!("the plain long press: {error:?}"));
    assert_eq!(sampling, None);
    assert_eq!(
        sent(&map, &action, None, WIDE),
        InputAction::LongTap {
            x: 978,
            y: 626,
            duration_ms: 600
        }
    );

    let drag = json!({"kind": "drag",
                      "from_rect": {"x": 100, "y": 200, "width": 1, "height": 20},
                      "to_rect": {"x": 1254, "y": 300, "width": 1, "height": 20},
                      "duration_ms": 300});
    let across = |action: &InputAction| match action {
        InputAction::Swipe { x1, x2, .. } => (*x1, *x2),
        other => panic!("a swipe, got {other:?}"),
    };
    let (action, sampling) = drawn(with_anchor(drag.clone(), "top"), &map)
        .unwrap_or_else(|error| panic!("the drag: {error:?}"));
    assert_eq!(across(&action), (100, 1254));
    let sampling = sampling.expect("the drag's regions");
    assert_regions(
        &sampling,
        &[(100, 200, 1, 20), (1254, 300, 1, 20)],
        DisplayAnchor::Top,
    );
    assert_eq!(
        across(&sent(&map, &action, Some(&sampling), WIDE)),
        (264, 2265)
    );
    let (action, sampling) =
        drawn(drag, &map).unwrap_or_else(|error| panic!("the plain drag: {error:?}"));
    assert!(!record(sampling.as_ref()).contains("display_anchor"));
    assert_eq!(
        across(&sent(&map, &action, sampling.as_ref(), WIDE)),
        (203, 2326)
    );
}

/// Strictly placed: the operation `open`'s `rect` (600, 650, 40, 30) under `center` is
/// (652, 601, 40, 30) of the scale frame, past its 623 rows, so the draw is refused
/// `display_map_unresolved` (`outside_frame`) at `display_input_map`, naming the operation
/// (`pack_operation_id` `open`), and gives no input to record or send; the same box without the
/// member is placed with the zones of its centre (the last third down, 553 .. 583) and drawn. That a
/// run ending there sends nothing and runs no later step the host's gate of this slice shows through
/// the real entries.
#[test]
fn s4d_an_own_anchored_box_past_the_scale_frame_is_refused_naming_its_operation() {
    let map = wide_map();
    let plain = json!({"kind": "rect", "x": 600, "y": 650, "width": 40, "height": 30});
    let click = task_click(with_anchor(plain.clone(), "center"));
    let error = click
        .draw_input_anchored::<std::convert::Infallible>(
            &resolution(),
            Some(&map),
            None,
            None,
            PointDraw::uniform(Some(7)),
            &mut no_touch_choice,
        )
        .map_err(|error| own_anchor_refusal(error, &click, "open"))
        .map_err(uniform_draw_error)
        .expect_err("the box does not fit");
    assert_eq!(error.code().as_str(), "display_map_unresolved", "{error:?}");
    let outcome = error.outcome();
    assert_eq!(
        outcome.value("display_problem"),
        Some(&json!("outside_frame")),
        "{error:?}"
    );
    assert_eq!(
        outcome.value("stage"),
        Some(&json!("display_input_map")),
        "{error:?}"
    );
    assert_eq!(
        outcome.value("pack_operation_id"),
        Some(&json!("open")),
        "{error:?}"
    );
    drawn(plain, &map).unwrap_or_else(|error| panic!("the box without the member: {error:?}"));
}

/// On the base's display, on 1920x1080 (a pure scale) and on 1334x750 (within a pixel of the base's
/// shape), a `point`, a `rect`, a long press with and without its box, a drag and a vertical-brake
/// drag that declare `top` draw, record and send byte for byte as the same clicks that declare none:
/// the anchor moves nothing there and no region carries it.
#[test]
fn s4d_the_base_a_pure_scale_and_a_near_shape_take_no_own_anchor_byte_for_byte() {
    let clicks = [
        json!({"kind": "point", "x": 1254, "y": 310}),
        json!({"kind": "rect", "x": 600, "y": 300, "width": 40, "height": 30}),
        json!({"kind": "long_press", "x": 512, "y": 410, "duration_ms": 600}),
        json!({"kind": "long_press", "x": 500, "y": 400, "width": 24, "height": 20,
               "duration_ms": 600}),
        json!({"kind": "drag",
               "from_rect": {"x": 100, "y": 200, "width": 20, "height": 20},
               "to_rect": {"x": 1180, "y": 500, "width": 20, "height": 20},
               "duration_ms": 300}),
        json!({"kind": "single_touch_drag_with_vertical_brake_v1",
               "from_rect": {"x": 1000, "y": 500, "width": 40, "height": 40},
               "corner_rect": {"x": 200, "y": 500, "width": 40, "height": 40},
               "horizontal_duration_ms": SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS,
               "corner_hold_ms": SEGMENTED_SWIPE_CORNER_HOLD_MS,
               "brake_distance_px": SEGMENTED_SWIPE_BRAKE_DISTANCE_PX,
               "brake_duration_ms": SEGMENTED_SWIPE_BRAKE_DURATION_MS}),
    ];
    for size in [(1280, 720), (1920, 1080), (1334, 750)] {
        let map = lab_display_map(BASE, size).unwrap_or_else(|error| panic!("{size:?}: {error:?}"));
        assert_ne!(map.kind(), DisplayMapKind::Translate, "{size:?}");
        for click in &clicks {
            let with = drawn(with_anchor(click.clone(), "top"), &map)
                .unwrap_or_else(|error| panic!("{size:?} {click}: {error:?}"));
            let without = drawn(click.clone(), &map)
                .unwrap_or_else(|error| panic!("{size:?} {click}: {error:?}"));
            assert_eq!(with, without, "{size:?} {click}");
            assert_eq!(
                record(with.1.as_ref()),
                record(without.1.as_ref()),
                "{size:?} {click}"
            );
            assert!(
                !record(with.1.as_ref()).contains("display_anchor"),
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

/// Admission: a click that follows a found box (`target`, `target_center`, `offset`) and a path drag
/// take no anchor of their own (`contained_task_operation_invalid`), where the same clicks without
/// the member are admitted; a `rect` and a drag with a vertical brake take it.
#[test]
fn s4d_admission_refuses_an_own_anchor_where_no_record_or_rule_takes_it() {
    let guard: OperationGuard = serde_json::from_value(json!({
        "page_id": "home", "target_id": "mark",
        "expected_rect": {"x": 0, "y": 0, "width": 1280, "height": 720},
        "verify_template": "mark"
    }))
    .expect("a guard");
    let refused = [
        json!({"kind": "target", "target_id": "mark"}),
        json!({"kind": "target_center", "target_id": "mark"}),
        json!({"kind": "offset", "target_id": "mark",
               "offset": {"x": 0, "y": 20, "width": 20, "height": 20}}),
        json!({"kind": "single_touch_path_drag_v1",
               "box_rect": {"x": 100, "y": 100, "width": 200, "height": 200},
               "turns": 2, "min_segment_px": 10, "duration_ms": 900, "corner_hold_ms": 0}),
    ];
    for click in refused {
        task_click(click.clone())
            .validate(&resolution(), Some(&guard), "0.9")
            .unwrap_or_else(|error| panic!("{click} without the member: {error:?}"));
        let error = task_click(with_anchor(click.clone(), "top"))
            .validate(&resolution(), Some(&guard), "0.9")
            .expect_err("no anchor of its own");
        assert_eq!(
            error.code().as_str(),
            ExecutionKernelCode::ContainedTaskOperationInvalid.as_str(),
            "{click}"
        );
    }
    for click in [
        json!({"kind": "rect", "x": 600, "y": 300, "width": 40, "height": 30}),
        json!({"kind": "single_touch_drag_with_vertical_brake_v1",
               "from_rect": {"x": 1000, "y": 500, "width": 40, "height": 40},
               "corner_rect": {"x": 200, "y": 500, "width": 40, "height": 40},
               "horizontal_duration_ms": SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS,
               "corner_hold_ms": SEGMENTED_SWIPE_CORNER_HOLD_MS,
               "brake_distance_px": SEGMENTED_SWIPE_BRAKE_DISTANCE_PX,
               "brake_duration_ms": SEGMENTED_SWIPE_BRAKE_DURATION_MS}),
    ] {
        task_click(with_anchor(click.clone(), "bottom"))
            .validate(&resolution(), None, "0.9")
            .unwrap_or_else(|error| panic!("{click}: {error:?}"));
    }
}
