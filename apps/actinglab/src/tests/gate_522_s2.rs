// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S2 (the coordinator's ruling of 12-14 on board #522; `contracts/display-adapter.md`
// sections 12 and 14): `actinglab layout probe` under a rule given and with the factor swept, and
// the offline readers of a saved frame under a rule given. A synthetic package whose base is
// 256x144 (16:9): its one page `neutral/shown` requires five template marks, `a` to `e` (8x8
// patterns of 2x2 cells), and its pack holds a sixth, `z`, drawn on no frame. Every template's
// search box is the recording's default box for a margin of 48, so its base place is read back. The
// frame is drawn on the 288x124 scale frame of the factor 3/2 (room 32 across, -20 down) in 2x2
// blocks and enlarged by nearest neighbour to 432x186, so the frame gate's one area average gives
// the drawing back exactly at that factor and no other scale frame's size: `a` stays at the start
// both ways, `b` moves by the centre across, `c` by the end both ways, `d` by the centre both ways,
// `e` by 26 across (the end less an inset of 6) and by the centre down.
// - `s2_t1_a_factor_given_measures_both_rooms_and_each_marks_place_both_ways` (1): with
//   `--factor-milli 1500` the answer names the rule, the factor 3/2, the 288x124 scale frame, the
//   rooms 32 and -20 and their places, and each mark's offsets, class and nearest place along each
//   axis with how far it is from it; with the anchors on the safe area (insets 6 left and right)
//   the places across start at 4 and the room is 24.
// - `s2_t2_the_sweep_finds_the_factor_within_a_fine_step_and_answers_at_it` (2): swept from 1490
//   to 1530 by 10 and by 1, judged by the page's required marks, the best lies within a fine step
//   of 1500 (the five factors whose scale frame is 288x124 score alike), qualified, the curve holds
//   every fine factor around it, and the answer is the rule's at the best.
// - `s2_t3_a_sweep_that_finds_nothing_qualified_says_so` (3): judged by `a` and `z`, over the
//   default range (the frame's height and width over the base's, 1291 to 1688), no candidate
//   qualifies and the best's score lies below the threshold; the answer is still given.
// - `s2_t4_without_the_new_options_the_answer_is_as_before` (4): the probe by height on the same
//   frame answers exactly the members it answered before, its marks without `across` and `down`.
// - `s2_t5_an_offline_reading_takes_a_rule_and_refuses_the_frame_without_one` (5): `current-page`
//   on the frame is refused `lab_scene_size_unsupported` (`layout_undeclared`) without a rule, and
//   with `--factor-milli 1500` finds the page, its `frame_coordinates` the scale frame's form and
//   its `display_rule` the rule.
// - `s2_t6_the_rules_options_are_refused_where_they_do_not_belong` (6): a factor outside 1000 to
//   8000 is `out_of_range`; the anchor area without a factor, a sweep option without `--sweep` and
//   `--sweep` with `--factor-milli` are `conflicting`; a sweep mark the pack does not hold is
//   refused before anything is searched.
// No Runtime, no device, no clock but the Lab's own: temporary files.

use super::*;
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab::LAB_RECORDING_DEFAULT_SEARCH_MARGIN;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

/// The package's base, its coordinate_space.
const BASE: (u32, u32) = (256, 144);
/// The scale frame of the factor 3/2 on the frame, and the frame itself.
const SCALE_FRAME: (u32, u32) = (288, 124);
const FRAME: (u32, u32) = (432, 186);
/// The gray of every pixel no mark covers.
const BACKGROUND: u8 = 128;
/// Every template mark's threshold (the pack's default).
const THRESHOLD: f64 = 0.95;
/// The one page.
const PAGE: &str = "neutral/shown";

