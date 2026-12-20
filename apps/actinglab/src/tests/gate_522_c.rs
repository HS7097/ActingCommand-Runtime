// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 C (the coordinator's rulings of 12-20 on the layout boxes row;
// `contracts/display-adapter.md` section 14, "The boxes of a page"): `actinglab layout boxes`. A
// synthetic package whose base is 256x144, the layout probe's gate's (Workflow #522 S2): its page
// `neutral/boxes` requires two colour probes at (100, 20, 20, 10), `declared` (under top_right, its
// click (10, 100, 30, 20) taking the same anchor) and `derived` (no member), and names as optional
// a probe `outside` at (100, 120, 20, 20) under top and a template `mark` searched in
// (230, 10, 26, 10); its page `neutral/other` requires a colour probe `tap` at (200, 30, 20, 20)
// (no member). The rule by the factor 1500 on the screen maps a 432x186 frame to the scale
// frame 288x124, rooms 32 across and -20 down: a zone moves a coordinate by 0, 16 or 32 across and by
// 0, -10 or -20 down.
// - `c_t1_on_a_translation_each_box_lands_where_its_anchor_or_its_rule_puts_it` (1): given only the
//   frame's size, the map is the translation; `declared` lands at (132, 20) (device (198, 30, 30,
//   15)), its click at (42, 100) (device inward (63, 150, 45, 30)), `derived` by its centre's zones
//   (top) at (116, 20), `outside` at (116, 120), past the frame's last row, `outside`; `mark` grown
//   by the rooms to (230, -10, 58, 30), `clipped`; and without `--page` the other page's `tap` by
//   its centre's zones (top_right) at (232, 30).
// - `c_t2_the_identity_and_a_pure_scale_leave_every_box_at_its_base_place` (2): on 256x144 and
//   512x288 without a rule every box lies at its base place, `inside`, its anchor `inactive` with
//   the word its package declares; on 512x288 its device rectangle doubles.
// - `c_t3_the_answer_holds_no_pixel_and_out_alone_is_written` (3): the answer's members, each box's,
//   its anchor's and its owner's, are exactly the listed ones; with `--scene` and `--out` the file
//   written is a PNG of the frame's size, `declared` outlined in green, `derived` in blue and
//   `outside` in red, and no other file is written; without `--out` no file at all.
// - `c_t4_a_page_the_package_has_not_is_refused_naming_its_pages` (4).
// - `c_t5_arguments_out_of_bounds_are_refused_before_any_file_is_read` (5): a side of 0 or 8193
//   `out_of_range` with its range, neither a frame nor a size and a width alone `required`, a frame
//   with a size, the anchor area without a factor and `--out` naming the frame `conflicting`, a
//   factor of 999 `out_of_range`; each `validation_failed` while the package named does not exist.
// No Runtime, no device, no clock: temporary files.

use super::*;
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

/// The package's base, its coordinate_space.
const BASE: (u32, u32) = (256, 144);
/// The frame the rule by the factor 1500 maps to the 288x124 scale frame.
const FRAME: (u32, u32) = (432, 186);
/// The page of the probes and the page of the click-only target.
const PAGE: &str = "neutral/boxes";
const OTHER_PAGE: &str = "neutral/other";
/// The gray of the saved frame.
const BACKGROUND: u8 = 128;
/// The colours of the picture: a declared anchor's box, every other box that fits, a box that does
/// not fit.
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 160, 255];
const RED: [u8; 3] = [255, 0, 0];

/// A gray RGB picture's PNG of `width` x `height`: `cells` (rows of `#` white and `.` black, each
/// one pixel) at the top left over the background.
fn png(width: u32, height: u32, cells: &[&str]) -> Vec<u8> {
    let mut pixels = vec![BACKGROUND; (width * height * 3) as usize];
    for (y, row) in cells.iter().enumerate() {
        for (x, cell) in row.chars().enumerate() {
            let value = if cell == '#' { 255 } else { 0 };
            let at = (y * width as usize + x) * 3;
            pixels[at..at + 3].copy_from_slice(&[value; 3]);
        }
    }
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a fixture picture")
    .encode_png_fast()
    .expect("its PNG")
}

