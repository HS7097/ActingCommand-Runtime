// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-NEAREST (`contracts/display-adapter.md` section 10, "Points"; the coordinator's
//! ruling in the slice's work order): the input side sends under every pure scale, and a point
//! inside its bound (the box it was drawn in; else the frame) whose nearest device pixel falls
//! outside the bound's device box goes to that box's nearest pixel, along each axis on its own, at
//! most one device pixel. A point outside its own box and every map the capture side refuses are
//! refused as before; a box with no whole device pixel inward, refused `collapsed` until Workflow
//! #392 DA-2b-B fix round 1, now has the pixel holding its exact range's centre on that axis. Under the scales whose double is whole nothing
//! moves, so every result there is the one before this slice. Every expected value is worked out
//! here by hand from the rounding table (a point and a length `round_half_up(v · num / den)`, an
//! input box inward), never by the code under test. Against the base 1280x720, 1334x750 is 667/640
//! across and 25/24 down (section 13).

use super::*;

const BASE: (u32, u32) = (1280, 720);

fn extent(width: u32, height: u32) -> CaptureExtent {
    CaptureExtent::new(width, height).expect("a test extent has two positive sides")
}

/// The map of a frame that is its own logical display, at rotation 0, uncropped, with no insets,
/// for a package of `base` size without a declaration.
fn map(base: (u32, u32), frame: (u32, u32)) -> DisplayMap {
    let observation = DisplayObservation {
        frame: extent(frame.0, frame.1),
        display: extent(frame.0, frame.1),
        rotation: Some(CaptureRotation::R0),
        crop: None,
        insets: None,
    };
    DisplayMap::build(extent(base.0, base.1), observation, None)
        .unwrap_or_else(|error| panic!("{base:?} on {frame:?}: {error:?}"))
}

fn rect(x: i64, y: i64, width: i64, height: i64) -> Rect {
    Rect::new(x, y, width, height)
}

/// A base or device coordinate of a test as an input's `i32`.
fn coordinate(value: i64) -> i32 {
    i32::try_from(value).expect("a test coordinate")
}

fn tap(x: i64, y: i64) -> InputAction {
    InputAction::Tap {
        x: coordinate(x),
        y: coordinate(y),
    }
}

/// `action` on the device under `map`, for a backend that takes display coordinates.
fn sent(
    map: &DisplayMap,
    action: &InputAction,
    boxes: &[Rect],
) -> Result<InputAction, InputMapError> {
    map.device_input(action, boxes, InputCoordinates::Display)
}

/// `round_half_up(v · num / den)` for `v ≥ 0`, by hand: `⌊(2 · v · num + den) / (2 · den)⌋`.
fn nearest(value: i64, num: i64, den: i64) -> i64 {
    (2 * value * num + den) / (2 * den)
}

/// `⌈v · num / den⌉` for `v ≥ 0`, by hand.
fn up(value: i64, num: i64, den: i64) -> i64 {
    (value * num + den - 1) / den
}

/// `⌊v · num / den⌋` for `v ≥ 0`, by hand.
fn down(value: i64, num: i64, den: i64) -> i64 {
    value * num / den
}

/// Workflow #392 DA-2b-B fix round 1 (the coordinator's ruling of 2026-12-03, replacing
/// DA-NEAREST's `collapsed`), by hand: the device pixels `low .. high` of a box's span
/// `start .. end` along an axis of factor `num / den`, and whether it took its centre's pixel:
/// inward, `⌈start · s⌉ .. ⌊end · s⌋`, when that holds a pixel; else the one pixel holding the
/// centre of the exact range, `⌊(start + end) · num / (2 · den)⌋`.
fn device_span(start: i64, end: i64, num: i64, den: i64) -> (i64, i64, bool) {
    let (low, high) = (up(start, num, den), down(end, num, den));
    if high > low {
        (low, high, false)
    } else {
        let pixel = (start + end) * num / (2 * den);
        (pixel, pixel + 1, true)
    }
}

/// A length `d` in base pixels on the device, by hand: `round_half_up(|d| · num / den)` with the
/// sign of `d`.
fn length(value: i64, num: i64, den: i64) -> i64 {
    let size = nearest(value.abs(), num, den);
    if value < 0 { -size } else { size }
}

