// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.200 (`contracts/display-adapter.md` section 5, "The far edges"): a box that is legal
//! in the scale frame stays legal on the device. The scale frame's sides are the device frame's
//! divided by the factor to the nearest pixel; where that rounds up, a box at the right or the
//! bottom edge mapped past the device frame, its evidence was refused by the ledger's content check
//! and a one-pixel input box there could take a pixel the frame has not. Every expected value is
//! worked out here by hand from the rounding table, never by the code under test; the sizes and
//! the factors are neutral examples.

use super::*;

fn extent(width: u32, height: u32) -> CaptureExtent {
    CaptureExtent::new(width, height).expect("a test extent has two positive sides")
}

fn rect(x: i64, y: i64, width: i64, height: i64) -> Rect {
    Rect::new(x, y, width, height)
}

/// The map of a frame that is its own logical display, uncropped and upright, for a package of
/// `base` size under a rule by the factor `milli` thousandths, the anchors on the screen.
fn by_factor(base: (u32, u32), frame: (u32, u32), milli: u32) -> DisplayMap {
    let observation = DisplayObservation {
        frame: extent(frame.0, frame.1),
        display: extent(frame.0, frame.1),
        rotation: Some(CaptureRotation::R0),
        crop: None,
        insets: None,
    };
    let rule = DisplayRule {
        scale_by: DisplayScaleBy::Factor,
        scale_area: DisplayArea::Screen,
        anchor_area: DisplayArea::Screen,
        factor: Some(Scale::from_milli(milli)),
    };
    DisplayMap::build(extent(base.0, base.1), observation, Some(rule))
        .unwrap_or_else(|error| panic!("{milli} on {frame:?}: {error:?}"))
}

fn coordinate(value: i64) -> i32 {
    i32::try_from(value).expect("a test coordinate")
}

fn tap(x: i64, y: i64) -> InputAction {
    InputAction::Tap {
        x: coordinate(x),
        y: coordinate(y),
    }
}

/// `⌈v · milli / 1000⌉` for `v ≥ 0`.
fn up(value: i64, milli: i64) -> i64 {
    (value * milli + 999) / 1000
}

/// `⌊v · milli / 1000⌋` for `v ≥ 0`.
fn down(value: i64, milli: i64) -> i64 {
    value * milli / 1000
}

/// On 2400x1080 against 1280x720, where a side divided by the factor is rounded up, a box at that
/// far edge ends with the frame, as evidence and as an input box:
/// - by 1734 the height 622.84 is 623 rows, 1080.28 of the device: (0, 613, 40, 10) is evidence
///   (0, 1062, 70, 18), not 19 high, and the input box (0, 1063, 69, 17), as before;
/// - by 1733 the width 1384.88 is 1385 columns, 2400.21: (1375, 100, 10, 10) is evidence
///   (2382, 173, 18, 18), not 19 wide, and the input box (2383, 174, 17, 16), as before;
/// - by 1920 the height 562.5 is 563 rows, 1080.96: the last row's (600, 562, 1, 1) is evidence
///   (1152, 1079, 2, 1), and the input box (1152, 1079, 1, 1), where its centre (1080 exactly) lies
///   in no row of the frame;
/// - by 2300 the height 469.57 is 470 rows, 1081: (0, 460, 40, 10) is (0, 1058, 92, 22) both ways,
///   not 23 high.
#[test]
fn far_edges_a_box_at_a_rounded_up_edge_ends_with_the_device_frame() {
    for (milli, scale_frame, scale_box, evidence, input) in [
        (
            1734,
            (1384, 623),
            rect(0, 613, 40, 10),
            rect(0, 1062, 70, 18),
            rect(0, 1063, 69, 17),
        ),
        (
            1733,
            (1385, 623),
            rect(1375, 100, 10, 10),
            rect(2382, 173, 18, 18),
            rect(2383, 174, 17, 16),
        ),
        (
            1920,
            (1250, 563),
            rect(600, 562, 1, 1),
            rect(1152, 1079, 2, 1),
            rect(1152, 1079, 1, 1),
        ),
        (
            2300,
            (1043, 470),
            rect(0, 460, 40, 10),
            rect(0, 1058, 92, 22),
            rect(0, 1058, 92, 22),
        ),
    ] {
        let map = by_factor((1280, 720), (2400, 1080), milli);
        assert_eq!(
            map.scale_frame_extent(),
            extent(scale_frame.0, scale_frame.1),
            "{milli}"
        );
        assert_eq!(map.device_evidence_box(scale_box), evidence, "{milli}");
        assert_eq!(map.device_input_box(scale_box), Ok(input), "{milli}");
    }
}

