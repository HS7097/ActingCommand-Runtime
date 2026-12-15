// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 S3a (`contracts/display-adapter.md` sections 3 and 4): under a rule by `factor` a
//! search hint without an anchor is, along each axis, the envelope of the region moved whole by the
//! start's zone, the middle's and the end's, whatever its corners' zones, cut to the frame: the
//! region grown by |room| towards the room's side. A mark whose box lies in one third of the base
//! may be moved by the game with another zone (a box in the first third that follows the middle on
//! a wider display); its search hint now reaches it. Under a rule by `height` or `width` a search
//! hint is placed as before, and under every rule positional boxes, input boxes and points are.
//! Every expected value is worked out by hand from sections 2 to 5 (`Axis`), never by the code
//! under test; the sizes are neutral examples.

use super::*;

/// The three zones, in order.
const ZONES: [Zone; 3] = [Zone::Start, Zone::Middle, Zone::End];

/// The two search hints of the first test, in base pixels of a 1280x720 base.
const HINTS: [Rect; 2] = [Rect::new(77, 680, 49, 18), Rect::new(1165, 667, 58, 23)];

/// A rule by `factor` of `milli` thousandths, its anchors on `anchor_area`.
fn by_factor(milli: u32, anchor_area: DisplayArea) -> DisplayRule {
    DisplayRule {
        scale_by: DisplayScaleBy::Factor,
        scale_area: DisplayArea::Screen,
        anchor_area,
        factor: Some(Scale::from_milli(milli)),
    }
}

/// A rule by `scale_by` measured on the screen, its anchors on `anchor_area`.
fn measured(scale_by: DisplayScaleBy, anchor_area: DisplayArea) -> DisplayRule {
    DisplayRule {
        scale_by,
        scale_area: DisplayArea::Screen,
        anchor_area,
        factor: None,
    }
}

fn extent(width: u32, height: u32) -> CaptureExtent {
    CaptureExtent::new(width, height).expect("a test extent has two positive sides")
}

/// A frame that is its own logical display, at rotation 0, uncropped, with `insets` read.
fn frame(width: u32, height: u32, insets: Option<(u32, u32, u32, u32)>) -> DisplayObservation {
    DisplayObservation {
        frame: extent(width, height),
        display: extent(width, height),
        rotation: Some(CaptureRotation::R0),
        crop: None,
        insets: insets.map(|(left, top, right, bottom)| CaptureInsets {
            left,
            top,
            right,
            bottom,
        }),
    }
}

fn plain(width: u32, height: u32) -> DisplayObservation {
    frame(width, height, None)
}

fn map(base: (u32, u32), observation: DisplayObservation, rule: DisplayRule) -> DisplayMap {
    DisplayMap::build(extent(base.0, base.1), observation, Some(rule))
        .unwrap_or_else(|error| panic!("{base:?} on {observation:?} under {rule:?}: {error:?}"))
}

fn rect(x: i64, y: i64, width: i64, height: i64) -> Rect {
    Rect::new(x, y, width, height)
}

/// The 1280x720 base on 2400x1080 by the factor 1734, insets of 30 on the left and the right, the
/// anchors on the safe area.
fn factor_1734_on_the_safe_area() -> DisplayMap {
    map(
        (1280, 720),
        frame(2400, 1080, Some((30, 0, 30, 0))),
        by_factor(1734, DisplayArea::SafeArea),
    )
}

/// The contract's hand rule along one axis of `side` base pixels, the anchor area starting at
/// `start`, its room `room` (section 3).
#[derive(Clone, Copy, Debug)]
struct Axis {
    start: i64,
    room: i64,
    side: i64,
}

impl Axis {
    fn of(start: i64, length: i64, side: u32) -> Self {
        let side = i64::from(side);
        Self {
            start,
            room: length - side,
            side,
        }
    }

    /// The zone of a base coordinate: `3v < side` the start, `3v > 2 · side` the end, else the
    /// middle.
    fn zone(self, value: i64) -> Zone {
        if 3 * value < self.side {
            Zone::Start
        } else if 3 * value > 2 * self.side {
            Zone::End
        } else {
            Zone::Middle
        }
    }

    /// How far `zone` moves a coordinate: nothing, half the room rounded down, all of it.
    fn moved(self, zone: Zone) -> i64 {
        match zone {
            Zone::Start => 0,
            Zone::Middle => self.room.div_euclid(2),
            Zone::End => self.room,
        }
    }

