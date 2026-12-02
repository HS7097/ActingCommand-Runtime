// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-2b-B (`contracts/display-adapter.md` sections 8 and 10): the input side under a
//! translation. The input side sends under the translations the kernel's frame gate admits (an
//! uncropped, upright frame whose anchor area holds the base); a point drawn in a box moves with
//! the zones the box moved with, so it lands where it was drawn in the box; a box or a point found
//! on the scale frame goes back to the one base box or point the map places there, and one in the
//! room between two zones' stretches is `between_zones`. Every expected value is worked out by hand
//! from sections 3 and 5; the sizes are neutral examples.

use super::*;

const BY_HEIGHT: DisplayRule = DisplayRule {
    scale_by: DisplayScaleBy::Height,
    scale_area: DisplayArea::Screen,
    anchor_area: DisplayArea::Screen,
};

fn extent(width: u32, height: u32) -> CaptureExtent {
    CaptureExtent::new(width, height).expect("a test extent has two positive sides")
}

/// A frame that is its own logical display, at rotation 0, uncropped, with no insets read.
fn plain(width: u32, height: u32) -> DisplayObservation {
    DisplayObservation {
        frame: extent(width, height),
        display: extent(width, height),
        rotation: Some(CaptureRotation::R0),
        crop: None,
        insets: None,
    }
}

/// The map of a 1280x720 package on a `width` x `height` frame under `rule`.
fn map(width: u32, height: u32, rule: Option<DisplayRule>) -> DisplayMap {
    DisplayMap::build(extent(1280, 720), plain(width, height), rule)
        .unwrap_or_else(|error| panic!("{width}x{height} under {rule:?}: {error:?}"))
}

fn rect(x: i64, y: i64, width: i64, height: i64) -> Rect {
    Rect::new(x, y, width, height)
}

fn sent(
    map: &DisplayMap,
    action: &InputAction,
    boxes: &[Rect],
) -> Result<InputAction, InputMapError> {
    map.device_input(action, boxes, InputCoordinates::Display)
}

/// The input side sends under 1560x720 and 1334x750 by height (anchor areas 1560x720 and
/// 1281x720), as under the identity; a translation whose anchor area is narrower than the base
/// (1440x1080 by height, 960x720) is still `translation_unsupported` at `display_input_map`.
#[test]
fn da2b_b_the_input_side_sends_under_a_translation_whose_anchors_hold_the_base() {
    let tap = InputAction::Tap { x: 640, y: 360 };
    for (width, height) in [(1560, 720), (1334, 750), (1280, 720)] {
        let display = map(width, height, Some(BY_HEIGHT));
        assert!(display.anchors_hold_the_base(), "{width}x{height}");
        assert_eq!(display.admit_input(&tap), Ok(()), "{width}x{height}");
    }
    let narrow = map(1440, 1080, Some(BY_HEIGHT));
    assert_eq!(narrow.kind(), DisplayMapKind::Translate);
    assert!(!narrow.anchors_hold_the_base());
    let refused = narrow.admit_input(&tap).expect_err("a narrow anchor area");
    assert_eq!(refused.problem, DisplayProblem::TranslationUnsupported);
    assert_eq!(refused.stage, DisplayLocation::InputMap);
}