/// A mark: its id, its 4x4 cells (`#` white, `.` black, each 2x2 pixels), its base place and where
/// the frame draws it on the scale frame (`None`: nowhere).
type Mark = (
    &'static str,
    [&'static str; 4],
    (u32, u32),
    Option<(u32, u32)>,
);

const MARKS: [Mark; 6] = [
    (
        "a",
        ["###.", ".##.", ".##.", "...#"],
        (10, 8),
        Some((10, 8)),
    ),
    (
        "b",
        ["#.#.", "###.", "#..#", "...#"],
        (120, 8),
        Some((136, 8)),
    ),
    (
        "c",
        ["#.#.", "..##", "##..", "#.#."],
        (230, 120),
        Some((262, 100)),
    ),
    (
        "d",
        ["##..", ".###", "#...", "#..#"],
        (120, 64),
        Some((136, 54)),
    ),
    (
        "e",
        ["#.##", "..##", ".##.", ".#.."],
        (230, 64),
        Some((256, 54)),
    ),
    ("z", ["#.##", "#.#.", ".#.#", ".#.."], (60, 8), None),
];

/// The page's required marks, in its order.
const REQUIRED: [&str; 5] = ["a", "b", "c", "d", "e"];

/// A row of test 1's table: the mark, its offsets (dx, dy), its class and its nearest place across
/// and down, each with how far from it.
type TableRow = (
    &'static str,
    [i64; 2],
    &'static str,
    (&'static str, i64),
    (&'static str, i64),
);

/// Test 1's table under the factor 3/2 on the screen: places 0, 16, 32 across and 0, -10, -20 down.
const TABLE: [TableRow; 5] = [
    ("a", [0, 0], "start", ("start", 0), ("start", 0)),
    ("b", [16, 0], "centre", ("centre", 0), ("start", 0)),
    ("c", [32, -20], "end", ("end", 0), ("end", 0)),
    ("d", [16, -10], "centre", ("centre", 0), ("centre", 0)),
    ("e", [26, -10], "other", ("end", -6), ("centre", 0)),
];

/// A gray picture, row by row.
struct Picture {
    width: u32,
    height: u32,
    gray: Vec<u8>,
}

impl Picture {
    fn blank(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            gray: vec![BACKGROUND; (width * height) as usize],
        }
    }

    /// The 8x8 picture of 4x4 cells: `#` white, `.` black.
    fn cells(rows: [&str; 4]) -> Self {
        let mut picture = Self::blank(8, 8);
        for (row, pattern) in rows.iter().enumerate() {
            for (column, cell) in pattern.chars().enumerate() {
                let value = if cell == '#' { 255 } else { 0 };
                for y in 0..2 {
                    for x in 0..2 {
                        picture.set(column as u32 * 2 + x, row as u32 * 2 + y, value);
                    }
                }
            }
        }
        picture
    }

    fn set(&mut self, x: u32, y: u32, value: u8) {
        let index = (y * self.width + x) as usize;
        self.gray[index] = value;
    }

    fn at(&self, x: u32, y: u32) -> u8 {
        self.gray[(y * self.width + x) as usize]
    }

    /// `other` drawn with its top left corner at `corner`.
    fn paste(&mut self, other: &Picture, corner: (u32, u32)) {
        for y in 0..other.height {
            for x in 0..other.width {
                self.set(corner.0 + x, corner.1 + y, other.at(x, y));
            }
        }
    }

    /// This picture at `width` x `height` by nearest neighbour: pixel (x, y) shows this picture's
    /// (x * its width / width, y * its height / height). Enlarged 3/2 times, each 2x2 block becomes
    /// a 3x3 block, so that the area average back to this size gives this picture back.
    fn enlarged(&self, width: u32, height: u32) -> Self {
        let mut picture = Self::blank(width, height);
        for y in 0..height {
            for x in 0..width {
                picture.set(
                    x,
                    y,
                    self.at(x * self.width / width, y * self.height / height),
                );
            }
        }
        picture
    }

    /// The picture as an RGB PNG, every pixel gray.
    fn png(&self) -> Vec<u8> {
        let pixels = self
            .gray
            .iter()
            .flat_map(|value| [*value; 3])
            .collect::<Vec<_>>();
        Frame::from_pixels(
            self.width,
            self.height,
            pixels,
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("a fixture picture")
        .encode_png_fast()
        .expect("its PNG")
    }
}

/// The picture of the mark `id`.
fn mark_picture(id: &str) -> Picture {
    let (_, rows, ..) = MARKS
        .into_iter()
        .find(|(name, ..)| *name == id)
        .unwrap_or_else(|| panic!("{id} is a mark"));
    Picture::cells(rows)
}

/// The frame: the drawn marks on the 288x124 scale frame, enlarged to 432x186.
fn frame() -> Picture {
    let mut scale = Picture::blank(SCALE_FRAME.0, SCALE_FRAME.1);
    for (id, _, _, drawn) in MARKS {
        if let Some(at) = drawn {
            scale.paste(&mark_picture(id), at);
        }
    }
    scale.enlarged(FRAME.0, FRAME.1)
}

/// The recording's default box of an 8x8 crop at `at` in the base: grown by the margin on each
/// side and held to the base, as `x, y, width, height`.
fn default_box(at: (u32, u32)) -> [i64; 4] {
    let margin = i64::from(LAB_RECORDING_DEFAULT_SEARCH_MARGIN);
    let (x, y) = (i64::from(at.0), i64::from(at.1));
    let left = (x - margin).max(0);
    let top = (y - margin).max(0);
    let right = (x + 8 + margin).min(i64::from(BASE.0));
    let bottom = (y + 8 + margin).min(i64::from(BASE.1));
    [left, top, right - left, bottom - top]
}

/// Where the package keeps the template of `id`, below its resource root.
fn asset(id: &str) -> String {
    format!("operations/task/assets/{id}.png")
}

/// The package: control, manifest and task, the recognition pack (schema 0.7, base 256x144,
/// `ccoeff_normed`, threshold 0.95), the page set and the templates.
fn package_bytes() -> Vec<u8> {
    let targets = MARKS
        .into_iter()
        .map(|(id, _, at, _)| {
            let region = default_box(at);
            json!({
                "type": "template",
                "id": id,
                "template_path": asset(id),
                "region": {"x": region[0], "y": region[1], "width": region[2], "height": region[3]}
            })
        })
        .collect::<Vec<_>>();
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "defaults": {"template_threshold": THRESHOLD, "match_metric": "ccoeff_normed"},
        "targets": targets
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        {"id": PAGE, "required": REQUIRED}
    ]});
    let mut entries = vec![
        (
            "control.json".to_owned(),
            serde_json::to_vec(
                &json!({"game": "neutral", "server": "test", "entry_task_id": "task"}),
            )
            .expect("JSON"),
        ),
        (
            "resources/manifest.json".to_owned(),
            serde_json::to_vec(&json!({"schema_version": "0.3", "entry_task_id": "task"}))
                .expect("JSON"),
        ),
        (
            "resources/operations/task/task.json".to_owned(),
            b"{}".to_vec(),
        ),
        (
            "resources/recognition/neutral.test.pack.json".to_owned(),
            serde_json::to_vec(&pack).expect("JSON"),
        ),
        (
            "resources/recognition/neutral.test.pages.json".to_owned(),
            serde_json::to_vec(&pages).expect("JSON"),
        ),
    ];
    for (id, ..) in MARKS {
        entries.push((format!("resources/{}", asset(id)), mark_picture(id).png()));
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in &entries {
        zip.start_file(path.as_str(), options).expect("zip entry");
        zip.write_all(bytes).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// A context with no configuration, no recording session and an empty Runtime state root, the
/// package and the frame. The fields drop in order, the environment lock last.
struct Context {
    package: String,
    scene: String,
    _files: TempDir,
    _runtime_env: RuntimeStateEnvGuard,
    _runtime: TempDir,
    _app_env: TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Context {
    fn new() -> Self {
        let guard = env_lock();
        let app_env = set_isolated_app_env();
        set_missing_config_env();
        unsafe {
            env::remove_var(SESSION_STATE_ENV);
        }
        let runtime = TempDir::new().unwrap();
        let runtime_env = use_runtime_state_root(runtime.path());
        let files = TempDir::new().unwrap();
        let package = files.path().join("package.zip");
        fs::write(&package, package_bytes()).unwrap();
        let scene = files.path().join("frame.png");
        fs::write(&scene, frame().png()).unwrap();
        Self {
            package: package.display().to_string(),
            scene: scene.display().to_string(),
            _files: files,
            _runtime_env: runtime_env,
            _runtime: runtime,
            _app_env: app_env,
            _guard: guard,
        }
    }

    /// What `--json <words> --scene <frame> --zip <package> <more>` answers.
    fn run(&self, words: &[&str], more: &[&str]) -> CliResult {
        let mut line = vec!["--json"];
        line.extend(words);
        line.extend([
            "--scene",
            self.scene.as_str(),
            "--zip",
            self.package.as_str(),
        ]);
        line.extend(more);
        run_cli(line, true)
    }

    /// The answer of `layout probe` with `more`, a success: its data.
    #[track_caller]
    fn probe(&self, more: &[&str]) -> Value {
        answered(self.run(&["layout", "probe"], more))
    }
}

/// The data of a successful answer.
#[track_caller]
fn answered(result: CliResult) -> Value {
    let shown = result.envelope_json();
    assert_eq!(result.exit_code(), 0, "{shown}");
    result
        .envelope
        .data
        .clone()
        .unwrap_or_else(|| panic!("no data: {shown}"))
}

/// The error code and details of a refused answer, exit 2.
#[track_caller]
fn refused(result: CliResult) -> (String, Value) {
    let shown = result.envelope_json();
    assert_eq!(result.exit_code(), 2, "{shown}");
    let error = result
        .envelope
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("not refused: {shown}"));
    (
        error.code.clone(),
        error.details.clone().unwrap_or(Value::Null),
    )
}

fn size(width: u32, height: u32) -> Value {
    json!({"width": width, "height": height})
}

/// The rule's member: the factor, the anchor area and the insets.
fn rule(factor: u32, anchor_area: &str, insets: [u32; 4]) -> Value {
    json!({
        "factor_milli": factor,
        "anchor_area": anchor_area,
        "insets": {"left": insets[0], "top": insets[1], "right": insets[2], "bottom": insets[3]}
    })
}

/// The page answer of `answer`.
fn shown_page(answer: &Value) -> &Value {
    answer["pages"]
        .as_array()
        .expect("pages")
        .iter()
        .find(|candidate| candidate["page"] == PAGE)
        .unwrap_or_else(|| panic!("no page {PAGE}: {answer}"))
}

/// The mark `id` of the page answer `page`.
fn mark<'a>(page: &'a Value, id: &str) -> &'a Value {
    page["marks"]
        .as_array()
        .expect("marks")
        .iter()
        .find(|candidate| candidate["id"] == id)
        .unwrap_or_else(|| panic!("no mark {id}: {page}"))
}

/// The members of a JSON object, in order.
fn members(value: &Value) -> Vec<String> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("not a JSON object: {value}"))
        .keys()
        .cloned()
        .collect()
}

