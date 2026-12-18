// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 S4a (`contracts/display-adapter.md` sections 3, 4 and 10): the adapter's
//! placements for a declared anchor, which no package can declare yet and no production caller
//! gives. A search hint with an anchor moves whole with it and keeps its size under a rule by
//! `factor` too, never grown, and is cut to the frame; a positional box with an anchor (an input
//! box among them) lies wholly inside the scale frame or is `outside_frame`, never cut; an input's
//! boxes and points may be given their anchors; and a found box or a `target_center` tap goes back
//! to the base in the given anchor's zones alone, so never `between_zones`. Every expected value is
//! worked out by hand from sections 2 to 5, never by the code under test; the sizes are neutral
//! examples.

use super::*;

fn extent(width: u32, height: u32) -> CaptureExtent {
    CaptureExtent::new(width, height).expect("a test extent has two positive sides")
}

fn rect(x: i64, y: i64, width: i64, height: i64) -> Rect {
    Rect::new(x, y, width, height)
}

/// A tap at the base point `(x, y)`.
fn tap(x: i64, y: i64) -> InputAction {
    InputAction::Tap {
        x: i32::try_from(x).expect("a base pixel"),
        y: i32::try_from(y).expect("a base pixel"),
    }
}

/// A tap as it leaves at the device pixel `point` of an uncropped, upright frame.
fn sent_at(point: Point) -> InputAction {
    InputAction::Tap {
        x: i32::try_from(point.x).expect("a device pixel"),
        y: i32::try_from(point.y).expect("a device pixel"),
    }
}

/// The 1280x720 base on 2400x1080 by the factor 1734 (867/500), insets of 30 on the left and the
/// right, the anchors on the safe area: the scale frame round(2400 · 500 / 867) = 1384 by
/// round(1080 · 500 / 867) = 623, the anchor area from round(30 · 500 / 867) = 17, 1384 − 34 =
/// 1350 wide and 623 high: a room of 70 across (the start moved by 17, the middle by 17 + 35, the
/// end by 17 + 70) and of −97 down (the middle moved by ⌊−97 / 2⌋ = −49, the end by −97).
fn factor_1734_on_the_safe_area() -> DisplayMap {
    let base = extent(1280, 720);
    let observation = DisplayObservation {
        frame: extent(2400, 1080),
        display: extent(2400, 1080),
        rotation: Some(CaptureRotation::R0),
        crop: None,
        insets: Some(CaptureInsets {
            left: 30,
            top: 0,
            right: 30,
            bottom: 0,
        }),
    };
    let rule = DisplayRule {
        scale_by: DisplayScaleBy::Factor,
        scale_area: DisplayArea::Screen,
        anchor_area: DisplayArea::SafeArea,
        factor: Some(Scale::from_milli(1734)),
    };
    let display = DisplayMap::build(base, observation, Some(rule))
        .unwrap_or_else(|error| panic!("1734 on 2400x1080: {error:?}"));
    assert_eq!(display.kind(), DisplayMapKind::Translate);
    assert_eq!((display.scale().num(), display.scale().den()), (867, 500));
    assert_eq!(display.scale_frame_extent(), extent(1384, 623));
    assert_eq!(display.anchor_area(), rect(17, 0, 1350, 623));
    display
}

/// Which axis a row of the first test measures.
#[derive(Clone, Copy, Debug)]
enum Along {
    Across,
    Down,
}

impl Along {
    fn of(self, point: Point) -> i64 {
        match self {
            Self::Across => point.x,
            Self::Down => point.y,
        }
    }
}

