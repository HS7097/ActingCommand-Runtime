// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-2b-A (`contracts/display-adapter.md` sections 3 and 4; the owner's ruling of
//! 2026-12-03): under a translation a positional box without an anchor moves whole with the zone of
//! its centre and keeps its size, where it was refused `straddles_zones` when it crossed a third
//! line. Its centre `(x + width / 2, y + height / 2)` is judged exactly, a half pixel compared as it
//! is, both third lines in the middle. A search hint still maps corner by corner, an explicit
//! anchor still moves the box rigidly, and the identity and a pure scale place every box where it
//! is. Every expected value is worked out by hand from section 3; the sizes are neutral examples.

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

fn map(base: (u32, u32), observation: DisplayObservation, rule: Option<DisplayRule>) -> DisplayMap {
    DisplayMap::build(extent(base.0, base.1), observation, rule)
        .unwrap_or_else(|error| panic!("{base:?} on {observation:?} under {rule:?}: {error:?}"))
}

fn rect(x: i64, y: i64, width: i64, height: i64) -> Rect {
    Rect::new(x, y, width, height)
}

/// A 1560x720 frame of a 1280x720 package by height on the screen (s = 1): the scale space is
/// 1560x720, the room 280 across, the middle moved by 140 and the end by 280. A positional box
/// across a third line goes with its centre's zone; the zones of its corners do not matter. The
/// first third line lies at 426 2/3: a centre of 426.5 is in the start, one of 427 in the middle.
#[test]
fn da2b_a_a_positional_box_moves_whole_with_the_zone_of_its_centre() {
    let wide = map((1280, 720), plain(1560, 720), Some(BY_HEIGHT));
    assert_eq!(wide.kind(), DisplayMapKind::Translate);
    assert_eq!(wide.scale_extent(), extent(1560, 720));
    for (region, expected) in [
        // Across the first third line, its centre 420 in the start: not moved.
        (rect(400, 300, 40, 40), rect(400, 300, 40, 40)),
        // Across it, its centre 440 in the middle: moved by 140.
        (rect(420, 300, 40, 40), rect(560, 300, 40, 40)),
        // Its centre on a half pixel, 426.5: 3 · 426.5 = 1279.5 < 1280, the start.
        (rect(419, 300, 15, 40), rect(419, 300, 15, 40)),
        (rect(420, 300, 13, 40), rect(420, 300, 13, 40)),
        // Its centre 427: 3 · 427 = 1281, the middle.
        (rect(420, 300, 14, 40), rect(560, 300, 14, 40)),
        // Across the second third line (853 1/3), its centre 860 in the end: moved by 280.
        (rect(840, 600, 40, 40), rect(1120, 600, 40, 40)),
        // Across both lines, its centre 640 in the middle: moved by 140, its size kept.
        (rect(0, 664, 1280, 56), rect(140, 664, 1280, 56)),
    ] {
        assert_eq!(
            wide.map_region(region, None, RegionClass::Positional),
            Ok(expected),
            "{region:?}"
        );
    }
    // A search hint across the first line still stretches, corner by corner.
    assert_eq!(
        wide.map_region(rect(400, 300, 40, 40), None, RegionClass::SearchHint),
        Ok(rect(400, 300, 180, 40))
    );
    // An explicit anchor still moves the box rigidly by its own share of the room.
    assert_eq!(
        wide.map_region(
            rect(400, 300, 40, 40),
            Some(Anchor::Right),
            RegionClass::Positional
        ),
        Ok(rect(680, 300, 40, 40))
    );
}

