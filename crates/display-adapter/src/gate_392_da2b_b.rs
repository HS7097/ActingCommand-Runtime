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

/// `⌊v · num / den⌋` and `⌈v · num / den⌉` for `v ≥ 0`, by hand.
fn floor_of(value: i64, (num, den): (i64, i64)) -> i64 {
    value * num / den
}

fn ceil_of(value: i64, (num, den): (i64, i64)) -> i64 {
    (value * num + den - 1) / den
}

/// Fix round 1, section 1 by hand (the coordinator's ruling of 2026-12-03, replacing DA-NEAREST's
/// `collapsed`): the device pixels of the base span `v .. v + 1` at the factor `num / den` as their
/// first pixel and count, and whether it took its centre's pixel: inward
/// `⌈v · s⌉ .. ⌊(v + 1) · s⌋` when that holds a pixel, else the pixel holding the centre,
/// `⌊(2 · v + 1) · num / (2 · den)⌋`.
fn one_pixel_span(value: i64, (num, den): (i64, i64)) -> (i64, i64, bool) {
    let (low, high) = (ceil_of(value, (num, den)), floor_of(value + 1, (num, den)));
    if high > low {
        (low, high - low, false)
    } else {
        ((2 * value + 1) * num / (2 * den), 1, true)
    }
}

/// Fix round 1, section 1 (the coordinator's ruling of 2026-12-03, replacing DA-NEAREST's
/// "a box with no whole device pixel stays `collapsed`"): on 1334x750 without a rule (667/640
/// across, 25/24 down) the one-pixel base box (22, 234, 1, 1) spans 22.93 .. 23.97 across and
/// 243.75 .. 244.79 down, no whole pixel inward on either axis: its device box is the pixel holding
/// its centre, (23, 244) (22.5 · 667/640 = 23.45, 234.5 · 25/24 = 244.27), and the tap (22, 234)
/// drawn in it is sent there (22.93 and 243.75 to the nearest), by the one exit too. Every
/// one-pixel column (0 .. 1279) and every one-pixel row (0 .. 719) has a device pixel: inward where
/// that keeps one (56 columns and 60 rows, as section 10 counts), else its centre's; each lies
/// within the pixels its exact range covers (`⌊v · s⌋ .. ⌈(v + 1) · s⌉`), no two neighbours take the
/// same pixel, and the point drawn in it lands on it.
#[test]
fn da2b_b_fix1_a_one_pixel_box_on_1334x750_takes_the_device_pixel_of_its_centre() {
    let near = map(1334, 750, None);
    assert_eq!(near.kind(), DisplayMapKind::Scale);
    let one = rect(22, 234, 1, 1);
    let tap = InputAction::Tap { x: 22, y: 234 };
    let device = InputAction::Tap { x: 23, y: 244 };
    assert_eq!(near.map_input_box(one, None), Ok(rect(23, 244, 1, 1)));
    assert_eq!(sent(&near, &tap, &[one]), Ok(device.clone()));
    assert_eq!(
        near.send_input(&tap, &[one], Some(extent(1334, 750))),
        Ok(device)
    );
    for (across, length, factor) in [(true, 1280_i64, (667, 640)), (false, 720, (25, 24))] {
        let mut previous: Option<(i64, i64)> = None;
        let mut centred = 0_usize;
        for v in 0..length {
            let (input_box, at) = if across {
                (
                    rect(v, 0, 1, 1),
                    InputAction::Tap {
                        x: i32::try_from(v).expect("a column"),
                        y: 0,
                    },
                )
            } else {
                (
                    rect(0, v, 1, 1),
                    InputAction::Tap {
                        x: 0,
                        y: i32::try_from(v).expect("a row"),
                    },
                )
            };
            let mapped = near
                .map_input_box(input_box, None)
                .unwrap_or_else(|refused| panic!("{input_box:?}: {refused:?}"));
            let (start, count) = if across {
                (mapped.x, mapped.width)
            } else {
                (mapped.y, mapped.height)
            };
            let (low, width, centre) = one_pixel_span(v, factor);
            centred += usize::from(centre);
            assert_eq!((start, count), (low, width), "{across} {v}");
            assert!(
                floor_of(v, factor) <= start && start + count <= ceil_of(v + 1, factor),
                "{across} {v}: within the pixels its exact range covers"
            );
            if let Some((before, before_count)) = previous {
                assert!(
                    before + before_count <= start,
                    "{across} {v}: no shared pixel"
                );
            }
            previous = Some((start, count));
            let Ok(InputAction::Tap { x, y }) = sent(&near, &at, &[input_box]) else {
                panic!("{across} {v}: a tap");
            };
            let landed = i64::from(if across { x } else { y });
            assert!((start..start + count).contains(&landed), "{across} {v}");
        }
        assert_eq!(centred, if across { 1280 - 56 } else { 720 - 60 });
    }
}