/// The four measured places on 2400x1080 by 1734 with the anchors on the safe area, within a
/// device pixel (`round_half_up(v · 867 / 500)`): the centred x 1254 under `top` lands at
/// 17 + 35 + 1254 = 1306 of the scale frame, the device pixel 2265 (2264.60); the x 512
/// against the right under `right` at 17 + 70 + 512 = 599, 1039 (1038.67); the x 100 against the
/// left under `left` at 17 + 100 = 117, 203 (202.88); the vertically centred y 200 under `center`
/// at 200 − 49 = 151, 262 (261.83). A tap at the point drawn in no box and given the anchor leaves
/// at that pixel, and a box from the point placed with the anchor covers it from within a pixel.
/// Without an anchor each point keeps its own zone, as before: 1341, 564, 117 and 200.
#[test]
fn s4a_the_four_measured_places_on_2400x1080_by_1734_land_within_a_device_pixel() {
    let display = factor_1734_on_the_safe_area();
    for (anchor, (x, y), along, scale, device, own) in [
        (Anchor::Top, (1254, 20), Along::Across, 1306, 2265, 1341),
        (Anchor::Right, (512, 360), Along::Across, 599, 1039, 564),
        (Anchor::Left, (100, 360), Along::Across, 117, 203, 117),
        (Anchor::Center, (640, 200), Along::Down, 151, 262, 200),
    ] {
        let base = Point::new(x, y);
        let placed = display
            .map_point(base, Some(anchor))
            .unwrap_or_else(|refused| panic!("{anchor:?} {base:?}: {refused:?}"));
        assert_eq!(along.of(placed), scale, "{anchor:?} {base:?}");
        let pixel = display.device_point(placed);
        assert!(
            along.of(pixel).abs_diff(device) <= 1,
            "{anchor:?} {base:?}: {pixel:?}, not within a pixel of {device}"
        );
        assert_eq!(
            display.device_input_anchored(
                &tap(x, y),
                &[],
                &[Some(anchor)],
                InputCoordinates::Display
            ),
            Ok(sent_at(pixel)),
            "{anchor:?} {base:?}"
        );
        let placed_box = display
            .map_region(rect(x, y, 10, 10), Some(anchor), RegionClass::Positional)
            .unwrap_or_else(|refused| panic!("{anchor:?} {base:?}: {refused:?}"));
        assert_eq!(
            along.of(Point::new(placed_box.x, placed_box.y)),
            scale,
            "{anchor:?} {base:?}"
        );
        let evidence = display.device_evidence_box(placed_box);
        assert!(
            along
                .of(Point::new(evidence.x, evidence.y))
                .abs_diff(device)
                <= 1,
            "{anchor:?} {base:?}: {evidence:?}, not within a pixel of {device}"
        );
        assert_eq!(
            display.map_point(base, None).map(|point| along.of(point)),
            Ok(own),
            "{anchor:?} {base:?} without an anchor"
        );
    }
}

/// Each of the nine anchors on the same map, the room negative down: the box (400, 300, 40, 40)
/// moves whole by 17 + 0, 35 or 70 across and by 0, −49 or −97 down and keeps its size, as a
/// search hint (not grown, under a rule by `factor`), as a positional box and as an input box; the
/// point (420, 320) moves with it, given the anchor alone or drawn in the box given the anchor, and
/// leaves at the device pixel of where it landed; the placed box goes back to the base box under
/// the same anchor. Without an anchor the same hint is grown by the room towards its side, (417,
/// 203, 110, 137), and the hint (77, 680, 49, 18) is (94, 583, 119, 40), where `bottom_left` keeps
/// it (94, 583, 49, 18).
#[test]
fn s4a_each_of_the_nine_anchors_moves_a_box_whole_and_a_hint_is_not_grown() {
    let display = factor_1734_on_the_safe_area();
    let region = rect(400, 300, 40, 40);
    for (anchor, across, down) in [
        (Anchor::TopLeft, 17, 0),
        (Anchor::Top, 52, 0),
        (Anchor::TopRight, 87, 0),
        (Anchor::Left, 17, -49),
        (Anchor::Center, 52, -49),
        (Anchor::Right, 87, -49),
        (Anchor::BottomLeft, 17, -97),
        (Anchor::Bottom, 52, -97),
        (Anchor::BottomRight, 87, -97),
    ] {
        let expected = rect(400 + across, 300 + down, 40, 40);
        for class in [RegionClass::SearchHint, RegionClass::Positional] {
            assert_eq!(
                display.map_region(region, Some(anchor), class),
                Ok(expected),
                "{anchor:?} {class:?}"
            );
        }
        assert_eq!(
            display.map_input_box(region, Some(anchor)),
            display.device_input_box(expected),
            "{anchor:?}"
        );
        let landed = Point::new(420 + across, 320 + down);
        assert_eq!(
            display.map_point(Point::new(420, 320), Some(anchor)),
            Ok(landed),
            "{anchor:?}"
        );
        let sent = Ok(sent_at(display.device_point(landed)));
        assert_eq!(
            display.device_input_anchored(
                &tap(420, 320),
                &[],
                &[Some(anchor)],
                InputCoordinates::Display
            ),
            sent,
            "{anchor:?} drawn in no box"
        );
        assert_eq!(
            display.device_input_anchored(
                &tap(420, 320),
                &[region],
                &[Some(anchor)],
                InputCoordinates::Display
            ),
            sent,
            "{anchor:?} drawn in the box"
        );
        assert_eq!(
            display.base_input_box_anchored(expected, Some(anchor)),
            Ok(region),
            "{anchor:?}"
        );
    }
    assert_eq!(
        display.map_region(region, None, RegionClass::SearchHint),
        Ok(rect(417, 203, 110, 137))
    );
    let hint = rect(77, 680, 49, 18);
    assert_eq!(
        display.map_region(hint, None, RegionClass::SearchHint),
        Ok(rect(94, 583, 119, 40))
    );
    assert_eq!(
        display.map_region(hint, Some(Anchor::BottomLeft), RegionClass::SearchHint),
        Ok(rect(94, 583, 49, 18))
    );
}

