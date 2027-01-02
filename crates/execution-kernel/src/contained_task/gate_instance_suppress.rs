// SPDX-License-Identifier: AGPL-3.0-only

// The suppression of a layout's instance rectangles over a scanned list (since 0.12.206; `package`
// revision 60; contracts/candidate-projection.md, "Generation"; contracts/resource-readings.md,
// "List readings", "Offline"): a scan settles on the instances the projection numbers, so a repeated
// match that the layout's `instance_suppress_iou_milli` leaves out, on one capture and not on the
// next, neither keeps the list from settling nor is a card of it; each viewport of the dry run says
// how many it left out.
//
// Every expected value comes from those rules and the fixtures, never from the code. The list is
// `gate_503_list_d`'s: sixteen cards of one marker each, `max_instances` 16, two settled captures of
// one viewport. Its instances are 40 px wide here, and a doubled capture shows one card's marker a
// second time, 18 px right of it: the two markers, 8 px wide, do not touch, and their instances
// share 22 of 58 columns, 379 thousandths. Where the second marker stands there is no name to read.
// The gate reads no clock.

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