    /// The span `from .. to` moved whole by `zone`.
    fn landed(self, from: i64, to: i64, zone: Zone) -> (i64, i64) {
        let moved = self.moved(zone);
        (self.start + from + moved, self.start + to + moved)
    }

    /// Workflow #522 S3a: a search hint's span under a rule by `factor`, grown by |room| towards
    /// the room's side: the start's landing and the end's, and their envelope.
    fn grown(self, from: i64, to: i64) -> (i64, i64) {
        (
            self.start + from + self.room.min(0),
            self.start + to + self.room.max(0),
        )
    }

    /// A search hint's span under a rule by `height` or `width` (Workflow #522 S1, unchanged): the
    /// envelope of the span moved whole by the zone of each of its ends.
    fn by_corners(self, from: i64, to: i64) -> (i64, i64) {
        let (near, far) = (self.moved(self.zone(from)), self.moved(self.zone(to)));
        (
            self.start + from + near.min(far),
            self.start + to + near.max(far),
        )
    }
}

/// The two axes of `map` by hand.
fn by_hand(map: &DisplayMap) -> (Axis, Axis) {
    let anchors = map.anchor_area();
    (
        Axis::of(anchors.x, anchors.width, map.base().width()),
        Axis::of(anchors.y, anchors.height, map.base().height()),
    )
}

/// A span along each axis cut to the uncropped scale frame of `map`; no width or height left when
/// nothing of it lies in the frame.
fn cut(map: &DisplayMap, (left, right): (i64, i64), (top, bottom): (i64, i64)) -> Rect {
    let frame = map.full_frame();
    let (left, top) = (left.max(0), top.max(0));
    let (right, bottom) = (right.min(frame.width), bottom.min(frame.height));
    rect(left, top, right - left, bottom - top)
}

