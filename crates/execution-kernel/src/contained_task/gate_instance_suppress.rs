// SPDX-License-Identifier: AGPL-3.0-only

// The suppression of a layout's instance rectangles over a scanned list (since 0.12.206; `package`
// revision 60; contracts/candidate-projection.md, "Generation"; contracts/resource-readings.md,
// "List readings", "Offline"): a scan settles on the instances the projection numbers, so a repeated
// match that the layout's `instance_suppress_iou_milli` leaves out, on one capture and not on the
// next, neither keeps the list from settling nor is a card of it, and one on a viewport and not on
// the next does not keep the next from being placed; each viewport of the dry run says how many it
// left out.
//
// Every expected value comes from those rules and the fixtures, never from the code. The list is
// `gate_503_list_d`'s: sixteen cards of one marker each, `max_instances` 16, two settled captures of
// one viewport (and, scrolled, its first fourteen cards on two). Its instances are 40 px wide here,
// and a doubled capture shows one card's marker a second time, 18 px right of it: the two markers,
// 8 px wide, do not touch, and their instances share 22 of 58 columns, 379 thousandths. Where the
// second marker stands there is no name to read. The gate reads no clock.

use super::*;

/// The card whose marker a doubled capture shows twice.
const DOUBLED: u32 = 3;

/// The cards' layout with instances 40 px wide, declaring the member when given.
fn wide_layout(instance_suppress: Option<u16>) -> Value {
    let mut layout = card_layout(Some(32));
    layout["instance_rect"]["width"] = json!(40);
    if let Some(milli) = instance_suppress {
        layout["instance_suppress_iou_milli"] = json!(milli);
    }
    layout
}

/// The list's one viewport with the marker of card [`DOUBLED`] once more, 18 px to its right.
fn doubled() -> Frame {
    let top = card_top(DOUBLED);
    let mut pixels = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let again = (top..top + 6).contains(&y) && (22..30).contains(&x);
            pixels.extend(if again {
                noise(x - 22, y - top)
            } else {
                pixel(x, y)
            });
        }
    }
    Frame::from_pixels(
        WIDTH,
        HEIGHT,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("saved frame")
}

/// The dry run of the list reading over the layout `layout` on `frames`.
fn read(layout: &Value, frames: Vec<Frame>) -> Result<ListReadingDryRun, ContainedTaskError> {
    let prepared = load(layout).unwrap_or_else(|error| panic!("the package is admitted: {error}"));
    dry_run_list_reading(&prepared, "read_members", frames)
}

// With the member at 300, a list whose two captures show the repeated marker both, only the second
// or only the first time settles on them and is read whole, its sixteen rows, nothing unread; the
// viewport, the second capture, says how many matches were left out of it.
#[test]
fn instance_suppress_a_marker_seen_twice_neither_unsettles_a_list_nor_is_a_card_of_it() {
    let layout = wide_layout(Some(300));
    for (case, frames, left_out) in [
        ("on both captures", vec![doubled(), doubled()], 1),
        ("on the second", vec![saved(), doubled()], 1),
        ("on the first", vec![doubled(), saved()], 0),
    ] {
        let read =
            read(&layout, frames).unwrap_or_else(|error| panic!("{case}: the list reads: {error}"));
        assert_eq!(
            read.list,
            Ok(ListReadingRows {
                rows: (0..CARDS).map(row).collect(),
                confidence_milli: 990,
            }),
            "{case}"
        );
        assert!(read.unknown.is_empty(), "{case}: {:?}", read.unknown);
        assert_eq!(
            read.viewports
                .iter()
                .map(|viewport| viewport.suppressed_instances)
                .collect::<Vec<_>>(),
            [Some(left_out)],
            "{case}"
        );
    }
}

// Without the member the repeated marker is a seventeenth instance, as before: the two captures that
// show it settle, and the viewport fails at the layout's sixteen. A list without the repeated marker
// reads as before, and its viewport's answer has no such member.
#[test]
fn instance_suppress_without_the_member_the_marker_seen_twice_is_an_instance_as_before() {
    let layout = wide_layout(None);
    let Err(error) = read(&layout, vec![doubled(), doubled()]) else {
        panic!("seventeen instances are within a budget of sixteen");
    };
    assert_eq!(
        error.code().as_str(),
        "candidate_projection_budget_exceeded",
        "{error}"
    );

    let plain = read(&layout, vec![saved(), saved()])
        .unwrap_or_else(|error| panic!("the list reads: {error}"));
    assert!(plain.list.is_ok(), "{:?}", plain.list);
    let viewport = serde_json::to_value(plain.viewports[0]).expect("the viewport's JSON");
    assert_eq!(viewport["tracked_instances"], json!(CARDS));
    assert!(viewport.get("suppressed_instances").is_none(), "{viewport}");
}