#[test]
fn s2_t1_a_factor_given_measures_both_rooms_and_each_marks_place_both_ways() {
    let context = Context::new();
    let answer = context.probe(&["--factor-milli", "1500"]);
    assert_eq!(answer["rule"], rule(1500, "screen", [0; 4]), "{answer}");
    assert_eq!(answer["frame"], size(FRAME.0, FRAME.1), "{answer}");
    assert_eq!(answer["base"], size(BASE.0, BASE.1), "{answer}");
    assert_eq!(answer["factor"], json!({"num": 3, "den": 2}), "{answer}");
    assert_eq!(
        answer["scale_frame"],
        size(SCALE_FRAME.0, SCALE_FRAME.1),
        "{answer}"
    );
    assert_eq!(answer["room"], 32, "{answer}");
    assert_eq!(answer["room_down"], -20, "{answer}");
    assert_eq!(
        answer["places"],
        json!({"start": 0, "centre": 16, "end": 32}),
        "{answer}"
    );
    assert_eq!(
        answer["places_down"],
        json!({"start": 0, "centre": -10, "end": -20}),
        "{answer}"
    );
    assert_eq!(answer["room_too_small"], json!(false), "{answer}");
    assert!(answer.get("sweep").is_none(), "{answer}");

    let page = shown_page(&answer);
    for (id, offsets, class, across, down) in TABLE {
        let found = mark(page, id);
        let (_, _, at, drawn) = MARKS
            .into_iter()
            .find(|(name, ..)| *name == id)
            .expect("a mark of the table");
        let drawn = drawn.expect("a drawn mark");
        assert_eq!(
            found["base"],
            json!({
                "x": {"at": at.0, "by": "default_growth"},
                "y": {"at": at.1, "by": "default_growth"}
            }),
            "{id}: {found}"
        );
        assert_eq!(
            found["best"],
            json!({"x": drawn.0, "y": drawn.1, "width": 8, "height": 8}),
            "{id}: {found}"
        );
        assert_eq!(
            (&found["dx"], &found["dy"]),
            (&json!(offsets[0]), &json!(offsets[1])),
            "{id}: {found}"
        );
        assert_eq!(found["class"], class, "{id}: {found}");
        assert_eq!(
            found["across"],
            json!({"place": across.0, "off_by": across.1}),
            "{id}: {found}"
        );
        assert_eq!(
            found["down"],
            json!({"place": down.0, "off_by": down.1}),
            "{id}: {found}"
        );
        assert!(
            found["score"].as_f64().expect("a score") > 0.999,
            "{id}: {found}"
        );
        assert_eq!(found["matches"], 1, "{id}: {found}");
    }
    assert_eq!(
        page["summary"]["reading"], "edges are followed; an inset of about 6",
        "{page}"
    );

    // The anchors on the safe area, 6 pixels of the frame left and right (4 of the scale frame):
    // the places across start at 4 and the room is 24; down as on the screen.
    let safe = context.probe(&[
        "--factor-milli",
        "1500",
        "--anchor-area",
        "safe_area",
        "--inset-left-px",
        "6",
        "--inset-right-px",
        "6",
    ]);
    assert_eq!(
        safe["rule"],
        rule(1500, "safe_area", [6, 0, 6, 0]),
        "{safe}"
    );
    assert_eq!(safe["room"], 24, "{safe}");
    assert_eq!(
        safe["places"],
        json!({"start": 4, "centre": 16, "end": 28}),
        "{safe}"
    );
    assert_eq!(safe["room_down"], -20, "{safe}");
    let page = shown_page(&safe);
    let first = mark(page, "a");
    assert_eq!(
        (&first["dx"], &first["class"], &first["across"]),
        (
            &json!(0),
            &json!("start"),
            &json!({"place": "start", "off_by": -4})
        ),
        "{first}"
    );
    let inset = mark(page, "e");
    assert_eq!(
        (&inset["class"], &inset["across"]),
        (&json!("end"), &json!({"place": "end", "off_by": -2})),
        "{inset}"
    );
}