/// A box that leaves the scale frame is not brought back: its device box still ends past the
/// device frame, by its whole rounding on both axes, so that what checks it refuses it. By 1734 on
/// 2400x1080 (623 rows) one row too many, (0, 613, 40, 11), ends at ⌈1082.02⌉ = 1083, and one that
/// begins a column before the frame, (-1, 613, 41, 10), keeps its bottom 1081; by 1733 (1385
/// columns) a box within the frame across and past it down, (1375, 613, 10, 11), keeps its right
/// edge 2401 and its bottom ⌈1081.39⌉ = 1082.
#[test]
fn far_edges_a_box_that_leaves_the_scale_frame_is_not_brought_back() {
    for (milli, scale_box, evidence) in [
        (1734, rect(0, 613, 40, 11), rect(0, 1062, 70, 21)),
        (1734, rect(-1, 613, 41, 10), rect(-2, 1062, 72, 19)),
        (1733, rect(1375, 613, 10, 11), rect(2382, 1062, 19, 20)),
    ] {
        let map = by_factor((1280, 720), (2400, 1080), milli);
        assert_eq!(
            map.device_evidence_box(scale_box),
            evidence,
            "{milli} {scale_box:?}"
        );
    }
}

/// The inputs at the far edge, on 2400x1080 against 1280x720.
/// - By 1920 (1250x563, rooms -30 and -157) a tap drawn in the one-pixel box of the base's last row,
///   (640, 719, 1, 1), lands at (625, 562) and leaves at (1200, 1079), the frame's last row. Before
///   0.12.200 its box took the row 1080, past the frame, and the tap was out of bounds.
/// - By 2300 (1043x470, rooms -237 and -250) a path drag in (100, 700, 40, 20) lands at
///   (100, 450, 40, 20), its bottom the scale frame's own: its device box is (230, 1035, 92, 45),
///   ending with the frame (46 high before), its points as before: (100, 700) at (230, 1035),
///   (139, 719) at (320, 1079) (319.7 and 1078.7) and (120, 710) at (276, 1058).
#[test]
fn far_edges_an_input_at_the_far_edge_leaves_inside_the_device_frame() {
    let last_row = by_factor((1280, 720), (2400, 1080), 1920);
    let pixel = rect(640, 719, 1, 1);
    assert_eq!(
        last_row.send_input(&tap(640, 719), &[pixel], Some(extent(2400, 1080))),
        Ok(tap(1200, 1079))
    );

    let path = |(x, y, width, height): (i32, i32, i32, i32), points: [(i32, i32); 3]| {
        InputAction::SingleTouchPathDragV1 {
            box_x: x,
            box_y: y,
            box_width: width,
            box_height: height,
            points: points
                .into_iter()
                .map(|(x, y)| InputPathPoint { x, y })
                .collect(),
            segment_duration_ms: vec![200, 200],
            corner_hold_ms: 40,
        }
    };
    let twice = by_factor((1280, 720), (2400, 1080), 2300);
    assert_eq!(
        twice.send_input(
            &path((100, 700, 40, 20), [(100, 700), (139, 719), (120, 710)]),
            &[],
            Some(extent(2400, 1080))
        ),
        Ok(path(
            (230, 1035, 92, 45),
            [(230, 1035), (320, 1079), (276, 1058)]
        ))
    );
}