/// Fix round 1, section 1: at 5/4 (1600x900 without a rule) a one-pixel box at a coordinate of 1 or
/// 2 modulo 4 has no whole device pixel inward (4k + 1 spans 5k + 1.25 .. 5k + 2.5, 4k + 2 spans
/// 5k + 2.5 .. 5k + 3.75) and now has the pixel holding its centre, 5k + 1 (5k + 1.875) or 5k + 3
/// (5k + 3.125), where the point drawn in it rounds anyway; at 0 or 3 modulo 4 it keeps its inward
/// pixel, 5k or 5k + 4, as before.
#[test]
fn da2b_b_fix1_at_five_quarters_every_one_pixel_box_has_a_device_pixel() {
    let quarters = map(1600, 900, None);
    assert_eq!(quarters.kind(), DisplayMapKind::Scale);
    for v in 0..720_i64 {
        let pixel = 5 * (v / 4)
            + match v % 4 {
                0 => 0,
                1 => 1,
                2 => 3,
                _ => 4,
            };
        let coordinate = i32::try_from(v).expect("a coordinate");
        let device = i32::try_from(pixel).expect("a device coordinate");
        assert_eq!(
            quarters.map_input_box(rect(v, v, 1, 1), None),
            Ok(rect(pixel, pixel, 1, 1)),
            "{v}"
        );
        assert_eq!(
            sent(
                &quarters,
                &InputAction::Tap {
                    x: coordinate,
                    y: coordinate
                },
                &[rect(v, v, 1, 1)]
            ),
            Ok(InputAction::Tap {
                x: device,
                y: device
            }),
            "{v}"
        );
    }
}

/// Fix round 1, section 1: under a factor whose double is whole nothing changes: at 3/2
/// (1920x1080) and 1 (1280x720) every one-pixel column and row keeps its inward device pixels,
/// `⌈v · s⌉ .. ⌊(v + 1) · s⌋`, so no box takes its centre's pixel there.
#[test]
fn da2b_b_fix1_under_a_factor_whose_double_is_whole_every_one_pixel_box_keeps_its_inward_pixel() {
    for (width, height, factor) in [(1920, 1080, (3, 2)), (1280, 720, (1, 1))] {
        let display = map(width, height, None);
        for v in 0..1280_i64 {
            let (low, count, centre) = one_pixel_span(v, factor);
            assert!(!centre, "{width}x{height}: {v} by hand");
            let row = v.min(719);
            let (row_low, row_count, _) = one_pixel_span(row, factor);
            assert_eq!(
                display.map_input_box(rect(v, row, 1, 1), None),
                Ok(rect(low, row_low, count, row_count)),
                "{width}x{height}: {v}"
            );
        }
    }
}