#[test]
fn s2_t2_the_sweep_finds_the_factor_within_a_fine_step_and_answers_at_it() {
    let context = Context::new();
    let answer = context.probe(&[
        "--page",
        PAGE,
        "--sweep",
        "--sweep-from-milli",
        "1490",
        "--sweep-to-milli",
        "1530",
        "--sweep-coarse-milli",
        "10",
    ]);
    let sweep = &answer["sweep"];
    assert_eq!(sweep["marks"], json!(REQUIRED), "{sweep}");
    assert_eq!(
        (
            &sweep["from_milli"],
            &sweep["to_milli"],
            &sweep["coarse_step_milli"],
            &sweep["fine_step_milli"],
            &sweep["limit_s"]
        ),
        (
            &json!(1490),
            &json!(1530),
            &json!(10),
            &json!(1),
            &json!(60)
        ),
        "{sweep}"
    );
    assert_eq!(sweep["complete"], json!(true), "{sweep}");
    let best = &sweep["best"];
    // Within a fine step of 1500, the factor the frame was drawn by.
    let factor = best["factor_milli"].as_i64().expect("the best factor");
    assert!((factor - 1500).abs() <= 1, "{sweep}");
    assert_eq!(best["qualified"], json!(true), "{sweep}");
    assert!(best["score"].as_f64().expect("a score") > 0.999, "{sweep}");
    // Every factor once, in order, and every fine factor within a coarse step of the best.
    let curve = sweep["curve"]
        .as_array()
        .expect("a curve")
        .iter()
        .map(|point| point["factor_milli"].as_i64().expect("a factor"))
        .collect::<Vec<_>>();
    assert!(curve.windows(2).all(|pair| pair[0] < pair[1]), "{sweep}");
    for fine in 1490..=1510 {
        assert!(curve.contains(&fine), "{fine}: {sweep}");
    }
    // The five factors of the 288x124 scale frame score alike.
    for point in sweep["curve"].as_array().expect("a curve") {
        let at = point["factor_milli"].as_i64().expect("a factor");
        if (1498..=1502).contains(&at) {
            assert_eq!(point["score"], best["score"], "{at}: {sweep}");
        }
    }
    // The answer is the rule's at the best factor, whose scale frame is 288x124.
    assert_eq!(
        answer["rule"],
        rule(u32::try_from(factor).expect("a factor"), "screen", [0; 4]),
        "{answer}"
    );
    assert_eq!(
        answer["scale_frame"],
        size(SCALE_FRAME.0, SCALE_FRAME.1),
        "{answer}"
    );
    assert_eq!(answer["room_down"], -20, "{answer}");
    assert_eq!(shown_page(&answer)["summary"]["found"], 5, "{answer}");
    assert_eq!(
        members(&answer).last().map(String::as_str),
        Some("sweep"),
        "{answer}"
    );
}