/// On a base whose width is a multiple of 3 the third lines fall on whole pixels, and a centre on
/// either line is in the middle (section 3, both third lines included): a 1500x720 frame of a
/// 1200x720 package by height, room 300, the middle moved by 150 and the end by 300. Down, a
/// 720x1560 frame of a 720x1280 package by width moves a box by its centre's row zone.
#[test]
fn da2b_a_a_centre_on_a_third_line_is_in_the_middle() {
    let landscape = map((1200, 720), plain(1500, 720), Some(BY_HEIGHT));
    assert_eq!(landscape.kind(), DisplayMapKind::Translate);
    for (region, expected) in [
        // Centre 400, on the first line: the middle.
        (rect(390, 0, 20, 10), rect(540, 0, 20, 10)),
        // Centre 399.5, before it: the start.
        (rect(389, 0, 21, 10), rect(389, 0, 21, 10)),
        // Centre 800, on the second line: the middle.
        (rect(790, 0, 20, 10), rect(940, 0, 20, 10)),
        // Centre 800.5, past it: the end.
        (rect(790, 0, 21, 10), rect(1090, 0, 21, 10)),
    ] {
        assert_eq!(
            landscape.map_region(region, None, RegionClass::Positional),
            Ok(expected),
            "{region:?}"
        );
    }
    for (value, length, zone) in [
        (390, 20, Zone::Middle),
        (389, 21, Zone::Start),
        (790, 20, Zone::Middle),
        (790, 21, Zone::End),
    ] {
        assert_eq!(
            Zone::of_centre(value, length, 1200),
            zone,
            "{value} + {length} / 2"
        );
    }
    let portrait = map((720, 1280), plain(720, 1560), Some(BY_WIDTH));
    assert_eq!(portrait.kind(), DisplayMapKind::Translate);
    assert_eq!(
        portrait.map_region(rect(100, 400, 40, 40), None, RegionClass::Positional),
        Ok(rect(100, 400, 40, 40))
    );
    assert_eq!(
        portrait.map_region(rect(100, 420, 40, 40), None, RegionClass::Positional),
        Ok(rect(100, 560, 40, 40))
    );
}

/// An input box across a third line maps by the zone of its centre too: on 2340x1080 by height
/// (s = 3/2, scale space 1560x720, room 280) the boxes (400, 600), (420, 600) and (840, 600),
/// 40x40, with their centres in the left, middle and right zones, land at (400, 600), (560, 600)
/// and (1120, 600) of the scale space, inward (600, 900), (840, 900) and (1680, 900), 60x60, on the
/// device. Workflow #392 DA-2b-B: the input side sends under this translation, whose anchor area
/// (1560x720) holds the base (`admit_input`).
#[test]
fn da2b_a_an_input_box_across_a_third_line_maps_by_its_centre() {
    let translated = map((1280, 720), plain(2340, 1080), Some(BY_HEIGHT));
    assert_eq!(translated.kind(), DisplayMapKind::Translate);
    for (region, device) in [
        (rect(400, 600, 40, 40), rect(600, 900, 60, 60)),
        (rect(420, 600, 40, 40), rect(840, 900, 60, 60)),
        (rect(840, 600, 40, 40), rect(1680, 900, 60, 60)),
    ] {
        assert_eq!(
            translated.map_input_box(region, None),
            Ok(device),
            "{region:?}"
        );
    }
    assert_eq!(
        translated.admit_input(&InputAction::Tap { x: 440, y: 620 }),
        Ok(())
    );
}

/// The identity and a pure scale place every positional box where it is, across a third line or
/// not, with or without a declaration: 1280x720 and 2560x1440 for a 1280x720 package.
#[test]
fn da2b_a_the_identity_and_a_pure_scale_place_every_box_where_it_is() {
    for (frame, rule) in [
        ((1280, 720), None),
        ((1280, 720), Some(BY_HEIGHT)),
        ((2560, 1440), None),
        ((2560, 1440), Some(BY_HEIGHT)),
    ] {
        let display = map((1280, 720), plain(frame.0, frame.1), rule);
        assert_ne!(
            display.kind(),
            DisplayMapKind::Translate,
            "{frame:?} {rule:?}"
        );
        for region in [
            rect(400, 300, 40, 40),
            rect(420, 300, 40, 40),
            rect(840, 600, 40, 40),
            rect(0, 664, 1280, 56),
        ] {
            for class in [RegionClass::SearchHint, RegionClass::Positional] {
                assert_eq!(
                    display.map_region(region, None, class),
                    Ok(region),
                    "{frame:?} {rule:?} {region:?}"
                );
            }
        }
    }
}