/// A point drawn in a box moves with the box's zones. On 1560x720 by height (s = 1, room 280) the
/// box (420, 300, 40, 40), its centre 440 in the middle, moves by 140 to (560, 300); the point
/// (421, 310), in the start by itself, moves with it to (561, 310), inside the box as drawn (by its
/// own zone it stayed at 421, outside the placed box). On 2340x1080 (s = 3/2, the same scale space)
/// the same tap leaves at (842, 465) (561 · 3/2 = 841.5 up, 310 · 3/2) inside the box's device box
/// (840, 450, 60, 60), and a swipe from (101, 101) in (100, 100, 40, 40) to (1201, 601) in
/// (1180, 580, 40, 40), the end box in the last third moved by 280, leaves from (152, 152) to
/// (2222, 902). A tap drawn in no box keeps its own zone: (421, 310) leaves at (421, 310) on
/// 1560x720.
#[test]
fn da2b_b_a_point_drawn_in_a_box_moves_with_the_box() {
    let wide = map(1560, 720, Some(BY_HEIGHT));
    let tap = InputAction::Tap { x: 421, y: 310 };
    assert_eq!(
        sent(&wide, &tap, &[rect(420, 300, 40, 40)]),
        Ok(InputAction::Tap { x: 561, y: 310 })
    );
    assert_eq!(
        sent(&wide, &tap, &[]),
        Ok(InputAction::Tap { x: 421, y: 310 })
    );
    let scaled = map(2340, 1080, Some(BY_HEIGHT));
    assert_eq!(
        scaled.map_input_box(rect(420, 300, 40, 40), None),
        Ok(rect(840, 450, 60, 60))
    );
    assert_eq!(
        sent(&scaled, &tap, &[rect(420, 300, 40, 40)]),
        Ok(InputAction::Tap { x: 842, y: 465 })
    );
    let swipe = InputAction::Swipe {
        x1: 101,
        y1: 101,
        x2: 1201,
        y2: 601,
        duration_ms: 300,
    };
    assert_eq!(
        sent(
            &scaled,
            &swipe,
            &[rect(100, 100, 40, 40), rect(1180, 580, 40, 40)]
        ),
        Ok(InputAction::Swipe {
            x1: 152,
            y1: 152,
            x2: 2222,
            y2: 902,
            duration_ms: 300,
        })
    );
}

/// A box found on the scale frame goes back to the one base box the map places there: on 1560x720
/// by height the matches (760, 288), (1430, 288) and (400, 100) come from the base boxes
/// (620, 288), (1150, 288) and (400, 100) (moved by 140, 280 and 0), each mapped back onto itself;
/// on 1334x750 (scale frame 1281x720, room 1, the middle moved by 0 and the end by 1) the matches
/// (620, 288) and (1151, 288) from (620, 288) and (1150, 288). A point goes back by its own zone:
/// (784, 312) from (644, 312). A box or a point whose centre lies in the room between two zones'
/// stretches, (500, 0, 10, 10) with its centre at 505 and the point (500, 5), is `between_zones` at
/// `display_input_map`. Under the identity every box and point is itself.
#[test]
fn da2b_b_a_found_box_goes_back_to_the_one_base_box_placed_there() {
    let wide = map(1560, 720, Some(BY_HEIGHT));
    let near = map(1334, 750, Some(BY_HEIGHT));
    for (display, found, base) in [
        (&wide, rect(760, 288, 48, 48), rect(620, 288, 48, 48)),
        (&wide, rect(1430, 288, 48, 48), rect(1150, 288, 48, 48)),
        (&wide, rect(400, 100, 20, 20), rect(400, 100, 20, 20)),
        (&near, rect(620, 288, 48, 48), rect(620, 288, 48, 48)),
        (&near, rect(1151, 288, 48, 48), rect(1150, 288, 48, 48)),
    ] {
        assert_eq!(display.base_input_box(found), Ok(base), "{found:?}");
        assert_eq!(
            display.map_region(base, None, RegionClass::Positional),
            Ok(found),
            "{found:?}"
        );
    }
    assert_eq!(
        wide.base_point(Point::new(784, 312)),
        Ok(Point::new(644, 312))
    );
    assert_eq!(
        wide.map_point(Point::new(644, 312), None),
        Ok(Point::new(784, 312))
    );
    let between = [
        wide.base_input_box(rect(500, 0, 10, 10))
            .map(|_| ())
            .expect_err("a box between the zones"),
        wide.base_point(Point::new(500, 5))
            .map(|_| ())
            .expect_err("a point between the zones"),
    ];
    for refused in between {
        assert_eq!(refused.problem, DisplayProblem::BetweenZones);
        assert_eq!(refused.stage, DisplayLocation::InputMap);
        assert_eq!(refused.frame, extent(1560, 720));
        assert_eq!(refused.base, extent(1280, 720));
    }
    let identity = map(1280, 720, Some(BY_HEIGHT));
    assert_eq!(
        identity.base_input_box(rect(500, 0, 10, 10)),
        Ok(rect(500, 0, 10, 10))
    );
    assert_eq!(
        identity.base_point(Point::new(500, 5)),
        Ok(Point::new(500, 5))
    );
}
