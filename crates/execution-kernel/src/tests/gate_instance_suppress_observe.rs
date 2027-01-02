// SPDX-License-Identifier: AGPL-3.0-only

// What an online observation says of the suppression of a layout's instance rectangles (since
// 0.12.206; contracts/candidate-projection.md, "Generation"; contracts/contained-page-observation.md,
// "How many matches a layout left out"): the `candidate_projection` row of a layout that declares
// `instance_suppress_iou_milli` gives how many anchor matches that left out, `suppressed_instances`,
// 0 among them, in the public collection and the controlled one alike; the row of a layout that does
// not declare it has no such member.
//
// Every expected value comes from those lines and the fixture. The package is `gate_411_a21`'s one
// page with a template, the row's marker, 8 x 6 px of noise, and one `repeated_anchor` layout over
// it, its instances 40 x 8. The frame shows the marker at (4, 8) and once more at (22, 8): the two
// instances share 22 of 58 columns, 379 thousandths.

use super::*;

const LAYOUT: &str = "layout/rows";
const MARKS: [(u32, u32); 2] = [(4, 8), (22, 8)];

/// Deterministic pixel noise: a shifted copy of it correlates with it near zero.
fn noise(x: u32, y: u32) -> [u8; 3] {
    let mut state = u64::from(y * 64 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491;
    let mut next = || {
        state ^= state >> 33;
        state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
        state ^= state >> 33;
        (state & 0xff) as u8
    };
    [next(), next(), next()]
}

fn png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.extend(pixel(x, y));
        }
    }
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
    .encode_png_fast()
    .expect("fixture PNG")
}

/// The page's mark at (0, 0) and the two markers.
fn screen() -> Vec<u8> {
    png(WIDTH, HEIGHT, |x, y| {
        if (x, y) == (0, 0) {
            return MARK;
        }
        MARKS
            .iter()
            .find(|(left, top)| (*left..left + 8).contains(&x) && (*top..top + 6).contains(&y))
            .map_or(BACKGROUND, |(left, top)| noise(x - left, y - top))
    })
}

/// The package, its layout declaring the member when given.
fn rows_package(instance_suppress: Option<u16>) -> Vec<u8> {
    let mut layout = json!({
        "id": LAYOUT, "page_id": "page_a", "kind": "repeated_anchor",
        "anchor": "ui/row", "max_instances": 4, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 40, "height": 8},
        "click": {"x": 2, "y": 1, "width": 4, "height": 4},
        "features": [{"name": "match", "value": "anchor_milli"}]
    });
    if let Some(milli) = instance_suppress {
        layout["instance_suppress_iou_milli"] = json!(milli);
    }
    zip_entries(&[
        (
            "control.json",
            json_bytes(json!({
                "game": "neutral",
                "server": "test",
                "package_id": "neutral.observation",
                "entry_task_id": "task"
            })),
        ),
        (
            "resources/manifest.json",
            json_bytes(json!({"entry_task_id": "task"})),
        ),
        (
            "resources/operations/task/task.json",
            json_bytes(json!({"task_id": "task"})),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            json_bytes(json!({
                "schema_version": "0.7",
                "game": "neutral",
                "server": "test",
                "coordinate_space": {"width": WIDTH, "height": HEIGHT},
                "defaults": {"match_metric": "ccoeff_normed"},
                "targets": [
                    color(PAGE_A_MARK, 0, 0, MARK),
                    {"type": "template", "id": "ui/row",
                     "template_path": "recognition/assets/row.png",
                     "region": "full_frame", "threshold": 0.95}
                ],
                "candidate_layouts": [layout]
            })),
        ),
        ("resources/recognition/assets/row.png", png(8, 6, noise)),
        (
            "resources/recognition/neutral.test.pages.json",
            json_bytes(json!({"schema_version": "0.6",
                              "pages": [{"id": "page_a", "required": [PAGE_A_MARK]}]})),
        ),
        (
            "resources/navigation/neutral.test.navigation.json",
            json_bytes(json!({"navigation": []})),
        ),
    ])
}

// At 300 the repeated marker is no candidate and the row names one match left out; at 500 both are
// candidates and it names 0; without the member both are candidates and the row has no such member.
#[test]
fn instance_suppress_an_online_observation_names_how_many_matches_a_layout_left_out() {
    for (member, candidates, left_out) in [
        (Some(300), 1, Some(1)),
        (Some(500), 2, Some(0)),
        (None, 2, None),
    ] {
        let observation = PreparedPageObservation::load("node.a", &rows_package(member), &[], None)
            .unwrap_or_else(|error| {
                panic!(
                    "{member:?}: the package is admitted: {error} ({})",
                    error.cause()
                )
            });
        let evaluated = observation
            .evaluate(
                &screen(),
                FrameIdentity {
                    kind: FrameKind::Rgb8,
                    sha256: "0".repeat(64),
                    width: WIDTH,
                    height: HEIGHT,
                },
            )
            .unwrap_or_else(|error| panic!("{member:?}: observation: {error} ({})", error.cause()));
        assert_eq!(
            evaluated.status,
            PageObservationStatus::Recognized,
            "{member:?}"
        );
        for facts in [&evaluated.private_facts, &evaluated.facts] {
            let rows = rows_of(facts, "candidate_projection");
            let [row] = rows.as_slice() else {
                panic!("{member:?}: one projection: {:?}", kinds(facts));
            };
            assert_eq!(
                row["projection"]["candidates"].as_array().map(Vec::len),
                Some(candidates),
                "{member:?}: {row}"
            );
            assert_eq!(
                row.get("suppressed_instances").cloned(),
                left_out.map(|count: u32| json!(count)),
                "{member:?}: {row}"
            );
        }
    }
}