/// Fix round 1 (`contracts/display-adapter.md` section 8, "Translations", the invariant): under a
/// translation of an uncropped frame whose anchor area is at least the base along both axes, no
/// box of the base is refused. Every box of positive size inside a 12x6 base is placed inside the
/// scale frame, a positional box with its own size and a search hint with at least its own, under
/// four such maps: room across (15x6 by height), room down (12x9 by width), an anchor area of the
/// base's size moved by a left inset of 2 (14x6, the anchors on the safe area), and room across
/// moved by insets on both axes (16x8 by height on the safe area, insets left 1, top 1, bottom 1).
/// Where the anchor area is narrower than the base (10x6 by height, room -2) a box could collapse
/// corner by corner: the search hint (3, 0, 1, 1), whose far edge lies on the first third line and
/// moved back by 1 onto its near edge; the kernel's frame gate refused such a frame. Workflow #522
/// S1 (the coordinator's ruling of 12-14, items 3 and 4): the gate admits it, and the hint is the
/// envelope of the box moved whole by the start's zone (3 .. 4) and by the middle's (2 .. 3),
/// (2, 0, 2, 1), never smaller than itself.
#[test]
fn da2b_a_an_anchor_area_at_least_the_base_places_every_box() {
    const BY_HEIGHT_ON_THE_SAFE_AREA: DisplayRule = DisplayRule {
        scale_by: DisplayScaleBy::Height,
        scale_area: DisplayArea::SafeArea,
        anchor_area: DisplayArea::SafeArea,
        factor: None,
    };
    const ANCHORS_ON_THE_SAFE_AREA: DisplayRule = DisplayRule {
        scale_by: DisplayScaleBy::Height,
        scale_area: DisplayArea::Screen,
        anchor_area: DisplayArea::SafeArea,
        factor: None,
    };
    let inset = |width: u32, height: u32, (left, top, right, bottom): (u32, u32, u32, u32)| {
        DisplayObservation {
            insets: Some(CaptureInsets {
                left,
                top,
                right,
                bottom,
            }),
            ..plain(width, height)
        }
    };
    let base = (12, 6);
    for (observation, rule) in [
        (plain(15, 6), BY_HEIGHT),
        (plain(12, 9), BY_WIDTH),
        (inset(14, 6, (2, 0, 0, 0)), ANCHORS_ON_THE_SAFE_AREA),
        (inset(16, 8, (1, 1, 0, 1)), BY_HEIGHT_ON_THE_SAFE_AREA),
    ] {
        let display = map(base, observation, Some(rule));
        assert_eq!(display.kind(), DisplayMapKind::Translate, "{observation:?}");
        let anchors = display.anchor_area();
        assert!(
            anchors.width >= 12 && anchors.height >= 6,
            "{observation:?}: {anchors:?}"
        );
        let frame = display.full_frame();
        let inside = |placed: Rect| {
            placed.x >= 0
                && placed.y >= 0
                && placed.right() <= frame.width
                && placed.bottom() <= frame.height
        };
        for x in 0..12 {
            for width in 1..=12 - x {
                for y in 0..6 {
                    for height in 1..=6 - y {
                        let region = rect(x, y, width, height);
                        let positional = display
                            .map_region(region, None, RegionClass::Positional)
                            .unwrap_or_else(|refused| {
                                panic!("{observation:?} {region:?}: {refused:?}")
                            });
                        assert!(
                            inside(positional)
                                && positional.width == width
                                && positional.height == height,
                            "{observation:?} {region:?}: {positional:?}"
                        );
                        let hint = display
                            .map_region(region, None, RegionClass::SearchHint)
                            .unwrap_or_else(|refused| {
                                panic!("{observation:?} {region:?}: {refused:?}")
                            });
                        assert!(
                            inside(hint) && hint.width >= width && hint.height >= height,
                            "{observation:?} {region:?}: {hint:?}"
                        );
                    }
                }
            }
        }
    }
    let narrow = map(base, plain(10, 6), Some(BY_HEIGHT));
    assert_eq!(narrow.kind(), DisplayMapKind::Translate);
    assert_eq!(narrow.anchor_area(), rect(0, 0, 10, 6));
    assert_eq!(
        narrow
            .map_region(rect(3, 0, 1, 1), None, RegionClass::SearchHint)
            .map_err(|refused| refused.problem),
        Ok(rect(2, 0, 2, 1))
    );
}