/// Every box of a `width` x `height` base, each with every point in it.
fn every_box(width: i64, height: i64) -> Vec<(Rect, Vec<(i64, i64)>)> {
    let mut boxes = Vec::new();
    for left in 0..width {
        for right in left + 1..=width {
            for top in 0..height {
                for bottom in top + 1..=height {
                    let points = (left..right)
                        .flat_map(|x| (top..bottom).map(move |y| (x, y)))
                        .collect();
                    boxes.push((rect(left, top, right - left, bottom - top), points));
                }
            }
        }
    }
    boxes
}

/// The drag with a pause and a brake through `press`, `end` and `brake`, with the times a scan's
/// held drag takes here: drag 300 ms, pause 120 ms, brake 80 ms.
fn held((x1, y1): (i64, i64), (x2, y2): (i64, i64), (x3, y3): (i64, i64)) -> InputAction {
    InputAction::SingleTouchDragWithPauseAndBrakeV1 {
        x1: coordinate(x1),
        y1: coordinate(y1),
        x2: coordinate(x2),
        y2: coordinate(y2),
        drag_duration_ms: 300,
        pause_ms: 120,
        x3: coordinate(x3),
        y3: coordinate(y3),
        brake_duration_ms: 80,
    }
}

/// The vertical-brake drag from `press` to `corner`, its brake of `brake` straight above the
/// corner, with the interface's times and slopes.
fn vertical((x1, y1): (i64, i64), (x2, y2): (i64, i64), brake: i64) -> InputAction {
    InputAction::SingleTouchDragWithVerticalBrakeV1 {
        x1: coordinate(x1),
        y1: coordinate(y1),
        x2: coordinate(x2),
        y2: coordinate(y2),
        x3: coordinate(x2),
        y3: coordinate(y2 - brake),
        horizontal_duration_ms: 200,
        corner_hold_ms: 150,
        brake_distance_px: coordinate(brake),
        brake_duration_ms: 200,
        slope_in: 2,
        slope_out: 0,
    }
}

/// A vertical-brake drag as it leaves under a scale other than 1 (DA-3b): the drag with a pause and
/// a brake through its press, its corner and its brake's end, drag 200 ms, pause 150 ms, brake
/// 200 ms.
fn vertical_sent((x1, y1): (i64, i64), (x2, y2): (i64, i64), (x3, y3): (i64, i64)) -> InputAction {
    InputAction::SingleTouchDragWithPauseAndBrakeV1 {
        x1: coordinate(x1),
        y1: coordinate(y1),
        x2: coordinate(x2),
        y2: coordinate(y2),
        drag_duration_ms: 200,
        pause_ms: 150,
        x3: coordinate(x3),
        y3: coordinate(y3),
        brake_duration_ms: 200,
    }
}

/// `display_map_unresolved` (`collapsed` at `display_input_map`, with the sizes) or a panic.
fn assert_collapsed(
    result: Result<InputAction, InputMapError>,
    frame: (u32, u32),
    base: (u32, u32),
) {
    match result {
        Err(InputMapError::Unresolved(refused)) => assert_eq!(
            refused,
            DisplayMapUnresolved {
                problem: DisplayProblem::Collapsed,
                stage: DisplayLocation::InputMap,
                frame: extent(frame.0, frame.1),
                base: extent(base.0, base.1),
            }
        ),
        other => panic!("expected collapsed, got {other:?}"),
    }
}

