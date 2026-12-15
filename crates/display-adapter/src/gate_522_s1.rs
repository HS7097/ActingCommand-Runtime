// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 S1 (the coordinator's ruling of 12-14, items 1 to 6 and 9;
//! `contracts/display-adapter.md` sections 2.3, 3, 4, 8 and 10): a rule that gives its factor, a
//! negative room, a search hint's envelope.
//!
//! A rule by `factor` takes its factor as it is, in thousandths reduced (1735: 347/200), and reads
//! no scale area. On 2400x1080 it gives a 1383x622 scale frame for a 1280x720 base: a room of 103
//! across and of -98 down. A translation with a negative room maps and sends. A search hint is,
//! along each axis, the envelope of the region moved whole by each corner's zone: corner by corner
//! under a room of at least 0, and under a negative room never smaller than the region, covering
//! both of its landings. A positional box keeps its size and moves with its centre, cut at the
//! frame. A box found where the stretches overlap goes back to the first base box, by start,
//! middle, end, and an input drawn in it lands where the box was found. Every expected value is
//! worked out by hand from sections 2 to 5 (`by_hand`), never by the code under test; the sizes
//! are neutral examples. Workflow #522 S3a: under a rule by `factor` a search hint is grown by
//! |room| towards the room's side along each axis (`gate_522_s3a`); the search hints by `factor`
//! below expect that, each change marked where it is.

use super::*;

const BY_HEIGHT: DisplayRule = DisplayRule {
    scale_by: DisplayScaleBy::Height,
    scale_area: DisplayArea::Screen,
    anchor_area: DisplayArea::Screen,
    factor: None,
};

const BY_WIDTH: DisplayRule = DisplayRule {
    scale_by: DisplayScaleBy::Width,
    scale_area: DisplayArea::Screen,
    anchor_area: DisplayArea::Screen,
    factor: None,
};

