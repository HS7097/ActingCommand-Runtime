// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, items 1, 3
// and 8; contracts/package-reference.md, "Standard package root", `display-calibration.json`):
// `package bundle --display-calibration` and `standard-pack check` hold a game root's
// `display-calibration.json` to its page list and to every feature package of it, each read by the
// Runtime's metadata reader.
//
// - An accepted file is laid beside `bundle.json` byte for byte, the installed root's check lists
//   it among its root files, and neither tool warns of a problem of it. Since 0.12.198 both tell of
//   each page whose marks lie too near their anchors (`package_bundle_calibration_marks_near`), and
//   refuse nothing for it.
// - A file that names a page `pages.json` does not list, a mark no target of the feature package
//   has, a colour probe, a template searched at two factors, one over the whole frame and one in a
//   declared area without an anchor: `package bundle` refuses the bundle with the first problem
//   (`standard_pack_root_invalid`), naming every one, and writes no `--out`; `standard-pack check`
//   warns of each, in file order, and checks the root.
// - A file without the page list beside it, and one of another game, are refused by `package
//   bundle` with `pages_missing` and `game_mismatch`.
//
// A synthetic `neutral` game, server `test`, 256x144. Each page is told by the colour of the first
// pixel; the feature package's template targets share one checkered 8x8 template. No clock is read
// and nothing sleeps.

use crate::{
    PackageBundleRequest, PackageBundleResponse, StandardPackCheckRequest,
    StandardPackCheckResponse, StandardPackRootFiles, check_standard_pack_root, package_bundle,
};
use actingcommand_contract::outcome::{Category, Outcome};
use actingcommand_contract::{LabError, LabResult};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const GAME: &str = "neutral";
const SERVER: &str = "test";
/// The feature package of the game's page list.
const FEATURES: &str = "neutral.test.features";
const CALIBRATION: &str = "display-calibration.json";
const PAGES: &str = "pages.json";
const ROOT_INVALID: &str = "standard_pack_root_invalid";
const MARKS_NEAR: &str = "package_bundle_calibration_marks_near";
/// The template every template target of the feature package reads.
const TEMPLATE: &str = "assets/mark.png";

// An uncompressed RGB PNG of one stored deflate block (as the kernel's gate tests write one).
fn encode_png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut scanlines = Vec::new();
    for y in 0..height {
        scanlines.push(0);
        for x in 0..width {
            scanlines.extend_from_slice(&pixel(x, y));
        }
    }
    let length = u16::try_from(scanlines.len()).expect("one stored block");
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend_from_slice(&length.to_le_bytes());
    zlib.extend_from_slice(&(!length).to_le_bytes());
    zlib.extend_from_slice(&scanlines);
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in &scanlines {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let mut crc = 0xffff_ffff_u32;
    for byte in kind.iter().chain(data) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    png.extend_from_slice(&(!crc).to_be_bytes());
}