/// Test 1, 1334x750 against 1280x720 (667/640 across, 25/24 down), the edges and the corners of a
/// box. The input side sends. The box (1, 1, 2, 2) spans 1.04 .. 3.13 across and 1.04 .. 3.13 down,
/// inward (2, 2, 1, 1): its points 1 go to `round_half_up(1.04)` = 1, one before the device box,
/// and move one forward (the corner (1, 1) one along each axis); its points 2 go to 2 (2.08 and
/// 2.08), inside: every point of it is sent at (2, 2). The box (11, 11, 2, 2) spans 11.46 .. 13.55
/// across and 11.46 .. 13.54 down, inward (12, 12, 1, 1): its points 12 go to 13 (12.506 and 12.5,
/// up), one past it, and move one back; its points 11 (11.46) one forward: every point of it is
/// sent at (12, 12). The base's far corner (1279, 719), in the box (1270, 710, 10, 10), inward
/// (1324, 740, 10, 10), goes to (1333, 749) (1332.96 and 748.96), the frame's last pixel, unmoved,
/// and (1270, 710) to (1324, 740) (1323.58 and 739.58), unmoved. The one exit sends the same.
///
/// Only into its own box: (3, 1) goes to 3 (3.13), one past the device box of (1, 1, 2, 2), and
/// (0, 1) to 0, before it; both lie outside that box in the base and are out of bounds, not moved.
/// The box (1, 1, 1, 1) spans 1.04 .. 2.08 across and down, no whole pixel inward: Workflow #392
/// DA-2b-B fix round 1 (the coordinator's ruling, replacing DA-NEAREST's `collapsed`) gives it the
/// pixel holding its range's centre, 1 on each axis (1.56), where (1, 1) lands (1.04 up to 1).
/// Only a box with no width, (1, 1, 0, 1), is `collapsed`.
///
/// A path drag in (1, 1, 12, 12), inward (2, 2, 11, 11) (1.04 .. 13.55 and 1.04 .. 13.54), through
/// (1, 1), (12, 12) and (6, 3) is sent in that box through (2, 2), (12, 12) and (6, 3) (6.25 and
/// 3.13, unmoved). A vertical-brake drag from (1, 1), drawn in (1, 1, 2, 2), to the corner (12,
/// 114), drawn in (11, 113, 2, 2), inward (12, 118, 1, 1) (117.71 .. 119.79 down), leaves (DA-3b)
/// from (2, 2) to the corner (12, 118) (114 goes to 119, 118.75 up, and moves one back), its brake
/// `round_half_up(100 · 25/24)` = 104 (104.17) above it, at (12, 14). A drag with a pause and a
/// brake from (1, 1) to the end (1209, 360), drawn in (1209, 359, 2, 3), inward (1261, 374, 1, 3)
/// (1260.005 .. 1262.09 across, 373.96 .. 377.08 down), braked to (1279, 360): the end goes to
/// (1260, 375) and moves one forward to (1261, 375); its cross of 70 is 73 (72.95), so the brake's
/// end would lie at 1334, one past the frame, while (1279, 360) lies in the base: it goes to the
/// frame's last column, (1333, 375). Braked to (1280, 360), outside the base, it is out of bounds.
#[test]
fn nearest_points_on_the_edges_and_corners_of_their_box_on_1334x750_go_into_its_device_box() {
    let map = map(BASE, (1334, 750));
    assert_eq!(map.kind(), DisplayMapKind::Scale);
    assert_eq!((map.scale().num(), map.scale().den()), (667, 640));
    assert_eq!(
        (map.height_scale().num(), map.height_scale().den()),
        (25, 24)
    );
    assert_eq!(map.admit_input(&tap(640, 360)), Ok(()));
    let low = rect(1, 1, 2, 2);
    let high = rect(11, 11, 2, 2);
    assert_eq!(map.map_input_box(low, None), Ok(rect(2, 2, 1, 1)));
    assert_eq!(map.map_input_box(high, None), Ok(rect(12, 12, 1, 1)));
    for (input_box, device) in [(low, (2, 2)), (high, (12, 12))] {
        for x in input_box.x..input_box.right() {
            for y in input_box.y..input_box.bottom() {
                assert_eq!(
                    sent(&map, &tap(x, y), &[input_box]),
                    Ok(tap(device.0, device.1)),
                    "({x}, {y}) of {input_box:?}"
                );
            }
        }
    }
    let corner = rect(1270, 710, 10, 10);
    assert_eq!(map.map_input_box(corner, None), Ok(rect(1324, 740, 10, 10)));
    assert_eq!(sent(&map, &tap(1279, 719), &[corner]), Ok(tap(1333, 749)));
    assert_eq!(sent(&map, &tap(1270, 710), &[corner]), Ok(tap(1324, 740)));
    assert_eq!(
        map.send_input(&tap(1, 1), &[low], Some(extent(1334, 750))),
        Ok(tap(2, 2))
    );
    assert_eq!(
        sent(&map, &tap(3, 1), &[low]),
        Err(InputMapError::OutOfBounds)
    );
    assert_eq!(
        sent(&map, &tap(0, 1), &[low]),
        Err(InputMapError::OutOfBounds)
    );
    assert_eq!(sent(&map, &tap(1, 1), &[rect(1, 1, 1, 1)]), Ok(tap(1, 1)));
    assert_collapsed(
        sent(&map, &tap(1, 1), &[rect(1, 1, 0, 1)]),
        (1334, 750),
        BASE,
    );

    let path = |box_rect: (i64, i64, i64, i64), points: [(i64, i64); 3]| {
        InputAction::SingleTouchPathDragV1 {
            box_x: coordinate(box_rect.0),
            box_y: coordinate(box_rect.1),
            box_width: coordinate(box_rect.2),
            box_height: coordinate(box_rect.3),
            points: points
                .into_iter()
                .map(|(x, y)| InputPathPoint {
                    x: coordinate(x),
                    y: coordinate(y),
                })
                .collect(),
            segment_duration_ms: vec![200, 200],
            corner_hold_ms: 40,
        }
    };
    assert_eq!(
        sent(&map, &path((1, 1, 12, 12), [(1, 1), (12, 12), (6, 3)]), &[]),
        Ok(path((2, 2, 11, 11), [(2, 2), (12, 12), (6, 3)]))
    );

    let corner_box = rect(11, 113, 2, 2);
    assert_eq!(map.map_input_box(corner_box, None), Ok(rect(12, 118, 1, 1)));
    assert_eq!(
        sent(&map, &vertical((1, 1), (12, 114), 100), &[low, corner_box]),
        Ok(vertical_sent((2, 2), (12, 118), (12, 14)))
    );

    let end_box = rect(1209, 359, 2, 3);
    assert_eq!(map.map_input_box(end_box, None), Ok(rect(1261, 374, 1, 3)));
    assert_eq!(
        sent(
            &map,
            &held((1, 1), (1209, 360), (1279, 360)),
            &[low, end_box]
        ),
        Ok(held((2, 2), (1261, 375), (1333, 375)))
    );
    assert_eq!(
        sent(
            &map,
            &held((1, 1), (1209, 360), (1280, 360)),
            &[low, end_box]
        ),
        Err(InputMapError::OutOfBounds)
    );
}