/// Whether `outer` holds every pixel of `inner`.
fn covers(outer: Rect, inner: Rect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

/// The coordinator's example: 2400x1080 by the factor 1734 (867/500), insets of 30 on the left and
/// the right, the anchors on the safe area. The scale frame is round(2400 · 500 / 867) = 1384 by
/// round(1080 · 500 / 867) = 623 (1384.08 and 622.84); the anchor area starts at round(30 · 500 /
/// 867) = 17 (17.30) and is 1384 − 34 = 1350 wide: a room of 70 across and of −97 down. The search
/// hint (77, 680, 49, 18) runs 17 + 77 = 94 .. 17 + 126 + 70 = 213 across and 680 − 97 = 583 .. 698
/// down, cut to 623: (94, 583, 119, 40). (1165, 667, 58, 23) runs 1182 .. 1240 + 70 = 1310 across
/// and 570 .. 690 down, cut to 623: (1182, 570, 128, 53). Before this slice both kept their size,
/// moved whole by their corners' zone (the start across and the end down for the first, the end
/// both ways for the second).
#[test]
fn s3a_by_the_factor_1734_on_2400x1080_a_search_hint_grows_by_the_room_along_each_axis() {
    let display = factor_1734_on_the_safe_area();
    assert_eq!(display.kind(), DisplayMapKind::Translate);
    assert_eq!((display.scale().num(), display.scale().den()), (867, 500));
    assert_eq!(display.scale_frame_extent(), extent(1384, 623));
    assert_eq!(display.anchor_area(), rect(17, 0, 1350, 623));
    let (across, down) = by_hand(&display);
    assert_eq!((across.room, down.room), (70, -97));
    for (region, expected) in HINTS
        .into_iter()
        .zip([rect(94, 583, 119, 40), rect(1182, 570, 128, 53)])
    {
        assert_eq!(
            cut(
                &display,
                across.grown(region.x, region.right()),
                down.grown(region.y, region.bottom())
            ),
            expected,
            "{region:?} by hand"
        );
        assert_eq!(
            display.map_region(region, None, RegionClass::SearchHint),
            Ok(expected),
            "{region:?}"
        );
    }
}

/// On a 12x6 base by the factor 2, rooms of at least 0 (30x14: 15x7, rooms 3 and 1; 40x16: 20x8,
/// rooms 8 and 2) and negative ones (20x10: 10x5, rooms −2 and −1; 16x8: 8x4, rooms −4 and −2):
/// every box of positive size inside the base is, as a search hint, the start's and the end's
/// landings' envelope along each axis cut to the frame, never refused, and it covers the box moved
/// whole by each of the three zones along each axis wherever that landing keeps a pixel in the
/// frame.
#[test]
fn s3a_on_a_12x6_base_by_a_factor_a_search_hint_covers_every_zones_landing() {
    for (size, rooms) in [
        ((30, 14), (3, 1)),
        ((40, 16), (8, 2)),
        ((20, 10), (-2, -1)),
        ((16, 8), (-4, -2)),
    ] {
        let display = map(
            (12, 6),
            plain(size.0, size.1),
            by_factor(2000, DisplayArea::Screen),
        );
        let (across, down) = by_hand(&display);
        assert_eq!((across.room, down.room), rooms, "{size:?}");
        for x in 0..12 {
            for width in 1..=12 - x {
                for y in 0..6 {
                    for height in 1..=6 - y {
                        let region = rect(x, y, width, height);
                        let hint = display
                            .map_region(region, None, RegionClass::SearchHint)
                            .unwrap_or_else(|refused| panic!("{size:?} {region:?}: {refused:?}"));
                        assert_eq!(
                            hint,
                            cut(
                                &display,
                                across.grown(x, x + width),
                                down.grown(y, y + height)
                            ),
                            "{size:?} {region:?}"
                        );
                        for zone_across in ZONES {
                            for zone_down in ZONES {
                                let landing = cut(
                                    &display,
                                    across.landed(x, x + width, zone_across),
                                    down.landed(y, y + height, zone_down),
                                );
                                if landing.width > 0 && landing.height > 0 {
                                    assert!(
                                        covers(hint, landing),
                                        "{size:?} {region:?}: {hint:?} {landing:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The same frame and hints as the first test under a rule by `height` and one by `width`, the
/// anchors on the safe area: placed as before, by their corners' zones. By height (3/2) the scale
/// frame is 1600x720 and the anchor area (20, 0, 1560, 720), a room of 280 across and none down:
/// (97, 680, 49, 18) by the start across, (1465, 667, 58, 23) by the end. By width (15/8) the scale
/// frame is 1280x576 and the anchor area (16, 0, 1248, 576), rooms of −32 and −144: (93, 536, 49,
/// 18) by the start across and the end down, (1149, 523, 58, 23) by the end both ways. And on a
/// 12x6 base every box of positive size is the envelope by its corners' zones, as before: by height
/// on 15x6 (room 3 across) and 10x6 (room −2 across), by width on 12x9 (room 3 down) and 16x6 (4/3,
/// 12x5: room −1 down).
#[test]
fn s3a_by_height_or_width_a_search_hint_is_placed_as_before() {
    for (rule, scale_frame, anchors, expected) in [
        (
            measured(DisplayScaleBy::Height, DisplayArea::SafeArea),
            (1600, 720),
            rect(20, 0, 1560, 720),
            [rect(97, 680, 49, 18), rect(1465, 667, 58, 23)],
        ),
        (
            measured(DisplayScaleBy::Width, DisplayArea::SafeArea),
            (1280, 576),
            rect(16, 0, 1248, 576),
            [rect(93, 536, 49, 18), rect(1149, 523, 58, 23)],
        ),
    ] {
        let display = map((1280, 720), frame(2400, 1080, Some((30, 0, 30, 0))), rule);
        assert_eq!(
            display.scale_frame_extent(),
            extent(scale_frame.0, scale_frame.1),
            "{rule:?}"
        );
        assert_eq!(display.anchor_area(), anchors, "{rule:?}");
        let (across, down) = by_hand(&display);
        for (region, expected) in HINTS.into_iter().zip(expected) {
            assert_eq!(
                cut(
                    &display,
                    across.by_corners(region.x, region.right()),
                    down.by_corners(region.y, region.bottom())
                ),
                expected,
                "{rule:?} {region:?} by hand"
            );
            assert_eq!(
                display.map_region(region, None, RegionClass::SearchHint),
                Ok(expected),
                "{rule:?} {region:?}"
            );
        }
    }

    for (size, scale_by, rooms) in [
        ((15, 6), DisplayScaleBy::Height, (3, 0)),
        ((10, 6), DisplayScaleBy::Height, (-2, 0)),
        ((12, 9), DisplayScaleBy::Width, (0, 3)),
        ((16, 6), DisplayScaleBy::Width, (0, -1)),
    ] {
        let display = map(
            (12, 6),
            plain(size.0, size.1),
            measured(scale_by, DisplayArea::Screen),
        );
        let (across, down) = by_hand(&display);
        assert_eq!((across.room, down.room), rooms, "{size:?}");
        for x in 0..12 {
            for width in 1..=12 - x {
                for y in 0..6 {
                    for height in 1..=6 - y {
                        let region = rect(x, y, width, height);
                        assert_eq!(
                            display.map_region(region, None, RegionClass::SearchHint),
                            Ok(cut(
                                &display,
                                across.by_corners(x, x + width),
                                down.by_corners(y, y + height)
                            )),
                            "{size:?} {region:?}"
                        );
                    }
                }
            }
        }
    }
}

/// Under the factor 1734 of the first test the positional placements are as before. A colour probe
/// moves whole with the zone of its centre and keeps its size: (77, 680, 49, 18), its centre in the
/// start across and the end down, to (94, 583, 49, 18); (1165, 667, 58, 23), in the end both ways,
/// to (17 + 1165 + 70, 667 − 97) = (1252, 570, 58, 23); (420, 300, 20, 20), across the first third
/// line, its centre in the middle both ways, to (17 + 420 + 35, 300 − 49) = (472, 251, 20, 20). A
/// `rect` click box is placed the same way, then rounded inward on the device. A fixed point moves
/// by its own zones: (100, 100) to (117, 100), (640, 360) to (692, 311), (1200, 700) to
/// (1287, 603).
#[test]
fn s3a_by_a_factor_positional_boxes_and_points_are_placed_as_before() {
    let display = factor_1734_on_the_safe_area();
    for (region, expected) in [
        (HINTS[0], rect(94, 583, 49, 18)),
        (HINTS[1], rect(1252, 570, 58, 23)),
        (rect(420, 300, 20, 20), rect(472, 251, 20, 20)),
    ] {
        assert_eq!(
            display.map_region(region, None, RegionClass::Positional),
            Ok(expected),
            "{region:?}"
        );
        assert_eq!(
            display.map_input_box(region, None),
            display.device_input_box(expected),
            "{region:?}"
        );
    }
    for ((x, y), (across, down)) in [
        ((100, 100), (117, 100)),
        ((640, 360), (692, 311)),
        ((1200, 700), (1287, 603)),
    ] {
        assert_eq!(
            display.map_point(Point::new(x, y), None),
            Ok(Point::new(across, down)),
            "({x}, {y})"
        );
    }
}

/// A search hint over the whole base is still the whole scale frame under a rule by `factor` with
/// the anchors on the screen: on 2400x1080 by 1734 it runs 0 .. 1280 + 104 across and −97 .. 720
/// down, cut to the 1384x623 frame; on the 12x6 base by the factor 2 on 30x14, 40x16, 20x10 and
/// 16x8 likewise. With the anchors on the safe area it is the anchor area, (17, 0, 1350, 623), as
/// before.
#[test]
fn s3a_a_search_hint_over_the_whole_base_is_still_the_whole_scale_frame() {
    let screen = map(
        (1280, 720),
        plain(2400, 1080),
        by_factor(1734, DisplayArea::Screen),
    );
    assert_eq!(screen.full_frame(), rect(0, 0, 1384, 623));
    assert_eq!(screen.anchor_area(), rect(0, 0, 1384, 623));
    assert_eq!(
        screen.map_region(rect(0, 0, 1280, 720), None, RegionClass::SearchHint),
        Ok(screen.full_frame())
    );
    for size in [(30, 14), (40, 16), (20, 10), (16, 8)] {
        let display = map(
            (12, 6),
            plain(size.0, size.1),
            by_factor(2000, DisplayArea::Screen),
        );
        assert_eq!(
            display.map_region(rect(0, 0, 12, 6), None, RegionClass::SearchHint),
            Ok(display.full_frame()),
            "{size:?}"
        );
    }
    assert_eq!(
        factor_1734_on_the_safe_area().map_region(
            rect(0, 0, 1280, 720),
            None,
            RegionClass::SearchHint
        ),
        Ok(rect(17, 0, 1350, 623))
    );
}