// The template: an 8x8 checker of two colours.
pub(super) fn mark_png() -> Vec<u8> {
    encode_png(8, 8, |x, y| {
        if (x + y) % 2 == 0 {
            [250, 250, 250]
        } else {
            [20, 20, 20]
        }
    })
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> Value {
    json!({"mode": "rect", "rect": {"x": x, "y": y, "width": width, "height": height}})
}

// A template target `id` searched within `region`.
fn mark(id: &str, region: Value) -> Value {
    json!({"id": id, "template": TEMPLATE, "region": region})
}

// The colour probe of the first pixel that tells `page`.
fn probe(page: &str, expected: [u8; 3]) -> Value {
    json!({
        "id": format!("{page}_colour"),
        "region": rect(0, 0, 1, 1),
        "expected": expected
    })
}

// Writes the feature package, `recognize_only`, of the pages `home` and `menu`, as a source package
// directory. Its template targets: `mark/placed` in the box the Lab's recording grows around a crop
// at (100, 60), `mark/edge` around a crop at (10, 5) against the start edges, `mark/anchored` a
// declared area with its own anchor, `mark/scaled` as `mark/placed` at two factors, `mark/whole`
// over the whole frame, `mark/area` a declared area without an anchor, `mark/far_start` and
// `mark/far_end` in the boxes around crops at (200, 100) and (30, 20), each anchored at the corner
// across the base.
fn write_features(directory: &Path) {
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": FEATURES,
        "execution_mode": "recognize_only",
        "game": GAME,
        "server": SERVER,
        "resolution": {"width": 256, "height": 144},
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 2
    });
    let mut anchored = mark("mark/anchored", rect(0, 0, 128, 72));
    anchored["display_anchor"] = json!("top_left");
    let mut scaled = mark("mark/scaled", rect(52, 12, 104, 104));
    scaled["scales"] = json!({"factors_milli": [1000, 900]});
    let mut far_start = mark("mark/far_start", rect(152, 52, 104, 92));
    far_start["display_anchor"] = json!("top_left");
    let mut far_end = mark("mark/far_end", rect(0, 0, 86, 76));
    far_end["display_anchor"] = json!("bottom_right");
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "locale": "en-US",
        "goal": "C2a fixture",
        "coordinate_space": {"width": 256, "height": 144},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0,
                     "match_metric": "ccoeff_normed"},
        "color_probes": [probe("home", [0, 0, 255]), probe("menu", [255, 0, 0])],
        "verify_templates": [
            mark("mark/placed", rect(52, 12, 104, 104)),
            mark("mark/edge", rect(0, 0, 66, 61)),
            anchored,
            scaled,
            mark("mark/whole", json!({"mode": "full_frame"})),
            mark("mark/area", rect(0, 0, 128, 72)),
            far_start,
            far_end
        ],
        "page_rules": {
            "home": {"required": ["home_colour"]},
            "menu": {"required": ["menu_colour"]}
        },
        "entry_page": "home",
        "target_page": "home",
        "operations": [{
            "id": "see_menu",
            "from": "menu",
            "to": "home",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }]
    });
    for (path, bytes) in [
        ("control.json", pretty(&control)),
        (
            "resources/operations/resources.json",
            pretty(&json!({"schema_version": "1.0", "resources": [], "resource_count": 0})),
        ),
        ("resources/operations/task/task.json", pretty(&task)),
        ("resources/operations/task/assets/mark.png", mark_png()),
    ] {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().expect("pack file parent")).expect("pack directory");
        fs::write(path, bytes).expect("pack file");
    }
}

// The game's page list: `home` and `menu`, recognised by the feature package.
fn page_list() -> Value {
    json!({
        "schema_version": "actingcommand.pages.v1",
        "game": GAME,
        "features": [FEATURES],
        "pages": [{"id": "home", "kind": "page"}, {"id": "menu", "kind": "page"}]
    })
}

// A `display-calibration.json` of `game` whose pages are `pages`.
fn declaration(game: &str, pages: Value) -> Value {
    json!({"schema_version": "actingcommand.display-calibration.v1", "game": game, "pages": pages})
}

// The declaration that keeps every rule: `home` by the placed and the edge marks, `menu` by the
// anchored and the placed marks.
fn accepted() -> Value {
    declaration(
        GAME,
        json!([
            {"page": "home", "marks": ["mark/placed", "mark/edge"]},
            {"page": "menu", "marks": ["mark/anchored", "mark/placed"]}
        ]),
    )
}

// The bytes of `value` as a source writes it: pretty, with a last line feed.
fn pretty(value: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(value).expect("fixture JSON");
    bytes.push(b'\n');
    bytes
}

// One `package bundle` call over the feature package with `calibration` given as
// `--display-calibration` and, with `pages`, the page list as `--pages`: the applications table,
// the source directory and the files, each in a temporary directory.
fn bundle(
    calibration: &Value,
    pages: bool,
) -> (TempDir, PathBuf, LabResult<PackageBundleResponse>) {
    let temp = TempDir::new().expect("temporary directory");
    let applications = temp.path().join("applications.json");
    fs::write(
        &applications,
        pretty(&json!({
            "schema_version": "actingcommand.applications.v1",
            "game": GAME,
            "servers": {SERVER: {"application_id": "com.example.neutral", "label": "Test"}}
        })),
    )
    .expect("applications table");
    let packs_root = temp.path().join("sources");
    write_features(&packs_root.join(FEATURES));
    let source = temp.path().join("calibration-source.json");
    fs::write(&source, pretty(calibration)).expect("calibration source");
    let page_source = temp.path().join("pages-source.json");
    fs::write(&page_source, pretty(&page_list())).expect("page list source");
    let out = temp.path().join("bundle");
    let result = package_bundle(PackageBundleRequest {
        applications,
        packs_root,
        out: out.clone(),
        source: None,
        maintenance: None,
        root_files: StandardPackRootFiles {
            pages: pages.then_some(page_source),
            display_calibration: Some(source),
            ..StandardPackRootFiles::default()
        },
    });
    (temp, out, result)
}