/// The strict placement, on the same map. (1200, 650, 60, 40) under `bottom_right` fits, at
/// (17 + 1200 + 70, 650 − 97) = (1287, 553, 60, 40) of the 1384x623 scale frame, as a positional
/// box, a search hint and an input box alike. (600, 650, 40, 30) under `center` lands at
/// 17 + 35 + 600 = 652 across and 601 .. 631 down, past the frame's 623: as a positional box and as
/// an input box it is `outside_frame` (at `display_region_map` and `display_input_map`), not cut,
/// and a tap drawn in it is sent nowhere; as a search hint it is cut to (652, 601, 40, 22), and
/// under the same anchor (600, 690, 40, 30), at 641 .. 671 wholly below the frame, is
/// `outside_frame`. (0, 100, 40, 600) without an anchor moves with its centre (the start across, the
/// middle down) to 17 and 51 .. 651 and is cut to (17, 51, 40, 572), as before; under `left`, the
/// same zones, it is `outside_frame`.
#[test]
fn s4a_a_positional_box_with_an_anchor_lies_wholly_in_the_frame_or_is_outside_frame() {
    let display = factor_1734_on_the_safe_area();
    let outside = |stage: DisplayLocation| DisplayMapUnresolved {
        problem: DisplayProblem::OutsideFrame,
        stage,
        frame: extent(2400, 1080),
        base: extent(1280, 720),
    };

    let fits = rect(1200, 650, 60, 40);
    let placed = rect(1287, 553, 60, 40);
    for class in [RegionClass::Positional, RegionClass::SearchHint] {
        assert_eq!(
            display.map_region(fits, Some(Anchor::BottomRight), class),
            Ok(placed),
            "{class:?}"
        );
    }
    assert_eq!(
        display.map_input_box(fits, Some(Anchor::BottomRight)),
        display.device_input_box(placed)
    );

    let leaves = rect(600, 650, 40, 30);
    assert_eq!(
        display.map_region(leaves, Some(Anchor::Center), RegionClass::Positional),
        Err(outside(DisplayLocation::RegionMap))
    );
    assert_eq!(
        display.map_input_box(leaves, Some(Anchor::Center)),
        Err(outside(DisplayLocation::InputMap))
    );
    assert_eq!(
        display.send_input_anchored(&tap(620, 660), &[leaves], &[Some(Anchor::Center)], None),
        Err(InputSendError::Unresolved(outside(
            DisplayLocation::InputMap
        )))
    );
    assert_eq!(
        display.map_region(leaves, Some(Anchor::Center), RegionClass::SearchHint),
        Ok(rect(652, 601, 40, 22))
    );
    assert_eq!(
        display.map_region(
            rect(600, 690, 40, 30),
            Some(Anchor::Center),
            RegionClass::SearchHint
        ),
        Err(outside(DisplayLocation::RegionMap))
    );

    let tall = rect(0, 100, 40, 600);
    assert_eq!(
        display.map_region(tall, None, RegionClass::Positional),
        Ok(rect(17, 51, 40, 572))
    );
    assert_eq!(
        display.map_region(tall, Some(Anchor::Left), RegionClass::Positional),
        Err(outside(DisplayLocation::RegionMap))
    );
}