#[test]
fn s2_t3_a_sweep_that_finds_nothing_qualified_says_so() {
    let context = Context::new();
    let answer = context.probe(&["--sweep", "--sweep-marks", "a,z"]);
    let sweep = &answer["sweep"];
    assert_eq!(sweep["marks"], json!(["a", "z"]), "{sweep}");
    // The default range: the frame's height over the base's (1291.7) rounded down to its width
    // over the base's (1687.5) rounded up.
    assert_eq!(
        (&sweep["from_milli"], &sweep["to_milli"]),
        (&json!(1291), &json!(1688)),
        "{sweep}"
    );
    assert_eq!(sweep["complete"], json!(true), "{sweep}");
    for point in sweep["curve"].as_array().expect("a curve") {
        assert_eq!(point["qualified"], json!(false), "{point}");
    }
    let best = &sweep["best"];
    assert_eq!(best["qualified"], json!(false), "{sweep}");
    assert!(
        best["score"].as_f64().expect("a score") < THRESHOLD,
        "{sweep}"
    );
    // The answer is given all the same, at the best factor.
    assert_eq!(
        answer["rule"]["factor_milli"], best["factor_milli"],
        "{answer}"
    );
}

#[test]
fn s2_t4_without_the_new_options_the_answer_is_as_before() {
    let context = Context::new();
    let answer = context.probe(&[]);
    assert_eq!(
        members(&answer),
        [
            "pages_by_share",
            "frame",
            "base",
            "factor",
            "scale_frame",
            "room",
            "tolerance_px",
            "places",
            "room_too_small",
            "pages",
            "overall"
        ],
        "{answer}"
    );
    // By height: 186 over 144, 31/24; the scale frame 334 wide, a room of 78.
    assert_eq!(answer["factor"], json!({"num": 31, "den": 24}), "{answer}");
    assert_eq!(answer["scale_frame"], size(334, BASE.1), "{answer}");
    assert_eq!(answer["room"], 78, "{answer}");
    for entry in shown_page(&answer)["marks"].as_array().expect("marks") {
        assert_eq!(
            members(entry),
            [
                "id",
                "rule",
                "region",
                "template",
                "base",
                "best",
                "score",
                "threshold",
                "matches",
                "repeated",
                "dx",
                "dy",
                "class"
            ],
            "{entry}"
        );
    }
}