/// The cards of the list that is scrolled, the first ones: with one marker repeated they stay within
/// the layout's sixteen instances and 32 evaluations, so nothing but the alignment can refuse it.
const SCROLLED_CARDS: u32 = 14;
/// How far down the list its second viewport lies: two cards, a step of the scan's drag.
const SCROLLED_PX: u32 = 24;

/// A viewport of the scrolled list moved up by `offset` px: the list's start mark at offset 0 only,
/// its end mark elsewhere only; where `doubled`, the marker of card [`DOUBLED`] once more, 18 px to
/// its right.
fn scrolled(offset: u32, doubled: bool) -> Frame {
    let top = card_top(DOUBLED);
    let mut pixels = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let content = y + offset;
            let again = doubled && (top..top + 6).contains(&content) && (22..30).contains(&x);
            pixels.extend(if y == 0 && x < 4 {
                match x {
                    1 if offset != 0 => BACKGROUND,
                    2 if offset == 0 => BACKGROUND,
                    _ => pixel(x, 0),
                }
            } else if again {
                noise(x - 22, content - top)
            } else if content < card_top(SCROLLED_CARDS) {
                pixel(x, content)
            } else {
                BACKGROUND
            });
        }
    }
    Frame::from_pixels(
        WIDTH,
        HEIGHT,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("saved frame")
}

// The case it is for: the list is scrolled and its second viewport is placed by the cards it shares
// with the first, each of which must have its pair there. The repeated marker stands on one of the
// two viewports only, settled there. With the member at 300 the second viewport lies 24 px down the
// list and the fourteen cards are read whole, nothing unread, each viewport saying how many matches
// were left out of it; without the member the repeated match has no pair on the other viewport, and
// the scan fails to place the second one (`selection_scan_alignment_rejected`, viewport 1,
// `no_consistent_shift`, the twelve shared cards its best pairs), as before; without a repeated
// marker the same frames read whole without the member too.
#[test]
fn instance_suppress_a_marker_seen_twice_on_one_viewport_does_not_keep_the_next_from_its_place() {
    let frames = |first: bool, second: bool| {
        vec![
            scrolled(0, first),
            scrolled(0, first),
            scrolled(SCROLLED_PX, second),
            scrolled(SCROLLED_PX, second),
        ]
    };
    let whole = |case: &str, read: &ListReadingDryRun| {
        assert_eq!(
            read.list,
            Ok(ListReadingRows {
                rows: (0..SCROLLED_CARDS).map(row).collect(),
                confidence_milli: 990,
            }),
            "{case}"
        );
        assert!(read.unknown.is_empty(), "{case}: {:?}", read.unknown);
        assert_eq!(
            read.viewports
                .iter()
                .map(|viewport| viewport.content_offset_px)
                .collect::<Vec<_>>(),
            [0, i64::from(SCROLLED_PX)],
            "{case}"
        );
    };
    for (case, first, second, left_out) in [
        ("on the first viewport", true, false, [Some(1), Some(0)]),
        ("on the second viewport", false, true, [Some(0), Some(1)]),
    ] {
        let suppressed = read(&wide_layout(Some(300)), frames(first, second))
            .unwrap_or_else(|error| panic!("{case}: the list reads: {error}"));
        whole(case, &suppressed);
        assert_eq!(
            suppressed
                .viewports
                .iter()
                .map(|viewport| viewport.suppressed_instances)
                .collect::<Vec<_>>(),
            left_out,
            "{case}"
        );

        let Err(error) = read(&wide_layout(None), frames(first, second)) else {
            panic!("{case}: a match without its pair leaves the viewport its place");
        };
        assert_eq!(
            error.code().as_str(),
            "selection_scan_alignment_rejected",
            "{case}: {error}"
        );
        let outcome = error.outcome();
        for (key, expected) in [
            ("viewport_index", json!(1)),
            ("scan_alignment_failure", json!("no_consistent_shift")),
            ("count", json!(SCROLLED_CARDS - 2)),
        ] {
            assert_eq!(outcome.value(key), Some(&expected), "{case}: {key}");
        }
    }

    let plain = read(&wide_layout(None), frames(false, false))
        .unwrap_or_else(|error| panic!("without a repeated marker the list reads: {error}"));
    whole("without a repeated marker", &plain);
}