// An installed game root, `<temporary>/packages/neutral/`: its bundle index v4 listing the feature
// package, its directory, the page list and `calibration` as its `display-calibration.json`.
fn installed(calibration: &Value) -> (TempDir, PathBuf) {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join("packages").join(GAME);
    fs::create_dir_all(&game_root).expect("game root");
    write_features(&game_root.join(FEATURES));
    fs::write(
        game_root.join("bundle.json"),
        pretty(&json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": GAME,
            "packs": [{
                "package_id": FEATURES,
                "server": SERVER,
                "entry_task_id": "task",
                "path": format!("packs/{FEATURES}"),
                "file_count": 4,
                "byte_count": 64
            }]
        })),
    )
    .expect("bundle index");
    fs::write(game_root.join(PAGES), pretty(&page_list())).expect("page list");
    fs::write(game_root.join(CALIBRATION), pretty(calibration)).expect("display-calibration.json");
    (temp, game_root)
}

fn check(game_root: &Path) -> StandardPackCheckResponse {
    check_standard_pack_root(StandardPackCheckRequest {
        root: game_root.to_owned(),
    })
    .unwrap_or_else(|error| panic!("the root is checked: {}: {}", error.code, error.message))
}

// A refusal's code and the values of the outcome it carries.
fn refusal(error: &LabError) -> (String, Value) {
    let Some(details) = error.details.as_ref() else {
        panic!("{}: {} carries no outcome", error.code, error.message);
    };
    let outcome = &details["outcome"];
    assert_eq!(outcome["code"], error.code.as_str(), "{}", error.message);
    (error.code.clone(), outcome["values"].clone())
}

// Each warning of `code`: its values `standard_pack_problem` and `json_pointer`, in order.
fn warned(warnings: &[Outcome], code: &str) -> Vec<(Value, Value)> {
    warnings
        .iter()
        .filter(|warning| warning.code().as_str() == code)
        .map(|warning| {
            let word = warning
                .value("standard_pack_problem")
                .cloned()
                .unwrap_or(Value::Null);
            let pointer = warning
                .value("json_pointer")
                .cloned()
                .unwrap_or(Value::Null);
            (word, pointer)
        })
        .collect()
}

// An accepted file over the feature package: `package bundle` lays it beside `bundle.json` byte for
// byte with no problem of it warned of, and the installed root's check lists it among its root files
// with none (that its marks lie near their anchors is told, the test below).
#[test]
fn c2a_an_accepted_file_is_laid_and_listed_without_a_warning() {
    let (_temp, out, result) = bundle(&accepted(), true);
    let written =
        result.unwrap_or_else(|error| panic!("package bundle: {}: {}", error.code, error.message));
    assert_eq!(written.status, "written");
    assert_eq!(
        fs::read(out.join(CALIBRATION)).expect("the laid display-calibration.json"),
        pretty(&accepted())
    );
    assert_eq!(warned(&written.warnings, ROOT_INVALID), []);

    let (_installed, game_root) = installed(&accepted());
    let checked = check(&game_root);
    assert_eq!(checked.status, "checked");
    assert!(
        checked.root_files.contains(&CALIBRATION),
        "{:?}",
        checked.root_files
    );
    assert_eq!(warned(&checked.warnings, ROOT_INVALID), []);
}

// The hints that a page's marks lie too near their anchors, in order: each one's page, pointer and
// the largest factor its marks tell; every one an info of the feature package.
fn near(warnings: &[Outcome]) -> Vec<(Value, Value, Value)> {
    warnings
        .iter()
        .filter(|warning| warning.code().as_str() == MARKS_NEAR)
        .map(|warning| {
            assert_eq!(warning.category(), Category::Info);
            let value = |key: &str| warning.value(key).cloned().unwrap_or(Value::Null);
            assert_eq!(value("package_id"), json!(FEATURES));
            (
                value("page_id"),
                value("json_pointer"),
                value("factor_limit_milli"),
            )
        })
        .collect()
}