/// Test 2, the scales whose double is whole: nothing moves, every result is the one before. Over an
/// 8x4 base at 1, 3/2, 2, 5/2, 3, 7/2 and 4 the input side sends, and by hand:
/// - every point drawn in no box is sent at `round_half_up(v · s)`, inside the frame;
/// - every point of every box is sent at `round_half_up(v · s)`, which lies in the box's inward
///   device box `⌈a · s⌉ .. ⌊b · s⌋`;
/// - every drag with a pause and a brake pressed at (0, 0) in (0, 0, 1, 1), its end drawn at every
///   point of every box and braked to every point of the base, is sent with its end there and its
///   brake's end that plus `round_half_up(|d| · s)` with the sign of `d` on each axis, inside the
///   frame;
/// - every vertical-brake drag pressed at (0, 0) in (0, 0, 1, 1), its corner drawn at every point
///   of every box at least its brake (1, 2 or 3) below the top, is sent with its corner there and
///   its brake's end `round_half_up(brake · s)` straight above, inside the frame: as it was made at
///   1, as a drag with a pause and a brake at every other scale (DA-3b).
#[test]
fn nearest_under_a_scale_whose_double_is_whole_every_point_is_sent_as_before() {
    for (num, den) in [(1, 1), (3, 2), (2, 1), (5, 2), (3, 1), (7, 2), (4, 1)] {
        let frame = (8 * num / den, 4 * num / den);
        let map = map((8, 4), frame);
        let (n, d) = (i64::from(num), i64::from(den));
        let (width, height) = (i64::from(frame.0), i64::from(frame.1));
        let in_frame = |(x, y): (i64, i64)| (0..width).contains(&x) && (0..height).contains(&y);
        assert_eq!(map.admit_input(&tap(0, 0)), Ok(()), "{num}/{den}");
        for x in 0..8 {
            for y in 0..4 {
                let device = (nearest(x, n, d), nearest(y, n, d));
                assert!(in_frame(device), "{num}/{den}: ({x}, {y}) by hand");
                assert_eq!(
                    sent(&map, &tap(x, y), &[]),
                    Ok(tap(device.0, device.1)),
                    "{num}/{den}: ({x}, {y})"
                );
            }
        }
        let press = rect(0, 0, 1, 1);
        for (input_box, points) in every_box(8, 4) {
            let (left, top) = (up(input_box.x, n, d), up(input_box.y, n, d));
            let (right, bottom) = (
                down(input_box.right(), n, d),
                down(input_box.bottom(), n, d),
            );
            for (x, y) in points {
                let device = (nearest(x, n, d), nearest(y, n, d));
                assert!(
                    (left..right).contains(&device.0) && (top..bottom).contains(&device.1),
                    "{num}/{den}: ({x}, {y}) of {input_box:?} by hand"
                );
                assert_eq!(
                    sent(&map, &tap(x, y), &[input_box]),
                    Ok(tap(device.0, device.1)),
                    "{num}/{den}: ({x}, {y}) of {input_box:?}"
                );
                for brake_x in 0..8 {
                    for brake_y in 0..4 {
                        let brake = (
                            device.0 + length(brake_x - x, n, d),
                            device.1 + length(brake_y - y, n, d),
                        );
                        assert!(in_frame(brake), "{num}/{den}: {brake:?} by hand");
                        assert_eq!(
                            sent(
                                &map,
                                &held((0, 0), (x, y), (brake_x, brake_y)),
                                &[press, input_box]
                            ),
                            Ok(held((0, 0), device, brake)),
                            "{num}/{den}: ({x}, {y}) of {input_box:?} to ({brake_x}, {brake_y})"
                        );
                    }
                }
                for brake in (1..=3).filter(|brake| *brake <= y) {
                    let end = (device.0, device.1 - nearest(brake, n, d));
                    assert!(in_frame(end), "{num}/{den}: {end:?} by hand");
                    let expected = if num == den {
                        vertical((0, 0), device, brake)
                    } else {
                        vertical_sent((0, 0), device, end)
                    };
                    assert_eq!(
                        sent(&map, &vertical((0, 0), (x, y), brake), &[press, input_box]),
                        Ok(expected),
                        "{num}/{den}: ({x}, {y}) of {input_box:?}, brake {brake}"
                    );
                }
            }
        }
    }
}