/// The invariant itself, over an 8x4 base on small frames by nine factors: every box of positive
/// size in the scale frame has its evidence box and its input box wholly in the device frame, each
/// the rounding table's (outward; inward, or the pixel of the centre where no whole one is left) cut
/// at the frame's far edges; every pixel of the scale frame is a pixel of the device frame; and a
/// tap drawn in a one-pixel box of the base is sent inside the frame or its box is `outside_frame`,
/// never out of bounds. Each of the three ways past the frame is met: an outward edge, an inward edge
/// (a factor of 2 and more) and a centre's pixel (a side divided by the factor at exactly a half).
#[test]
fn far_edges_every_box_of_the_scale_frame_stays_in_the_device_frame() {
    let (mut outward_past, mut inward_past, mut centre_past) = (0_usize, 0_usize, 0_usize);
    for milli in [1200, 1500, 1600, 1734, 1920, 2400, 2500, 3000, 3700] {
        for width in [9, 11, 13, 16] {
            for height in [5, 7, 9] {
                let map = by_factor((8, 4), (width, height), milli);
                let case = format!("{milli} on {width}x{height}");
                let factor = i64::from(milli);
                let (width, height) = (i64::from(width), i64::from(height));
                let side = |device: i64| (2 * device * 1000 + factor) / (2 * factor);
                let (columns, rows) = (side(width), side(height));
                assert_eq!(map.full_frame(), rect(0, 0, columns, rows), "{case}");

                // The spans of an axis of `count` scale-frame pixels on `device` pixels, by hand:
                // the span, its outward and its inward device span.
                let mut spans = |count: i64, device: i64| {
                    let mut spans = Vec::new();
                    for start in 0..count {
                        for end in start + 1..=count {
                            outward_past += usize::from(up(end, factor) > device);
                            inward_past += usize::from(down(end, factor) > device);
                            let outward = (down(start, factor), up(end, factor).min(device));
                            let (low, high) = (up(start, factor), down(end, factor).min(device));
                            let inward = if high > low {
                                (low, high)
                            } else {
                                let centre = (start + end) * factor / 2000;
                                centre_past += usize::from(centre >= device);
                                let pixel = centre.min(device - 1);
                                (pixel, pixel + 1)
                            };
                            for (from, to) in [outward, inward] {
                                assert!(
                                    (0..to).contains(&from) && to <= device,
                                    "{case}: {start}..{end} by hand"
                                );
                            }
                            spans.push(((start, end), outward, inward));
                        }
                    }
                    spans
                };
                let across = spans(columns, width);
                let down_axis = spans(rows, height);
                let boxed = |(left, right): (i64, i64), (top, bottom): (i64, i64)| {
                    rect(left, top, right - left, bottom - top)
                };
                for (x, x_outward, x_inward) in &across {
                    for (y, y_outward, y_inward) in &down_axis {
                        let scale_box = boxed(*x, *y);
                        assert_eq!(
                            map.device_evidence_box(scale_box),
                            boxed(*x_outward, *y_outward),
                            "{case}: {scale_box:?}"
                        );
                        assert_eq!(
                            map.device_input_box(scale_box),
                            Ok(boxed(*x_inward, *y_inward)),
                            "{case}: {scale_box:?}"
                        );
                    }
                }

                let in_frame = |x: i64, y: i64| (0..width).contains(&x) && (0..height).contains(&y);
                for x in 0..columns {
                    for y in 0..rows {
                        let device = map.device_point(Point::new(x, y));
                        assert!(in_frame(device.x, device.y), "{case}: ({x}, {y})");
                    }
                }
                for x in 0..8 {
                    for y in 0..4 {
                        match map.send_input(&tap(x, y), &[rect(x, y, 1, 1)], None) {
                            Ok(InputAction::Tap {
                                x: sent_x,
                                y: sent_y,
                            }) => assert!(
                                in_frame(i64::from(sent_x), i64::from(sent_y)),
                                "{case}: ({x}, {y}) sent at ({sent_x}, {sent_y})"
                            ),
                            Err(InputSendError::Unresolved(refused)) => assert_eq!(
                                refused.problem,
                                DisplayProblem::OutsideFrame,
                                "{case}: ({x}, {y})"
                            ),
                            other => panic!("{case}: ({x}, {y}): {other:?}"),
                        }
                    }
                }
            }
        }
    }
    assert!(outward_past > 0, "an outward edge past the frame");
    assert!(inward_past > 0, "an inward edge past the frame");
    assert!(centre_past > 0, "a centre's pixel past the frame");
}