#[test]
fn s2_t5_an_offline_reading_takes_a_rule_and_refuses_the_frame_without_one() {
    let context = Context::new();
    // Without a rule: neither the base's size nor its ratio, refused as before.
    let (code, details) = refused(context.run(&["current-page"], &[]));
    assert_eq!(code, "lab_scene_size_unsupported", "{details}");
    assert_eq!(
        details["outcome"]["values"]["display_problem"], "layout_undeclared",
        "{details}"
    );

    // With the factor 3/2: brought by the frame gate under the rule, the page is found.
    let answer = answered(context.run(&["current-page"], &["--factor-milli", "1500"]));
    assert_eq!(answer["page"], PAGE, "{answer}");
    assert_eq!(answer["matched"], json!(true), "{answer}");
    assert_eq!(
        answer["frame_coordinates"],
        json!({
            "space": "scale_frame",
            "scale_frame_pixels": [SCALE_FRAME.0, SCALE_FRAME.1],
            "base_pixels": [BASE.0, BASE.1],
            "reduced_from": [FRAME.0, FRAME.1],
            "orientation": "landscape",
            "applies_to": ["target", "operation"]
        }),
        "{answer}"
    );
    assert_eq!(
        answer["display_rule"],
        rule(1500, "screen", [0; 4]),
        "{answer}"
    );
    assert_eq!(
        members(&answer).last().map(String::as_str),
        Some("display_rule"),
        "{answer}"
    );
}