// Since 0.12.198: the marks of the accepted file lie near their anchors, and both tools say so of
// each page and refuse nothing. `home`: middles 24 and 8 from the base's middle and 14 and 9 from
// its start corner, 0.005 * 917 / 24 = 0.191. `menu`: the anchored mark's place is told down alone,
// 20 from the top, beside the 24 and 8: 0.005 * 1040 / 24 = 0.216. A page whose marks lie across
// the base from their anchors, 204 and 104 from the one and 222 and 120 from the other, tells a
// factor up to 0.005 * 116116 / 222 = 2.615 and has no hint; a refused file has none either.
#[test]
fn refine_marks_too_near_their_anchors_are_told_of_and_nothing_is_refused() {
    let expected = [
        (json!("home"), json!("/pages/0/marks"), json!(191)),
        (json!("menu"), json!("/pages/1/marks"), json!(216)),
    ];
    let (_temp, _out, result) = bundle(&accepted(), true);
    let written =
        result.unwrap_or_else(|error| panic!("package bundle: {}: {}", error.code, error.message));
    assert_eq!(written.status, "written");
    assert_eq!(near(&written.warnings), expected);
    let (_installed, game_root) = installed(&accepted());
    let checked = check(&game_root);
    assert_eq!(checked.status, "checked");
    assert_eq!(near(&checked.warnings), expected);

    let far = declaration(
        GAME,
        json!([{"page": "home", "marks": ["mark/far_start", "mark/far_end"]}]),
    );
    let (_installed, game_root) = installed(&far);
    let checked = check(&game_root);
    assert_eq!(warned(&checked.warnings, ROOT_INVALID), []);
    assert_eq!(near(&checked.warnings), []);

    let refused = declaration(
        GAME,
        json!([{"page": "lobby", "marks": ["mark/placed", "mark/edge"]}]),
    );
    let (_installed, game_root) = installed(&refused);
    let checked = check(&game_root);
    assert_eq!(warned(&checked.warnings, ROOT_INVALID).len(), 1);
    assert_eq!(near(&checked.warnings), []);
}

// A file whose first page `pages.json` does not list names a mark no target of the feature package
// has, and whose second names a colour probe, a template searched at two factors, one over the
// whole frame, one in a declared area without an anchor and one with its own anchor: `package
// bundle` refuses the bundle with the first problem, naming all six, and writes no `--out`;
// `standard-pack check` warns of each, in file order, and checks the root.
#[test]
fn c2a_each_problem_against_the_root_is_refused_or_warned_of_at_its_pointer() {
    let refused = declaration(
        GAME,
        json!([
            {"page": "lobby", "marks": ["mark/placed", "mark/absent"]},
            {"page": "menu", "marks": ["home_colour", "mark/scaled", "mark/whole", "mark/area",
                                       "mark/anchored"]}
        ]),
    );
    let expected = [
        ("display_calibration_page_unknown", "/pages/0/page"),
        ("display_calibration_mark_unknown", "/pages/0/marks/1"),
        ("display_calibration_mark_not_template", "/pages/1/marks/0"),
        ("display_calibration_mark_scaled", "/pages/1/marks/1"),
        ("display_calibration_mark_unboxed", "/pages/1/marks/2"),
        ("display_calibration_mark_unplaced", "/pages/1/marks/3"),
    ];

    let (_temp, out, result) = bundle(&refused, true);
    let error = result.expect_err("package bundle refuses the file");
    let (code, values) = refusal(&error);
    assert_eq!(code, ROOT_INVALID, "{}", error.message);
    assert_eq!(values["standard_pack_problem"], expected[0].0, "{values}");
    assert_eq!(values["json_pointer"], expected[0].1, "{values}");
    assert!(
        error.message.contains("6 problem(s) in all"),
        "{}",
        error.message
    );
    for (word, pointer) in expected {
        let issue = format!("standard_pack_problem={word} json_pointer={pointer}");
        assert!(error.message.contains(&issue), "{issue}: {}", error.message);
    }
    assert!(!out.exists(), "no --out is written");

    let (_installed, game_root) = installed(&refused);
    let checked = check(&game_root);
    assert_eq!(checked.status, "checked");
    assert_eq!(
        warned(&checked.warnings, ROOT_INVALID),
        expected
            .iter()
            .map(|(word, pointer)| (json!(word), json!(pointer)))
            .collect::<Vec<_>>()
    );
}

// A file given without the page list is refused by `package bundle` with `pages_missing` on the
// whole document, and a file of another game with `game_mismatch` at `/game`; neither writes
// `--out`.
#[test]
fn c2a_a_file_without_its_page_list_or_of_another_game_is_refused() {
    let (_temp, out, result) = bundle(&accepted(), false);
    let error = result.expect_err("package bundle refuses a file without the page list");
    let (code, values) = refusal(&error);
    assert_eq!(code, ROOT_INVALID, "{}", error.message);
    assert_eq!(values["standard_pack_problem"], "pages_missing", "{values}");
    assert_eq!(values["json_pointer"], "", "{values}");
    assert!(!out.exists(), "no --out is written");

    let other = declaration("other", accepted()["pages"].clone());
    let (_temp, out, result) = bundle(&other, true);
    let error = result.expect_err("package bundle refuses a file of another game");
    let (code, values) = refusal(&error);
    assert_eq!(code, ROOT_INVALID, "{}", error.message);
    assert_eq!(values["standard_pack_problem"], "game_mismatch", "{values}");
    assert_eq!(values["json_pointer"], "/game", "{values}");
    assert!(!out.exists(), "no --out is written");
}