/// The 8x8 template of `mark`.
const MARK: [&str; 8] = [
    "##..##..", "##..##..", "..##..##", "..##..##", "##....##", "##....##", "..####..", "..####..",
];

fn area(at: [i64; 4]) -> Value {
    json!({"x": at[0], "y": at[1], "width": at[2], "height": at[3]})
}

/// The package: control, manifest and an empty task, the recognition pack (schema 0.7, base
/// 256x144), the page set and the template.
fn package_bytes() -> Vec<u8> {
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "defaults": {"template_threshold": 0.95, "match_metric": "ccoeff_normed"},
        "targets": [
            {"type": "color", "id": "declared", "region": area([100, 20, 20, 10]),
             "expected": [0, 0, 0], "click": area([10, 100, 30, 20]),
             "display_anchor": "top_right"},
            {"type": "color", "id": "derived", "region": area([100, 20, 20, 10]),
             "expected": [0, 0, 0]},
            {"type": "color", "id": "outside", "region": area([100, 120, 20, 20]),
             "expected": [0, 0, 0], "display_anchor": "top"},
            {"type": "template", "id": "mark", "template_path": "operations/task/assets/mark.png",
             "region": area([230, 10, 26, 10])},
            {"type": "color", "id": "tap", "region": area([200, 30, 20, 20]),
             "expected": [0, 0, 0]}
        ]
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        {"id": PAGE, "required": ["declared", "derived"], "optional": ["outside", "mark"]},
        {"id": OTHER_PAGE, "required": ["tap"]}
    ]});
    let entries = [
        (
            "control.json",
            serde_json::to_vec(
                &json!({"game": "neutral", "server": "test", "entry_task_id": "task"}),
            )
            .expect("JSON"),
        ),
        (
            "resources/manifest.json",
            serde_json::to_vec(&json!({"schema_version": "0.3", "entry_task_id": "task"}))
                .expect("JSON"),
        ),
        ("resources/operations/task/task.json", b"{}".to_vec()),
        (
            "resources/recognition/neutral.test.pack.json",
            serde_json::to_vec(&pack).expect("JSON"),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            serde_json::to_vec(&pages).expect("JSON"),
        ),
        (
            "resources/operations/task/assets/mark.png",
            png(8, 8, &MARK),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in &entries {
        zip.start_file(*path, options).expect("zip entry");
        zip.write_all(bytes).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// A context with no configuration, no recording session and an empty Runtime state root, the
/// package and a saved frame in a directory of their own. The fields drop in order, the
/// environment lock last.
struct Context {
    package: String,
    scene: String,
    files: TempDir,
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
        fs::write(&scene, png(FRAME.0, FRAME.1, &[])).unwrap();
        Self {
            package: package.display().to_string(),
            scene: scene.display().to_string(),
            files,
            _runtime_env: runtime_env,
            _runtime: runtime,
            _app_env: app_env,
            _guard: guard,
        }
    }

    /// A path in the context's directory.
    fn path(&self, name: &str) -> String {
        self.files.path().join(name).display().to_string()
    }

    /// The names of the files in the context's directory, sorted.
    fn files(&self) -> Vec<String> {
        let mut names = fs::read_dir(self.files.path())
            .expect("the directory")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    /// What `--json layout boxes --zip <package> <more>` answers.
    fn run(&self, more: &[&str]) -> CliResult {
        let mut line = vec!["--json", "layout", "boxes", "--zip", self.package.as_str()];
        line.extend(more);
        run_cli(line, true)
    }

    /// The answer of `layout boxes` given only the frame's size `size` and `more`, a success.
    #[track_caller]
    fn sized(&self, size: (u32, u32), more: &[&str]) -> Value {
        let (width, height) = (size.0.to_string(), size.1.to_string());
        let mut line = vec![
            "--frame-width-px",
            width.as_str(),
            "--frame-height-px",
            height.as_str(),
        ];
        line.extend(more);
        answered(self.run(&line))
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

fn rect(at: [i64; 4]) -> Value {
    area(at)
}

/// The box of `answer` whose owner is `id` and whose member is `member`.
#[track_caller]
fn found<'a>(answer: &'a Value, id: &str, member: &str) -> &'a Value {
    answer["boxes"]
        .as_array()
        .expect("boxes")
        .iter()
        .find(|one| one["owner"]["id"] == id && one["member"] == member)
        .unwrap_or_else(|| panic!("no box {id} {member}: {answer}"))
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

/// A row of test 1: the owner, its member, the box's kind, where it lands in the scale frame, its
/// device rectangle, its status and its anchor.
type Row = (
    &'static str,
    &'static str,
    &'static str,
    [i64; 4],
    [i64; 4],
    &'static str,
    Value,
);

#[test]
fn c_t1_on_a_translation_each_box_lands_where_its_anchor_or_its_rule_puts_it() {
    let context = Context::new();
    let answer = context.sized(FRAME, &["--factor-milli", "1500", "--page", PAGE]);
    assert_eq!(
        answer["frame"],
        json!({"width": FRAME.0, "height": FRAME.1})
    );
    assert_eq!(answer["base"], json!({"width": BASE.0, "height": BASE.1}));
    assert_eq!(
        answer["rule"],
        json!({"factor_milli": 1500, "anchor_area": "screen",
               "insets": {"left": 0, "top": 0, "right": 0, "bottom": 0}})
    );
    assert_eq!(
        answer["map"],
        json!({
            "kind": "translate",
            "factor": {"num": 3, "den": 2},
            "factor_down": {"num": 3, "den": 2},
            "scale_frame": {"width": 288, "height": 124},
            "anchor_area": rect([0, 0, 288, 124]),
            "room": 32,
            "room_down": -20
        })
    );
    let declared = |word: &str| json!({"by": "declared", "word": word, "rule": null});
    let derived = |word: Value, rule: &str| json!({"by": "derived", "word": word, "rule": rule});
    let rows: [Row; 5] = [
        (
            "declared",
            "region",
            "color_probe",
            [132, 20, 20, 10],
            [198, 30, 30, 15],
            "inside",
            declared("top_right"),
        ),
        (
            "declared",
            "click",
            "click",
            [42, 100, 30, 20],
            [63, 150, 45, 30],
            "inside",
            declared("top_right"),
        ),
        (
            "derived",
            "region",
            "color_probe",
            [116, 20, 20, 10],
            [174, 30, 30, 15],
            "inside",
            derived(json!("top"), "centre_zone"),
        ),
        (
            "outside",
            "region",
            "color_probe",
            [116, 120, 20, 20],
            [174, 180, 30, 30],
            "outside",
            declared("top"),
        ),
        (
            "mark",
            "region",
            "search_region",
            [230, -10, 58, 30],
            [345, -15, 87, 45],
            "clipped",
            derived(Value::Null, "every_zone"),
        ),
    ];
    assert_eq!(answer["boxes"].as_array().map(Vec::len), Some(rows.len()));
    for (id, member, kind, landing, device, status, anchor) in rows {
        let one = found(&answer, id, member);
        assert_eq!(one["page"], PAGE, "{one}");
        assert_eq!(one["owner"]["kind"], "target", "{one}");
        assert_eq!(one["kind"], kind, "{one}");
        assert_eq!(one["scale_frame"], rect(landing), "{one}");
        assert_eq!(one["device"], rect(device), "{one}");
        assert_eq!(one["status"], status, "{one}");
        assert_eq!(one["anchor"], anchor, "{one}");
    }
    assert_eq!(
        found(&answer, "declared", "region")["base"],
        rect([100, 20, 20, 10])
    );
    assert_eq!(
        answer["counts"],
        json!({"inside": 3, "clipped": 1, "outside": 1})
    );

    // Every page: the other page's colour probe, by its centre's zones.
    let every = context.sized(FRAME, &["--factor-milli", "1500"]);
    let tap = found(&every, "tap", "region");
    assert_eq!(tap["page"], OTHER_PAGE, "{tap}");
    assert_eq!(tap["scale_frame"], rect([232, 30, 20, 20]), "{tap}");
    assert_eq!(tap["status"], "inside", "{tap}");
    assert_eq!(
        tap["anchor"],
        derived(json!("top_right"), "centre_zone"),
        "{tap}"
    );
    assert_eq!(every["boxes"].as_array().map(Vec::len), Some(6));
}

#[test]
fn c_t2_the_identity_and_a_pure_scale_leave_every_box_at_its_base_place() {
    let context = Context::new();
    for (size, kind, factor) in [(BASE, "identity", 1), ((512, 288), "scale", 2)] {
        let answer = context.sized(size, &[]);
        assert!(answer.get("rule").is_none(), "{answer}");
        assert_eq!(answer["map"]["kind"], kind, "{answer}");
        let boxes = answer["boxes"].as_array().expect("boxes");
        assert_eq!(boxes.len(), 6, "{answer}");
        for one in boxes {
            assert_eq!(one["scale_frame"], one["base"], "{one}");
            assert_eq!(one["status"], "inside", "{one}");
            assert_eq!(one["anchor"]["by"], "inactive", "{one}");
            assert_eq!(one["anchor"]["rule"], Value::Null, "{one}");
            let base = &one["base"];
            let doubled = ["x", "y", "width", "height"]
                .map(|side| base[side].as_i64().expect("a side") * factor);
            assert_eq!(one["device"], rect(doubled), "{one}");
        }
        let word = |id: &str| found(&answer, id, "region")["anchor"]["word"].clone();
        assert_eq!(word("declared"), "top_right", "{answer}");
        assert_eq!(word("outside"), "top", "{answer}");
        assert_eq!(word("derived"), Value::Null, "{answer}");
        assert_eq!(
            answer["counts"],
            json!({"inside": 6, "clipped": 0, "outside": 0}),
            "{answer}"
        );
    }
}

#[test]
fn c_t3_the_answer_holds_no_pixel_and_out_alone_is_written() {
    let context = Context::new();
    let before = context.files();
    let out = context.path("boxes.png");
    let rule = ["--factor-milli", "1500", "--page", PAGE];
    let mut line = vec!["--scene", context.scene.as_str(), "--out", out.as_str()];
    line.extend(rule);
    let answer = answered(context.run(&line));
    assert_eq!(
        members(&answer),
        ["frame", "base", "rule", "map", "boxes", "counts", "out"],
        "{answer}"
    );
    assert_eq!(answer["out"], out.as_str(), "{answer}");
    assert_eq!(
        members(&answer["map"]),
        [
            "kind",
            "factor",
            "factor_down",
            "scale_frame",
            "anchor_area",
            "room",
            "room_down"
        ],
        "{answer}"
    );
    for one in answer["boxes"].as_array().expect("boxes") {
        assert_eq!(
            members(one),
            [
                "page",
                "owner",
                "kind",
                "member",
                "base",
                "anchor",
                "scale_frame",
                "device",
                "status"
            ],
            "{one}"
        );
        assert_eq!(members(&one["owner"]), ["kind", "id"], "{one}");
        assert_eq!(members(&one["anchor"]), ["by", "word", "rule"], "{one}");
    }
    // The frame read is the saved one: its size, and the same boxes as given its size alone.
    assert_eq!(
        answer["frame"],
        json!({"width": FRAME.0, "height": FRAME.1})
    );
    let sized = context.sized(FRAME, &rule);
    assert_eq!(answer["boxes"], sized["boxes"]);

    // The picture: the frame's size, each box's outline in its colour, and no other file.
    let mut after = before;
    after.push("boxes.png".to_owned());
    after.sort();
    assert_eq!(context.files(), after);
    let picture = Frame::from_png(
        fs::read(&out).expect("the picture"),
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a PNG");
    assert_eq!((picture.width, picture.height), FRAME);
    let channels = match picture.pixel_format {
        PixelFormat::Rgb8 => 3,
        PixelFormat::Rgba8 => 4,
    };
    let at = |x: u32, y: u32| {
        let start = (y as usize * FRAME.0 as usize + x as usize) * channels;
        [
            picture.pixels[start],
            picture.pixels[start + 1],
            picture.pixels[start + 2],
        ]
    };
    // `declared`'s device rectangle (198, 30, 30, 15) at its top right corner, `derived`'s
    // (174, 30, 30, 15) at its top left, `outside`'s (174, 180, 30, 30) at its top left.
    assert_eq!(at(227, 30), GREEN);
    assert_eq!(at(174, 30), BLUE);
    assert_eq!(at(174, 180), RED);
    assert_eq!(at(0, 0), [BACKGROUND; 3]);

    // Without --out nothing is written, and the answer has no out.
    let unwritten =
        answered(context.run(&["--scene", context.scene.as_str(), "--factor-milli", "1500"]));
    assert!(unwritten.get("out").is_none(), "{unwritten}");
    assert_eq!(context.files(), after);
}

#[test]
fn c_t4_a_page_the_package_has_not_is_refused_naming_its_pages() {
    let context = Context::new();
    let result = context.run(&[
        "--frame-width-px",
        "432",
        "--frame-height-px",
        "186",
        "--page",
        "neutral/nowhere",
    ]);
    let shown = result.envelope_json();
    let (code, _) = refused(result);
    assert_eq!(code, "validation_failed", "{shown}");
    assert!(
        shown.contains(PAGE) && shown.contains(OTHER_PAGE),
        "{shown}"
    );
}

#[test]
fn c_t5_arguments_out_of_bounds_are_refused_before_any_file_is_read() {
    let mut context = Context::new();
    // A package that does not exist: a refusal after it was read would be another one.
    context.package = context.path("missing.zip");
    let scene = context.scene.clone();
    let cases: [(&[&str], &str, &str); 9] = [
        (
            &["--frame-width-px", "0", "--frame-height-px", "186"],
            "--frame-width-px",
            "out_of_range",
        ),
        (
            &["--frame-width-px", "8193", "--frame-height-px", "186"],
            "--frame-width-px",
            "out_of_range",
        ),
        (&[], "--scene", "required"),
        (
            &["--frame-width-px", "432"],
            "--frame-height-px",
            "required",
        ),
        (
            &["--frame-height-px", "186"],
            "--frame-width-px",
            "required",
        ),
        (
            &[
                "--scene",
                scene.as_str(),
                "--frame-width-px",
                "432",
                "--frame-height-px",
                "186",
            ],
            "--frame-width-px",
            "conflicting",
        ),
        (
            &[
                "--frame-width-px",
                "432",
                "--frame-height-px",
                "186",
                "--anchor-area",
                "safe_area",
            ],
            "--anchor-area",
            "conflicting",
        ),
        (
            &[
                "--frame-width-px",
                "432",
                "--frame-height-px",
                "186",
                "--factor-milli",
                "999",
            ],
            "--factor-milli",
            "out_of_range",
        ),
        (
            &["--scene", scene.as_str(), "--out", scene.as_str()],
            "--out",
            "conflicting",
        ),
    ];
    for (more, argument, problem) in cases {
        let (code, details) = refused(context.run(more));
        assert_eq!(code, "validation_failed", "{more:?}: {details}");
        assert_eq!(details["argument"], argument, "{more:?}: {details}");
        assert_eq!(details["argument_problem"], problem, "{more:?}: {details}");
    }
    let (_, details) =
        refused(context.run(&["--frame-width-px", "8193", "--frame-height-px", "186"]));
    assert_eq!(
        (&details["range_min"], &details["range_max"]),
        (&json!(1), &json!(8192)),
        "{details}"
    );
    assert!(!Path::new(&context.package).exists());
}