/// Test 3, every other pure scale: the input side sends, and a point moves at most one device pixel
/// along each axis, into its device box. Over a small base at 4/3 (6x3), 5/4 (8x4), 8/5 (10x5)
/// and 9/4 (8x4), every point of every box is sent at the device box's pixel nearest to
/// `round_half_up(v · s)` (by hand: that value held to `⌈a · s⌉ .. ⌊b · s⌋ − 1` on each axis),
/// which lies within one of it, and some point moves; a box without a whole device pixel inward on
/// an axis has there the one pixel holding the centre of its exact range (Workflow #392 DA-2b-B fix
/// round 1, the coordinator's ruling replacing DA-NEAREST's `collapsed`; below 2 some box does). At
/// 5/4, every drag with a pause and a brake pressed at (0, 0) in (0, 0, 1, 1), its
/// end drawn at every point of every box and braked to every point of the
/// base, is sent with its brake's end at the frame's pixel nearest to the end sent plus
/// `round_half_up(|d| · s)` with the sign of `d`, which lies within one of it, and some brake's end
/// moves. On 1334x750 and 1366x768 against 1280x720 (683/640 across and 16/15 down for the
/// second), every interval of the base up to 8 pixels long on each axis, as a box one pixel thick
/// on the other axis at 0 (inward 0 .. 1 there), is sent the same way, and some point moves.
#[test]
fn nearest_under_any_other_scale_a_point_moves_at_most_one_pixel_into_its_device_box() {
    for (base, num, den) in [
        ((6, 3), 4, 3),
        ((8, 4), 5, 4),
        ((10, 5), 8, 5),
        ((8, 4), 9, 4),
    ] {
        let frame = (base.0 * num / den, base.1 * num / den);
        let map = map(base, frame);
        assert_eq!(map.kind(), DisplayMapKind::Scale, "{num}/{den}");
        assert_eq!(map.admit_input(&tap(0, 0)), Ok(()), "{num}/{den}");
        let (n, d) = (i64::from(num), i64::from(den));
        let mut moved = 0_usize;
        let mut brakes_moved = 0_usize;
        let mut centred = 0_usize;
        for (input_box, points) in every_box(i64::from(base.0), i64::from(base.1)) {
            let (left, right, across) = device_span(input_box.x, input_box.right(), n, d);
            let (top, bottom, down_axis) = device_span(input_box.y, input_box.bottom(), n, d);
            centred += usize::from(across || down_axis);
            for (x, y) in points {
                let rounded = (nearest(x, n, d), nearest(y, n, d));
                let kept = (
                    rounded.0.clamp(left, right - 1),
                    rounded.1.clamp(top, bottom - 1),
                );
                assert!(
                    (kept.0 - rounded.0).abs() <= 1 && (kept.1 - rounded.1).abs() <= 1,
                    "{num}/{den}: ({x}, {y}) of {input_box:?} by hand"
                );
                moved += usize::from(kept != rounded);
                assert_eq!(
                    sent(&map, &tap(x, y), &[input_box]),
                    Ok(tap(kept.0, kept.1)),
                    "{num}/{den}: ({x}, {y}) of {input_box:?}"
                );
                if (num, den) != (5, 4) {
                    continue;
                }
                for brake_x in 0..i64::from(base.0) {
                    for brake_y in 0..i64::from(base.1) {
                        let rounded = (
                            kept.0 + length(brake_x - x, n, d),
                            kept.1 + length(brake_y - y, n, d),
                        );
                        let brake = (
                            rounded.0.clamp(0, i64::from(frame.0) - 1),
                            rounded.1.clamp(0, i64::from(frame.1) - 1),
                        );
                        assert!(
                            (brake.0 - rounded.0).abs() <= 1 && (brake.1 - rounded.1).abs() <= 1,
                            "5/4: {rounded:?} by hand"
                        );
                        brakes_moved += usize::from(brake != rounded);
                        assert_eq!(
                            sent(
                                &map,
                                &held((0, 0), (x, y), (brake_x, brake_y)),
                                &[rect(0, 0, 1, 1), input_box]
                            ),
                            Ok(held((0, 0), kept, brake)),
                            "5/4: ({x}, {y}) of {input_box:?} to ({brake_x}, {brake_y})"
                        );
                    }
                }
            }
        }
        assert!(moved > 0, "{num}/{den}: some point moves");
        if (num, den) == (5, 4) {
            assert!(brakes_moved > 0, "5/4: some brake's end moves");
        }
        // Workflow #392 DA-2b-B fix round 1: below 2 some box keeps no whole pixel inward and
        // takes its centre's (at 9/4 every box keeps one).
        assert_eq!(
            centred > 0,
            num < 2 * den,
            "{num}/{den}: boxes at their centre's pixel"
        );
    }
    for (frame, across, down_axis) in [
        ((1334, 750), (667, 640), (25, 24)),
        ((1366, 768), (683, 640), (16, 15)),
    ] {
        let map = map(BASE, frame);
        assert_eq!(map.admit_input(&tap(0, 0)), Ok(()), "{frame:?}");
        let mut moved = 0_usize;
        let mut centred = 0_usize;
        for (is_across, length_of_axis, (num, den)) in [
            (true, i64::from(BASE.0), across),
            (false, i64::from(BASE.1), down_axis),
        ] {
            for start in 0..length_of_axis {
                for end in start + 1..=(start + 8).min(length_of_axis) {
                    let input_box = if is_across {
                        rect(start, 0, end - start, 1)
                    } else {
                        rect(0, start, 1, end - start)
                    };
                    let (low, high, centre) = device_span(start, end, num, den);
                    centred += usize::from(centre);
                    let at = |v: i64| if is_across { tap(v, 0) } else { tap(0, v) };
                    for v in start..end {
                        let rounded = nearest(v, num, den);
                        let kept = rounded.clamp(low, high - 1);
                        assert!(
                            (kept - rounded).abs() <= 1,
                            "{frame:?}: {v} of {start}..{end} by hand"
                        );
                        moved += usize::from(kept != rounded);
                        assert_eq!(
                            sent(&map, &at(v), &[input_box]),
                            Ok(at(kept)),
                            "{frame:?}: {v} of {input_box:?}"
                        );
                    }
                }
            }
        }
        assert!(moved > 0, "{frame:?}: some point moves");
        assert!(centred > 0, "{frame:?}: some box at its centre's pixel");
    }
}