/// A found box in today's room between two zones' stretches, on the same map: across, the start's
/// stretch holds the centres below 17 + 426 2/3 = 443 2/3 and the middle's those from
/// 17 + 35 + 426 2/3 = 478 2/3, so the box found at (450, 100, 20, 20), its centre 460, has no base
/// box and no part with one, and no point of it a base point: `between_zones`, with or without the
/// new entries given no anchor. Given `top` it goes back to (450 − 52, 100, 20, 20) = (398, 100, 20,
/// 20), which `top` places back on it, and its `target_center` tap to (460 − 52, 110) = (408, 110);
/// that tap drawn in the base box under `top` leaves at the device pixel of (460, 110), the found
/// box's centre. Given `left` it goes back to (450 − 17, 100 + 49, 20, 20) = (433, 149, 20, 20).
/// Under the identity a found box goes back to itself, anchor or none.
#[test]
fn s4a_a_found_box_between_two_stretches_goes_back_in_its_given_zones() {
    let display = factor_1734_on_the_safe_area();
    let found = rect(450, 100, 20, 20);
    let between = Err(DisplayMapUnresolved {
        problem: DisplayProblem::BetweenZones,
        stage: DisplayLocation::InputMap,
        frame: extent(2400, 1080),
        base: extent(1280, 720),
    });
    assert_eq!(display.base_input_box(found), between);
    assert_eq!(display.base_input_box_anchored(found, None), between);
    assert_eq!(display.base_point_in(found).err(), between.err());
    assert_eq!(
        display.base_point_in_anchored(found, None).err(),
        between.err()
    );

    let base = rect(398, 100, 20, 20);
    assert_eq!(
        display.base_input_box_anchored(found, Some(Anchor::Top)),
        Ok(base)
    );
    assert_eq!(
        display.map_region(base, Some(Anchor::Top), RegionClass::Positional),
        Ok(found)
    );
    assert_eq!(
        display.base_point_in_anchored(found, Some(Anchor::Top)),
        Ok(Point::new(408, 110))
    );
    assert_eq!(
        display.send_input_anchored(&tap(408, 110), &[base], &[Some(Anchor::Top)], None),
        Ok(sent_at(display.device_point(Point::new(460, 110))))
    );

    let left = rect(433, 149, 20, 20);
    assert_eq!(
        display.base_input_box_anchored(found, Some(Anchor::Left)),
        Ok(left)
    );
    assert_eq!(
        display.map_region(left, Some(Anchor::Left), RegionClass::Positional),
        Ok(found)
    );

    let identity = DisplayMap::build(
        extent(1280, 720),
        DisplayObservation {
            frame: extent(1280, 720),
            display: extent(1280, 720),
            rotation: Some(CaptureRotation::R0),
            crop: None,
            insets: None,
        },
        None,
    )
    .unwrap_or_else(|error| panic!("the identity: {error:?}"));
    assert_eq!(identity.kind(), DisplayMapKind::Identity);
    for anchor in [None, Some(Anchor::Top)] {
        assert_eq!(
            identity.base_input_box_anchored(found, anchor),
            Ok(found),
            "{anchor:?}"
        );
        assert_eq!(
            identity.base_point_in_anchored(found, anchor),
            Ok(Point::new(460, 110)),
            "{anchor:?}"
        );
    }
}