/// Fix round 1, section 2 (the coordinator's ruling): a found box with no base box of its own size
/// goes back to the base box of its longest part that has one, cut from one end only, from the end
/// first at a tie. On 1334x750 by height (the scale frame 1281x720, room 1: the middle moved by 0,
/// the end by 1) a box's centre in 853 1/3 .. 854 1/3 has no base box of its size:
/// - (849, 300, 9, 20), its centre 853.5: cut by one from the end, (849, 300, 8, 20), its centre
///   853 in the middle's stretch, is the base box (849, 300, 8, 20); its centre tap (853, 310)
///   leaves at (889, 323) (853 · 25/24 = 888.54, 310 · 25/24 = 322.92), inside the found box's
///   device range (884.38 .. 894.79 across);
/// - (849, 300, 10, 20), its centre 854.0: cut by one from the end its centre is 853.5, still
///   between; cut by one from the start, (850, 300, 9, 20), centre 854.5, in the end's stretch, is
///   the base box (849, 300, 9, 20) moved by 1; its centre tap (853, 310) moves with it to 854 and
///   leaves at (890, 323) (889.58), inside the found box's device range.
///
/// On 1560x720 by height (room 280) the box (400, 100, 60, 20), half of it in the start's stretch
/// and its centre 430 in the room (426 2/3 .. 566 2/3): cut by 7 from the end, (400, 100, 53, 20),
/// centre 426.5, is the longest part with a base box (cut by fewer, or from the start, none is).
/// The box (440, 100, 100, 20), every part of whose centres lies in the room, and (500, 0, 10, 10)
/// are `between_zones` at `display_input_map`. A box with a base box of its own size is answered as
/// before (`da2b_b_a_found_box_goes_back_to_the_one_base_box_placed_there`).
#[test]
fn da2b_b_fix1_a_found_box_between_the_stretches_goes_back_to_its_longest_part_with_a_base_box() {
    let near = map(1334, 750, Some(BY_HEIGHT));
    assert_eq!(near.scale_frame_extent(), extent(1281, 720));
    for (found, base, device_x) in [
        (rect(849, 300, 9, 20), rect(849, 300, 8, 20), 889),
        (rect(849, 300, 10, 20), rect(849, 300, 9, 20), 890),
    ] {
        assert_eq!(near.base_input_box(found), Ok(base), "{found:?}");
        let placed = near
            .map_region(base, None, RegionClass::Positional)
            .expect("the base box is placed");
        assert!(
            found.x <= placed.x && placed.right() <= found.right(),
            "{found:?}: placed inside, {placed:?}"
        );
        // The tap drawn at the base box's centre, as an unseeded draw takes it.
        let tap = InputAction::Tap {
            x: i32::try_from(base.x + base.width / 2).expect("a coordinate"),
            y: 310,
        };
        assert_eq!(
            near.send_input(&tap, &[base], Some(extent(1334, 750))),
            Ok(InputAction::Tap {
                x: device_x,
                y: 323
            }),
            "{found:?}"
        );
        // The found box's exact device range across: 849 · 25/24 .. right · 25/24.
        assert!(
            i64::from(device_x) * 24 >= found.x * 25
                && i64::from(device_x) * 24 < found.right() * 25,
            "{found:?}"
        );
    }
    let wide = map(1560, 720, Some(BY_HEIGHT));
    assert_eq!(
        wide.base_input_box(rect(400, 100, 60, 20)),
        Ok(rect(400, 100, 53, 20))
    );
    for found in [rect(440, 100, 100, 20), rect(500, 0, 10, 10)] {
        let refused = wide.base_input_box(found).expect_err("wholly between");
        assert_eq!(refused.problem, DisplayProblem::BetweenZones, "{found:?}");
        assert_eq!(refused.stage, DisplayLocation::InputMap, "{found:?}");
    }
}

/// Fix round 1, section 2, item 3 (the coordinator's ruling): a `target_center` tap is the base
/// point at the placed box's centre when one is placed there, else the base point of the box
/// nearest that centre, the earlier at a tie. On 1334x750 by height the found box (851, 300, 7, 20)
/// has the base box (850, 300, 7, 20) (centre 853.5, the end's, moved by 1); its centre (854, 310)
/// has no base point (854 by the middle stays 854 but is the end's; 853 by the end is the
/// middle's): 853 and 855 are as near, both placed (853 by the middle from 853, 855 by the end from
/// 854), and the earlier, (853, 310), is the tap, sent at (889, 323), inside the found box's device
/// range (886.46 .. 893.75). Before this round it was `between_zones`. A box whose centre has a base
/// point is answered as `base_point` answers (on 1560x720 the found (760, 288, 48, 48): (644, 312));
/// a box no point of which is placed is `between_zones`.
#[test]
fn da2b_b_fix1_a_centre_tap_with_no_base_point_takes_the_nearest_one_in_its_box() {
    let near = map(1334, 750, Some(BY_HEIGHT));
    let found = rect(851, 300, 7, 20);
    assert_eq!(near.base_input_box(found), Ok(rect(850, 300, 7, 20)));
    assert_eq!(
        near.map_region(rect(850, 300, 7, 20), None, RegionClass::Positional),
        Ok(found)
    );
    assert_eq!(
        near.base_point(Point::new(854, 310))
            .map_err(|refused| refused.problem),
        Err(DisplayProblem::BetweenZones)
    );
    assert_eq!(near.base_point_in(found), Ok(Point::new(853, 310)));
    assert_eq!(
        near.send_input(
            &InputAction::Tap { x: 853, y: 310 },
            &[],
            Some(extent(1334, 750))
        ),
        Ok(InputAction::Tap { x: 889, y: 323 })
    );
    let wide = map(1560, 720, Some(BY_HEIGHT));
    assert_eq!(
        wide.base_point_in(rect(760, 288, 48, 48)),
        Ok(Point::new(644, 312))
    );
    let refused = wide
        .base_point_in(rect(480, 100, 20, 20))
        .expect_err("no point placed");
    assert_eq!(refused.problem, DisplayProblem::BetweenZones);
    assert_eq!(refused.stage, DisplayLocation::InputMap);
    let identity = map(1280, 720, Some(BY_HEIGHT));
    assert_eq!(
        identity.base_point_in(rect(480, 100, 20, 20)),
        Ok(Point::new(490, 110))
    );
}
