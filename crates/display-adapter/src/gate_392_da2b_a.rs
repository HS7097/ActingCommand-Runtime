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
};

const BY_WIDTH: DisplayRule = DisplayRule {
    scale_by: DisplayScaleBy::Width,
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
    let map = map((1280, 720), plain(1560, 720), Some(BY_HEIGHT));
    assert_eq!(map.kind(), DisplayMapKind::Translate);
    assert_eq!(map.scale_extent(), extent(1560, 720));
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
            map.map_region(region, None, RegionClass::Positional),
            Ok(expected),
            "{region:?}"
        );
    }
    // A search hint across the first line still stretches, corner by corner.
    assert_eq!(
        map.map_region(rect(400, 300, 40, 40), None, RegionClass::SearchHint),
        Ok(rect(400, 300, 180, 40))
    );
    // An explicit anchor still moves the box rigidly by its own share of the room.
    assert_eq!(
        map.map_region(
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
    let map = map((1200, 720), plain(1500, 720), Some(BY_HEIGHT));
    assert_eq!(map.kind(), DisplayMapKind::Translate);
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
            map.map_region(region, None, RegionClass::Positional),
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
/// device. The input side still sends nothing under a translation (`admit_input`,
/// `translation_unsupported`): that is a later slice's.
#[test]
fn da2b_a_an_input_box_across_a_third_line_maps_by_its_centre() {
    let map = map((1280, 720), plain(2340, 1080), Some(BY_HEIGHT));
    assert_eq!(map.kind(), DisplayMapKind::Translate);
    for (region, device) in [
        (rect(400, 600, 40, 40), rect(600, 900, 60, 60)),
        (rect(420, 600, 40, 40), rect(840, 900, 60, 60)),
        (rect(840, 600, 40, 40), rect(1680, 900, 60, 60)),
    ] {
        assert_eq!(map.map_input_box(region, None), Ok(device), "{region:?}");
    }
    let refused = map
        .admit_input(&InputAction::Tap { x: 440, y: 620 })
        .expect_err("no input under a translation");
    assert_eq!(refused.problem, DisplayProblem::TranslationUnsupported);
    assert_eq!(refused.stage, DisplayLocation::InputMap);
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
        let map = map((1280, 720), plain(frame.0, frame.1), rule);
        assert_ne!(map.kind(), DisplayMapKind::Translate, "{frame:?} {rule:?}");
        for region in [
            rect(400, 300, 40, 40),
            rect(420, 300, 40, 40),
            rect(840, 600, 40, 40),
            rect(0, 664, 1280, 56),
        ] {
            for class in [RegionClass::SearchHint, RegionClass::Positional] {
                assert_eq!(
                    map.map_region(region, None, class),
                    Ok(region),
                    "{frame:?} {rule:?} {region:?}"
                );
            }
        }
    }
}