#[test]
fn s2_t6_the_rules_options_are_refused_where_they_do_not_belong() {
    let context = Context::new();
    let cases: [(&[&str], &[&str], &str, &str); 5] = [
        (
            &["layout", "probe"],
            &["--factor-milli", "999"],
            "--factor-milli",
            "out_of_range",
        ),
        (
            &["current-page"],
            &["--anchor-area", "safe_area"],
            "--anchor-area",
            "conflicting",
        ),
        (
            &["layout", "probe"],
            &["--sweep-marks", "a"],
            "--sweep-marks",
            "conflicting",
        ),
        (
            &["layout", "probe"],
            &["--sweep", "--factor-milli", "1500"],
            "--factor-milli",
            "conflicting",
        ),
        (
            &["layout", "probe"],
            &["--factor-milli", "1500", "--inset-left-px", "6"],
            "--inset-left-px",
            "conflicting",
        ),
    ];
    for (words, more, argument, problem) in cases {
        let (code, details) = refused(context.run(words, more));
        assert_eq!(code, "validation_failed", "{more:?}: {details}");
        assert_eq!(details["argument"], argument, "{more:?}: {details}");
        assert_eq!(details["argument_problem"], problem, "{more:?}: {details}");
    }
    let (_, details) = refused(context.run(&["layout", "probe"], &["--factor-milli", "999"]));
    assert_eq!(
        (&details["range_min"], &details["range_max"]),
        (&json!(1000), &json!(8000)),
        "{details}"
    );
    // A mark the pack does not hold: refused before anything is searched.
    let (code, _) = refused(context.run(
        &["layout", "probe"],
        &["--sweep", "--sweep-marks", "a,nowhere"],
    ));
    assert_eq!(code, "validation_failed");
}
