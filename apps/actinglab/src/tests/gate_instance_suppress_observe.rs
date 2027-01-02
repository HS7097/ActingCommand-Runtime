// SPDX-License-Identifier: AGPL-3.0-only

// What an author sees of the suppression of a layout's instance rectangles on one screen (since
// 0.12.206; contracts/candidate-projection.md, "Generation"; contracts/contained-page-observation.md,
// "How many matches a layout left out"): offline `observe` of a page names, for each of its projected
// layouts that declares `instance_suppress_iou_milli`, how many anchor matches that left out, 0 among
// them, in `candidate_suppression`; an answer over layouts that do not declare it has no such member.
//
// Every expected value comes from those lines and the fixture. The package is `gate_lab_b2`'s, its
// frames 64 x 32, with a template of 8 x 6 px noise, the row's marker, and one `repeated_anchor`
// layout over it whose instances are 40 x 8. The frame shows two rows, the marker at (4, 8) and
// (4, 20), and the first row's marker once more at (22, 8): the two instances of the first row share
// 22 of 58 columns, 379 thousandths, and no other two share a pixel.

use super::*;

const WIDTH: u32 = 64;
const HEIGHT: u32 = 32;
const LAYOUT: &str = "layout/rows";
const MARKS: [(u32, u32); 3] = [(4, 8), (22, 8), (4, 20)];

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

/// The entry page with the three markers.
fn screen() -> Vec<u8> {
    png(WIDTH, HEIGHT, |x, y| match (x, y) {
        (0, 0) => ENTRY,
        (1, 0) => BUTTON,
        _ => MARKS
            .iter()
            .find(|(left, top)| (*left..left + 8).contains(&x) && (*top..top + 6).contains(&y))
            .map_or([30, 31, 32], |(left, top)| noise(x - left, y - top)),
    })
}

/// The package, its layout declaring the member when given.
fn package(instance_suppress: Option<u16>) -> Vec<u8> {
    let space = json!({"width": WIDTH, "height": HEIGHT});
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let mut layout = json!({
        "id": LAYOUT, "page_id": ENTRY_PAGE, "kind": "repeated_anchor",
        "anchor": "ui/row", "max_instances": 4, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 40, "height": 8},
        "click": {"x": 2, "y": 1, "width": 4, "height": 4},
        "features": [{"name": "match", "value": "anchor_milli"}]
    });
    if let Some(milli) = instance_suppress {
        layout["instance_suppress_iou_milli"] = json!(milli);
    }
    let documents = [
        (
            "control.json",
            json!({"game": "neutral", "server": "test", "entry_task_id": "task"}),
        ),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        (
            "resources/operations/task/task.json",
            json!({
                "schema_version": "0.6",
                "task_id": "task",
                "game": "neutral",
                "server_scope": ["test"],
                "goal": "neutral fixture",
                "coordinate_space": space,
                "entry_page": "entry_page",
                "target_page": "page_a",
                "operations": [{
                    "id": "press_button",
                    "purpose": "neutral fixture",
                    "from": "entry_page",
                    "to": "page_a",
                    "click": {"kind": "point", "x": 1, "y": 0},
                    "guard": {
                        "page_id": "entry_page",
                        "target_id": "ui/button",
                        "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                        "color_probe": "ui/button"
                    }
                }]
            }),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            json!({
                "schema_version": "0.7",
                "game": "neutral",
                "server": "test",
                "coordinate_space": space,
                "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
                "targets": [
                    colour("page/entry_page", 0, ENTRY),
                    colour("page/page_a", 0, PAGE_A),
                    colour("ui/button", 1, BUTTON),
                    {"type": "template", "id": "ui/row", "template_path": "assets/row.png",
                     "region": "full_frame", "threshold": 0.95}
                ],
                "candidate_layouts": [layout]
            }),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json!({"schema_version": "0.3", "pages": [
                {"id": ENTRY_PAGE, "required": ["page/entry_page"]},
                {"id": "neutral/page_a", "required": ["page/page_a"]}
            ]}),
        ),
        (
            "resources/navigation/neutral.test.navigation.json",
            json!({
                "schema_version": "0.3",
                "game": "neutral",
                "server": "test",
                "navigation": [{
                    "id": "open_page_a",
                    "from_page": ENTRY_PAGE,
                    "to_page": "neutral/page_a",
                    "click": {"kind": "rect", "x": 1, "y": 0, "width": 1, "height": 1}
                }],
                "destructive_actions": []
            }),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, document) in documents {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&document).expect("JSON"))
            .expect("zip bytes");
    }
    zip.start_file("resources/assets/row.png", options)
        .expect("zip entry");
    zip.write_all(&png(8, 6, noise)).expect("zip bytes");
    zip.finish().expect("finish zip").into_inner()
}

// At 300 the repeated marker is no candidate and the answer names one match left out; at 500 the
// three are candidates and it names 0; without the member the three are candidates and the answer
// has no such member.
#[test]
fn instance_suppress_offline_observe_names_how_many_matches_a_layout_left_out() {
    let context = Isolated::new();
    let scene = context.files.path().join("screen.png");
    fs::write(&scene, screen()).unwrap();
    let scene = scene.display().to_string();
    for (member, candidates, left_out) in [
        (Some(300), 2, Some(1)),
        (Some(500), 3, Some(0)),
        (None, 3, None),
    ] {
        let case = format!("instance_suppress_iou_milli {member:?}");
        let path = context.files.path().join("rows.zip");
        fs::write(&path, package(member)).unwrap();
        let observed = data(
            &run_on_scenes(
                &["--verbose", "observe"],
                &[scene.as_str()],
                &path.display().to_string(),
            ),
            &case,
        );
        assert_eq!(observed["page"], ENTRY_PAGE, "{case}: {observed}");
        let projection = &observed["candidate_evidence"][0];
        assert_eq!(projection["layout_id"], LAYOUT, "{case}: {observed}");
        assert_eq!(
            projection["candidates"].as_array().map(Vec::len),
            Some(candidates),
            "{case}: {observed}"
        );
        assert_eq!(
            observed.get("candidate_suppression").cloned(),
            left_out
                .map(|count: u32| json!([{"layout_id": LAYOUT, "suppressed_instances": count}])),
            "{case}: {observed}"
        );
    }
}
