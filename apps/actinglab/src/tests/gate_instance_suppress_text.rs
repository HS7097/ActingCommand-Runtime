// SPDX-License-Identifier: AGPL-3.0-only

// What `package list-check` prints for a person of the suppression of a layout's instance rectangles
// (since 0.12.206; contracts/resource-readings.md, "List readings", "Offline"): over a layout that
// declares `instance_suppress_iou_milli`, one line of how many anchor matches that left out of each
// viewport, 0 among them, the numbers of the answer's `viewports`; over a layout that does not
// declare it no such line.
//
// Every expected value comes from that line and the fixture. The package and the screen are
// `gate_503_list_a3`'s, the instances 40 px wide here: four cards, the first one's marker once more
// 18 px to its right, where there is no name to read. The two instances of the first card share 22 of
// 58 columns, 379 thousandths; those of two cards lie in rows of their own.

use super::*;

/// The line's words before its counts.
const LEFT_OUT: &str = "  anchor matches left out by instance_suppress_iou_milli: ";

/// The cards' layout with instances 40 px wide, declaring the member when given.
fn wide_layout(instance_suppress: Option<u16>) -> Value {
    let mut layout = card_layout();
    layout["instance_rect"]["width"] = json!(40);
    if let Some(milli) = instance_suppress {
        layout["instance_suppress_iou_milli"] = json!(milli);
    }
    layout
}

/// The screen with the first card's marker once more, 18 px to its right, where `doubled`.
fn screen(doubled: bool) -> Vec<u8> {
    let names = [ALPHA, ZULU, MISREAD_CHARLIE, YANKEE];
    let mut pixels = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let again = doubled && (10..16).contains(&y) && (22..30).contains(&x);
            pixels.extend(if again {
                noise(x - 22, y - 10)
            } else {
                pixel(&names, x, y)
            });
        }
    }
    frame(WIDTH, HEIGHT, pixels)
        .encode_png_fast()
        .expect("screen PNG")
}

// `read_members` over the layout at 300 is whole with the repeated marker, its four cards read, and
// its text says 1 match left out of viewport 0; without the repeated marker it says 0; without the
// member the same screen prints no such line, and neither does the answer hold a count.
#[test]
fn instance_suppress_the_list_check_prints_how_many_matches_were_left_out_of_each_viewport() {
    for (member, doubled, line) in [
        (Some(300), true, Some("1 in viewport 0")),
        (Some(300), false, Some("0 in viewport 0")),
        (None, false, None),
    ] {
        let case = format!("member {member:?}, doubled {doubled}");
        let fixture = written_over(&wide_layout(member), &screen(doubled));
        let answer = check(&fixture, Some("read_members"))
            .unwrap_or_else(|error| panic!("{case}: the check answers: {error:?}"));
        let step = &answer["steps"][0];
        assert_eq!(step["summary"]["positions"], 4, "{case}: {answer}");
        assert_eq!(
            step["viewports"][0].get("suppressed_instances").is_some(),
            member.is_some(),
            "{case}: {answer}"
        );
        let text = text_of(Ok(answer));
        let printed = text
            .lines()
            .filter_map(|printed| printed.strip_prefix(LEFT_OUT))
            .collect::<Vec<_>>();
        assert_eq!(
            printed,
            line.into_iter().collect::<Vec<_>>(),
            "{case}: {text}"
        );
    }
}