/// A rule by `factor` of `milli` thousandths, its anchors on `anchor_area`. Its scale area is not
/// read: the safe area here, which a frame without insets could not give.
fn by_factor(milli: u32, anchor_area: DisplayArea) -> DisplayRule {
    DisplayRule {
        scale_by: DisplayScaleBy::Factor,
        scale_area: DisplayArea::SafeArea,
        anchor_area,
        factor: Some(Scale::from_milli(milli)),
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

fn map(base: (u32, u32), observation: DisplayObservation, rule: Option<DisplayRule>) -> DisplayMap {
    DisplayMap::build(extent(base.0, base.1), observation, rule)
        .unwrap_or_else(|error| panic!("{base:?} on {observation:?} under {rule:?}: {error:?}"))
}

fn rect(x: i64, y: i64, width: i64, height: i64) -> Rect {
    Rect::new(x, y, width, height)
}

/// The 1280x720 base on 2400x1080 by the factor 1735, its anchors on the screen.
fn factor_1735() -> DisplayMap {
    map(
        (1280, 720),
        plain(2400, 1080),
        Some(by_factor(1735, DisplayArea::Screen)),
    )
}

/// The contract's hand rule along one axis of `side` base pixels, the anchor area starting at
/// `start` with `length` pixels: the room `length − side` and the move of a coordinate's zone
/// (section 3: nothing for `3v < side`, all of the room for `3v > 2 · side`, half of it rounded
/// down otherwise).
#[derive(Clone, Copy)]
struct ByHand {
    start: i64,
    room: i64,
    side: i64,
}

impl ByHand {
    fn of(start: i64, length: i64, side: u32) -> Self {
        let side = i64::from(side);
        Self {
            start,
            room: length - side,
            side,
        }
    }

    fn shift(self, value: i64) -> i64 {
        if 3 * value < self.side {
            0
        } else if 3 * value > 2 * self.side {
            self.room
        } else {
            self.room.div_euclid(2)
        }
    }

    /// The span `from .. to` placed corner by corner, each end by its own zone.
    fn corners(self, from: i64, to: i64) -> (i64, i64) {
        (
            self.start + from + self.shift(from),
            self.start + to + self.shift(to),
        )
    }

    /// The span `from .. to` moved whole by the zone of each end, and the envelope of the two.
    fn envelope(self, from: i64, to: i64) -> (i64, i64) {
        let (near, far) = (self.shift(from), self.shift(to));
        (
            self.start + from + near.min(far),
            self.start + to + near.max(far),
        )
    }

    /// Workflow #522 S3a: a search hint's span `from .. to` under a rule by `factor`, moved whole by
    /// the start (nothing) and by the end (all of the room), and the envelope of the two: grown by
    /// |room| towards the room's side.
    fn grown(self, from: i64, to: i64) -> (i64, i64) {
        (
            self.start + from + self.room.min(0),
            self.start + to + self.room.max(0),
        )
    }
}

/// The two axes of `map` by hand.
fn by_hand(map: &DisplayMap) -> (ByHand, ByHand) {
    let anchors = map.anchor_area();
    (
        ByHand::of(anchors.x, anchors.width, map.base().width()),
        ByHand::of(anchors.y, anchors.height, map.base().height()),
    )
}

/// A span along each axis cut to the uncropped scale frame of `map`.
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

/// Items 1, 2 and 9: the factor 1735 is 347/200, taken as it is on both axes. On 2400x1080 the
/// scale space is round(2400 · 200 / 347) = 1383 by round(1080 · 200 / 347) = 622 (1383.29 and
/// 622.48), the anchor area all of it, so the room is 103 across and -98 down: the middle moves by
/// 51 and -49, the end by 103 and -98. No scale area is read (the rule's own names the safe area,
/// which this frame without insets could not give). The record names `factor`, 347/200 and no scale
/// area. A rule by `factor` that gives none has nothing to scale by (`collapsed`), a factor below
/// 1 is `scale_below_base`, and 1500 on 1920x1080 is the pure scale 3/2.
#[test]
fn s1_a_factor_of_1735_on_2400x1080_gives_a_1383x622_scale_frame_with_rooms_103_and_minus_98() {
    let wide = factor_1735();
    assert_eq!(wide.kind(), DisplayMapKind::Translate);
    for scale in [wide.scale(), wide.height_scale()] {
        assert_eq!((scale.num(), scale.den()), (347, 200));
    }
    assert_eq!(wide.scale_extent(), extent(1383, 622));
    assert_eq!(wide.scale_frame_extent(), extent(1383, 622));
    assert_eq!(wide.anchor_area(), rect(0, 0, 1383, 622));
    assert!(!wide.anchors_hold_the_base());
    for (x, across) in [(100, 100), (640, 691), (1200, 1303)] {
        for (y, down) in [(100, 100), (360, 311), (700, 602)] {
            assert_eq!(
                wide.map_point(Point::new(x, y), None),
                Ok(Point::new(across, down)),
                "({x}, {y})"
            );
        }
    }
    assert_eq!(
        wide.record(),
        TaskGeometryDisplayMap {
            kind: DisplayMapKind::Translate,
            scale_num: 347,
            scale_den: 200,
            scale_width: 1383,
            scale_height: 622,
            base_width: 1280,
            base_height: 720,
            scale_by: DisplayScaleBy::Factor,
            scale_area: None,
            anchor_area: DisplayArea::Screen,
            insets_source: None,
            declared: true,
        }
    );
    // Item 3: the input side sends under it.
    assert_eq!(
        wide.admit_input(&InputAction::Tap { x: 640, y: 700 }),
        Ok(())
    );

    let no_factor = DisplayRule {
        factor: None,
        ..by_factor(1735, DisplayArea::Screen)
    };
    for (rule, problem) in [
        (no_factor, DisplayProblem::Collapsed),
        (
            by_factor(999, DisplayArea::Screen),
            DisplayProblem::ScaleBelowBase,
        ),
    ] {
        match DisplayMap::build(extent(1280, 720), plain(2400, 1080), Some(rule)) {
            Err(DisplayMapError::Unresolved(refused)) => {
                assert_eq!(refused.problem, problem, "{rule:?}");
                assert_eq!(refused.stage, DisplayLocation::MapBuild, "{rule:?}");
            }
            other => panic!("{rule:?}: {other:?}"),
        }
    }
    let pure = map(
        (1280, 720),
        plain(1920, 1080),
        Some(by_factor(1500, DisplayArea::Screen)),
    );
    assert_eq!(pure.kind(), DisplayMapKind::Scale);
    assert_eq!((pure.scale().num(), pure.scale().den()), (3, 2));
    assert_eq!(pure.scale_extent(), extent(1280, 720));
}

/// Item 4, the room of at least 0: along every axis whose room is at least 0 a search hint is the
/// region placed corner by corner, pixel for pixel as before. Every box of positive size inside a
/// 12x6 base, under the identity, a pure scale (24x12), room across (15x6 by height), room down
/// (12x9 by width), an anchor area of the base's size moved by a left inset of 2 (14x6, the anchors
/// on the safe area), room across moved by insets on both axes (16x8 by height on the safe area,
/// insets left 1, top 1, bottom 1) and a factor of 2 with room on both axes (30x14: 15x7).
/// Workflow #522 S3a changed the expectation of the last one only: under a rule by `factor` a
/// search hint is grown by the room towards the end along each axis, no longer placed corner by
/// corner.
#[test]
fn s1_under_a_room_of_at_least_0_a_search_hint_is_placed_corner_by_corner() {
    let base = (12, 6);
    let anchors_on_the_safe_area = DisplayRule {
        anchor_area: DisplayArea::SafeArea,
        ..BY_HEIGHT
    };
    let both_on_the_safe_area = DisplayRule {
        scale_area: DisplayArea::SafeArea,
        anchor_area: DisplayArea::SafeArea,
        ..BY_HEIGHT
    };
    for (observation, rule) in [
        (plain(12, 6), None),
        (plain(24, 12), None),
        (plain(15, 6), Some(BY_HEIGHT)),
        (plain(12, 9), Some(BY_WIDTH)),
        (
            frame(14, 6, Some((2, 0, 0, 0))),
            Some(anchors_on_the_safe_area),
        ),
        (
            frame(16, 8, Some((1, 1, 0, 1))),
            Some(both_on_the_safe_area),
        ),
        (plain(30, 14), Some(by_factor(2000, DisplayArea::Screen))),
    ] {
        let display = map(base, observation, rule);
        let (across, down) = by_hand(&display);
        assert!(across.room >= 0 && down.room >= 0, "{observation:?}");
        // Workflow #522 S3a: the rule by `factor` grows a search hint by the room towards the end.
        let grows = rule.is_some_and(|rule| rule.scale_by == DisplayScaleBy::Factor);
        for x in 0..12 {
            for width in 1..=12 - x {
                for y in 0..6 {
                    for height in 1..=6 - y {
                        let region = rect(x, y, width, height);
                        let expected = if grows {
                            cut(
                                &display,
                                across.grown(x, x + width),
                                down.grown(y, y + height),
                            )
                        } else {
                            cut(
                                &display,
                                across.corners(x, x + width),
                                down.corners(y, y + height),
                            )
                        };
                        assert_eq!(
                            display.map_region(region, None, RegionClass::SearchHint),
                            Ok(expected),
                            "{observation:?} {region:?}"
                        );
                    }
                }
            }
        }
    }
}

/// Item 4, a negative room: on 2400x1080 by the factor 1735 (room -98 down) a search hint across
/// the first third line, (100, 200, 40, 80), lands at 200 .. 280 by its first corner's zone and at
/// 151 .. 231 by its far corner's (the middle, -49): it is (100, 151, 40, 129), covering both; one
/// across the second, (100, 450, 40, 60), lands at 401 .. 461 (middle) or 352 .. 412 (end, -98):
/// (100, 352, 40, 109). Across, where the room is 103, (400, 100, 60, 40) is placed corner by
/// corner, (400, 100, 111, 40). On a 12x6 base with a room of -2 across (10x6 by height) and with
/// rooms of -2 and -1 (a factor of 2 on 20x10: 10x5) every box of positive size inside the base is
/// the hand envelope, never refused, at least as long as itself before the cut, and covering both
/// of its landings.
///
/// Workflow #522 S3a changed the expectations of the three boxes by the factor 1735 and of the
/// factor of 2 on 20x10: under a rule by `factor` a search hint is grown by |room| towards the
/// room's side along each axis, 103 towards the end across and 98 towards the start down here:
/// (100, 102, 143, 178), (100, 352, 143, 158) and (400, 2, 163, 138), each covering the box moved
/// whole by the start, the middle (51, -49) and the end (103, -98); on 20x10 every box is the hand
/// growth, still at least as long as itself and covering both of its corners' landings.
#[test]
fn s1_under_a_negative_room_a_search_hint_covers_both_of_its_landings() {
    let wide = factor_1735();
    // Workflow #522 S3a: grown by the rooms, no longer the corners' envelope (they were
    // (100, 151, 40, 129), (100, 352, 40, 109) and (400, 100, 111, 40)).
    for (region, expected) in [
        (rect(100, 200, 40, 80), rect(100, 102, 143, 178)),
        (rect(100, 450, 40, 60), rect(100, 352, 143, 158)),
        (rect(400, 100, 60, 40), rect(400, 2, 163, 138)),
    ] {
        assert_eq!(
            wide.map_region(region, None, RegionClass::SearchHint),
            Ok(expected),
            "{region:?}"
        );
        // Workflow #522 S3a: it covers the box moved whole by each of the three zones.
        for (across, down) in [(0, 0), (51, -49), (103, -98)] {
            let landing = rect(
                region.x + across,
                region.y + down,
                region.width,
                region.height,
            );
            assert!(
                covers(expected, landing),
                "{region:?}: {expected:?} {landing:?}"
            );
        }
    }

    let base = (12, 6);
    for (observation, rule) in [
        (plain(10, 6), Some(BY_HEIGHT)),
        (plain(20, 10), Some(by_factor(2000, DisplayArea::Screen))),
    ] {
        let display = map(base, observation, rule);
        let (across, down) = by_hand(&display);
        assert!(across.room < 0, "{observation:?}");
        // Workflow #522 S3a: the rule by `factor` grows a search hint by |room| towards the start.
        let grows = rule.is_some_and(|rule| rule.scale_by == DisplayScaleBy::Factor);
        for x in 0..12 {
            for width in 1..=12 - x {
                for y in 0..6 {
                    for height in 1..=6 - y {
                        let region = rect(x, y, width, height);
                        let ((left, right), (top, bottom)) = if grows {
                            (across.grown(x, x + width), down.grown(y, y + height))
                        } else {
                            (across.envelope(x, x + width), down.envelope(y, y + height))
                        };
                        assert!(
                            right - left >= width && bottom - top >= height,
                            "{observation:?} {region:?}"
                        );
                        let hint = display
                            .map_region(region, None, RegionClass::SearchHint)
                            .unwrap_or_else(|refused| {
                                panic!("{observation:?} {region:?}: {refused:?}")
                            });
                        assert_eq!(
                            hint,
                            cut(&display, (left, right), (top, bottom)),
                            "{observation:?} {region:?}"
                        );
                        for (moved_across, moved_down) in [
                            (across.shift(x), down.shift(y)),
                            (across.shift(x + width), down.shift(y + height)),
                        ] {
                            let landing = cut(
                                &display,
                                (
                                    across.start + x + moved_across,
                                    across.start + x + width + moved_across,
                                ),
                                (
                                    down.start + y + moved_down,
                                    down.start + y + height + moved_down,
                                ),
                            );
                            if landing.width > 0 && landing.height > 0 {
                                assert!(
                                    covers(hint, landing),
                                    "{observation:?} {region:?}: {hint:?} {landing:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Item 9: a search hint over the whole base is the whole scale frame: on 2400x1080 by the factor
/// 1735, 0 .. 1383 across (moved by nothing and by 103) and -98 .. 720 down, cut to 0 .. 622.
#[test]
fn s1_a_search_hint_over_the_whole_base_is_the_whole_scale_frame() {
    let map = factor_1735();
    assert_eq!(map.full_frame(), rect(0, 0, 1383, 622));
    assert_eq!(
        map.map_region(rect(0, 0, 1280, 720), None, RegionClass::SearchHint),
        Ok(map.full_frame())
    );
}

/// Item 4, the positional box: it keeps its size and moves with the zone of its centre, cut where it
/// leaves the frame. On 2400x1080 by the factor 1735: (100, 200, 40, 80), its centre 240 on the
/// first third line (the middle), moves to (100, 151, 40, 80); (1180, 650, 40, 70), its centre in
/// the end, to (1283, 552, 40, 70); (0, 0, 40, 720), its centre in the middle, to -49 .. 671, cut
/// to (0, 0, 40, 622); (0, 100, 40, 600) to 51 .. 651, cut to (0, 51, 40, 571). An input box is
/// placed the same way and then rounded inward on the device.
#[test]
fn s1_a_positional_box_keeps_its_size_and_is_cut_at_the_frame() {
    let map = factor_1735();
    for (region, expected) in [
        (rect(100, 200, 40, 80), rect(100, 151, 40, 80)),
        (rect(1180, 650, 40, 70), rect(1283, 552, 40, 70)),
        (rect(0, 0, 40, 720), rect(0, 0, 40, 622)),
        (rect(0, 100, 40, 600), rect(0, 51, 40, 571)),
    ] {
        assert_eq!(
            map.map_region(region, None, RegionClass::Positional),
            Ok(expected),
            "{region:?}"
        );
        assert_eq!(
            map.map_input_box(region, None),
            map.device_input_box(expected),
            "{region:?}"
        );
    }
}

/// Item 5: a box found on the scale frame goes back to a base box of its size that the map moves,
/// whole with the zone of its centre, onto it; where the stretches overlap (down, the room -98) the
/// first of start, middle and end is taken. On 2400x1080 by the factor 1735: (100, 200, 20, 20),
/// its centre 210 where the start's and the middle's stretches overlap, goes back to the start's
/// (100, 200), not the middle's (y 249); (600, 420, 20, 20) to the middle's (549, 469), not the
/// end's (y 518); (1300, 590, 20, 20) to the end's (1197, 688). A tap drawn at the centre of each
/// base box moves with it and leaves at the device pixel of the centre of the box as found.
#[test]
fn s1_a_found_box_goes_back_to_a_base_box_whose_input_lands_where_it_was_found() {
    let map = factor_1735();
    for (found, base) in [
        (rect(100, 200, 20, 20), rect(100, 200, 20, 20)),
        (rect(600, 420, 20, 20), rect(549, 469, 20, 20)),
        (rect(1300, 590, 20, 20), rect(1197, 688, 20, 20)),
    ] {
        assert_eq!(map.base_input_box(found), Ok(base), "{found:?}");
        assert_eq!(
            map.map_region(base, None, RegionClass::Positional),
            Ok(found),
            "{found:?}"
        );
        let (x, y) = (base.x + 10, base.y + 10);
        let device = map.device_point(Point::new(found.x + 10, found.y + 10));
        let narrow = |value: i64| i32::try_from(value).expect("a device pixel");
        assert_eq!(
            map.device_input(
                &InputAction::Tap {
                    x: narrow(x),
                    y: narrow(y),
                },
                &[base],
                InputCoordinates::Display,
            ),
            Ok(InputAction::Tap {
                x: narrow(device.x),
                y: narrow(device.y),
            }),
            "{found:?}"
        );
    }
}

/// The coordinator's ruling of 12-14, section 三之二: the factor 1735 with the anchors on the safe
/// area, insets of 30 on the left and the right of 2400x1080. The anchor area starts at
/// round(30 · 200 / 347) = 17 (17.29) and is 1383 − 34 = 1349 wide, a room of 69 across (the middle
/// moved by 17 + 34, the end by 17 + 69 = 86); down the room is -98 as on the screen. The record
/// names the declared insets.
#[test]
fn s1_a_factor_with_its_anchors_on_the_safe_area() {
    let map = map(
        (1280, 720),
        frame(2400, 1080, Some((30, 0, 30, 0))),
        Some(by_factor(1735, DisplayArea::SafeArea)),
    );
    assert_eq!(map.kind(), DisplayMapKind::Translate);
    assert_eq!(map.scale_extent(), extent(1383, 622));
    assert_eq!(map.anchor_area(), rect(17, 0, 1349, 622));
    for (x, across) in [(100, 117), (640, 691), (1200, 1286)] {
        for (y, down) in [(100, 100), (360, 311), (700, 602)] {
            assert_eq!(
                map.map_point(Point::new(x, y), None),
                Ok(Point::new(across, down)),
                "({x}, {y})"
            );
        }
    }
    assert_eq!(
        map.map_region(rect(0, 0, 1280, 720), None, RegionClass::SearchHint),
        Ok(rect(17, 0, 1349, 622))
    );
    let record = map.record();
    assert_eq!(
        (record.scale_by, record.scale_area, record.anchor_area),
        (DisplayScaleBy::Factor, None, DisplayArea::SafeArea)
    );
    assert_eq!(record.insets_source, Some(DisplayInsetsSource::Declared));
    assert_eq!(
        map.admit_input(&InputAction::Tap { x: 1200, y: 700 }),
        Ok(())
    );
}
