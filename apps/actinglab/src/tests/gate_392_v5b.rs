// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 V5b (the coordinator's rulings of 12-06, item 9; `contracts/runtime-config.md`,
// "Template variants", "Offline"; `contracts/package-reference.md`, "Template variants";
// `contracts/lab-operations.json`, the parameter `template_variants` and `package check`'s output):
// every offline reading of a saved frame that judges templates takes `--template-variants
// <name>[,<name>...]`, the template variants of the instance whose frame it is, and reads the
// package as it is prepared for such an instance; `package check` says how far a package's
// variants cover its templates.
// - `v5b_t1_a_reader_reads_the_variant_image_in_the_order_given`: on a frame that shows the badge
//   as only the variant `handset_a` holds it, `recognize` and `is-visible` miss the badge without
//   the option and see it with `handset_a`; with `handset_a,tablet_b` they see it and with
//   `tablet_b,handset_a` they do not (`tablet_b` holds the package's own image, and the first name
//   that holds an image decides); a name the package holds nothing under is passed over; the mark,
//   which `handset_a` does not hold, is read from the package's own image and seen.
// - `v5b_t2_page_detection_and_a_plan_see_the_page_the_variant_shows`: on that frame
//   `detect-page`, `current-page` and `observe` see the page that forbids the badge without the
//   option and the page that requires it with `handset_a`, and `ensure --dry-run` to that page
//   finds the instance already there; `layout probe`, which searches the whole frame, finds the
//   badge's image best where the mark lies without the option (the package's own badge is the
//   mark's picture) and where the badge lies with `handset_a`.
// - `v5b_t3_each_offline_row_names_the_variants_only_when_given`: on a frame of the package's own
//   images, each of the eleven rows that take the option answers `template_variants` with it and
//   has no such member without it, `recognize` otherwise the same; through `serve --stdio --front
//   mcp` `recognize` takes the member `template_variants`.
// - `v5b_t4_a_list_off_the_instance_keys_rule_is_refused`: a name with a capital on each of the
//   eleven rows is `validation_failed` naming the option `not_recognised`, before anything is read;
//   five names are `out_of_range` (1 to 4), a name twice `repeated`, an empty name `not_recognised`,
//   four names are taken; the `--capture` forms of the four verbs refuse it `conflicting` (`layout
//   probe` has no capture form).
// - `v5b_t5_package_check_answers_how_far_each_variant_covers_the_templates`: a package with two
//   variants answers `template_variants` `{templates: 2, variants: [{handset_a, covers 1},
//   {tablet_b, covers 2}]}`; the same package without them answers the members it answered
//   before and no `template_variants`; a variant image of another size is refused
//   `package_invalid` whose outcome names `package_template_variant_invalid`, `size_differs` and
//   the image's path.
// The packages and frames are synthetic and neutral: 8 x 8 checkerboards of black and white, each
// searched in exactly its own 8 x 8, so that a checkerboard and its inverse never match (a score of
// 0) and an image matches itself (a score of 1); the layout probe, which searches the whole frame,
// meets an exact match only where the image itself lies. No Runtime, no device, no OCR model, no
// clock. The checked package's helpers are `pub(super)` for the gate of a regression case's
// template variants (the coordinator's rulings of 12-08, B; `gate_lab_gaps_b.rs`).

use super::*;
use crate::cli_module::{self, serve};
use crate::offline_variants::{TEMPLATE_VARIANTS_FLAG, TEMPLATE_VARIANTS_MEMBER};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab_ops::initiator::ENVIRONMENT_VARIABLE;
use actingcommand_pack_containment::{PackContainmentCode, TemplateVariantProblem};
use std::collections::BTreeSet;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 16;
/// The side of the two checkerboards.
const SIDE: u32 = 8;
/// The first pixel of the frame tells its page, the second shows the button.
const ENTRY: [u8; 3] = [40, 90, 160];
const PAGE_A: [u8; 3] = [200, 60, 60];
const BUTTON: [u8; 3] = [60, 200, 60];

const BADGE: &str = "icon/badge";
const BADGE_ASSET: &str = "operations/task/assets/badge.png";
/// The badge's left edge on the frame, its top 0.
const BADGE_AT: u32 = 16;
const MARK: &str = "icon/mark";
const MARK_ASSET: &str = "operations/task/assets/mark.png";
/// The mark's left edge on the frame, its top 0.
const MARK_AT: u32 = 40;
/// The page that requires the badge beside the entry marker.
const ENTRY_PAGE: &str = "neutral/entry_page";
/// The page that has the entry marker and forbids the badge.
const PLAIN_PAGE: &str = "neutral/plain_page";
/// The variant that holds the badge inverted, as the variant frame shows it, and not the mark.
pub(super) const HANDSET: &str = "handset_a";
/// The variant that holds the badge and the mark as the package's own images.
pub(super) const TABLET: &str = "tablet_b";

/// The pixels of an 8 x 8 checkerboard of black and white, black at its top left, or white there
/// when `inverted`.
fn checkerboard(inverted: bool) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let black = (x + y).is_multiple_of(2) != inverted;
            pixels.extend(if black { [0_u8; 3] } else { [255_u8; 3] });
        }
    }
    pixels
}

/// `pixels` (RGB, row by row) as a PNG of `width` x `height`.
pub(super) fn png(width: u32, height: u32, pixels: Vec<u8>) -> Vec<u8> {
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

/// The checkerboard image of [`checkerboard`].
fn board(inverted: bool) -> Vec<u8> {
    png(SIDE, SIDE, checkerboard(inverted))
}

/// A saved frame: black, the entry marker at (0, 0), the button at (1, 0), the mark as the
/// package's own image at ([`MARK_AT`], 0) and the badge at ([`BADGE_AT`], 0), inverted (as only
/// [`HANDSET`] holds it) when `badge_inverted`, else as the package's own image.
fn scene_png(badge_inverted: bool) -> Vec<u8> {
    let mut pixels = vec![0_u8; (WIDTH * HEIGHT * 3) as usize];
    let mut put = |x: u32, y: u32, rgb: &[u8]| {
        let start = ((y * WIDTH + x) * 3) as usize;
        pixels[start..start + 3].copy_from_slice(rgb);
    };
    put(0, 0, &ENTRY);
    put(1, 0, &BUTTON);
    for (left, shown) in [
        (BADGE_AT, checkerboard(badge_inverted)),
        (MARK_AT, checkerboard(false)),
    ] {
        for y in 0..SIDE {
            for x in 0..SIDE {
                let start = ((y * SIDE + x) * 3) as usize;
                put(left + x, y, &shown[start..start + 3]);
            }
        }
    }
    png(WIDTH, HEIGHT, pixels)
}

/// The path, inside a package, of the image of the template at `template_path` below the variant
/// `name`.
pub(super) fn variant_entry(name: &str, template_path: &str) -> String {
    format!("resources/template_variants/{name}/{template_path}")
}

/// [`HANDSET`]'s badge, inverted, and [`TABLET`]'s badge and mark, the package's own images.
fn variants() -> Vec<(String, Vec<u8>)> {
    vec![
        (variant_entry(HANDSET, BADGE_ASSET), board(true)),
        (variant_entry(TABLET, BADGE_ASSET), board(false)),
        (variant_entry(TABLET, MARK_ASSET), board(false)),
    ]
}

/// `entries` as a ZIP, stored.
fn zipped(entries: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in &entries {
        zip.start_file(path.as_str(), options).expect("zip entry");
        zip.write_all(bytes).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// The package the readings read: its pages told apart by the frame's first pixel and the badge
/// (`entry_page` requires the badge, `plain_page` forbids it, `page_a` has its own marker); its
/// targets on the second pixel the same button, `ui/button` guarding `press_button` and `ui/free`
/// guarding nothing; the badge and the mark, black-first checkerboards, each searched in exactly
/// its own 8 x 8 at the threshold 0.9 (above a checkerboard's `ccorr_normed` flat-field floor,
/// 0.757); one navigation edge from the entry page to `page_a`; and the files `extra`.
fn package_bytes(extra: &[(String, Vec<u8>)]) -> Vec<u8> {
    let colour = |id: &str, x: i32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let button = |id: &str| {
        let mut target = colour(id, 1, BUTTON);
        target["click"] = json!({"x": 1, "y": 0, "width": 1, "height": 1});
        target
    };
    let template = |id: &str, path: &str, left: u32| {
        json!({"type": "template", "id": id, "template_path": path,
               "region": {"x": left, "y": 0, "width": SIDE, "height": SIDE}, "threshold": 0.9})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/entry_page", 0, ENTRY),
            colour("page/page_a", 0, PAGE_A),
            button("ui/button"),
            button("ui/free"),
            template(BADGE, BADGE_ASSET, BADGE_AT),
            template(MARK, MARK_ASSET, MARK_AT)
        ]
    });
    let task = json!({
        "schema_version": "0.6",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "goal": "neutral fixture",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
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
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        {"id": ENTRY_PAGE, "required": ["page/entry_page", BADGE]},
        {"id": PLAIN_PAGE, "required": ["page/entry_page"], "forbidden": [BADGE]},
        {"id": "neutral/page_a", "required": ["page/page_a"]}
    ]});
    let navigation = json!({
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
    });
    let encoded = |value: &Value| serde_json::to_vec(value).expect("JSON");
    let mut entries = vec![
        (
            "control.json".to_owned(),
            encoded(&json!({"game": "neutral", "server": "test", "entry_task_id": "task"})),
        ),
        (
            "resources/manifest.json".to_owned(),
            encoded(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        (
            "resources/operations/task/task.json".to_owned(),
            encoded(&task),
        ),
        (format!("resources/{BADGE_ASSET}"), board(false)),
        (format!("resources/{MARK_ASSET}"), board(false)),
        (
            "resources/recognition/neutral.test.pack.json".to_owned(),
            encoded(&pack),
        ),
        (
            "resources/recognition/neutral.test.pages.json".to_owned(),
            encoded(&pages),
        ),
        (
            "resources/navigation/neutral.test.navigation.json".to_owned(),
            encoded(&navigation),
        ),
    ];
    entries.extend(extra.iter().cloned());
    zipped(entries)
}

/// The side of the two templates of the checked package.
pub(super) const CHECKED_SIDE: usize = 16;
pub(super) const ICON_ASSET: &str = "recognition/assets/icon.png";
const PLATE_ASSET: &str = "recognition/assets/plate.png";

/// A square of `side` pixels drawn by `draw` (across, down), as a PNG.
fn image(side: usize, draw: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(side * side * 3);
    for down in 0..side {
        for across in 0..side {
            pixels.extend_from_slice(&draw(across, down));
        }
    }
    png(side as u32, side as u32, pixels)
}

/// Four flat quadrants of `side`, bright at the top left and the bottom right when
/// `bright_first`.
pub(super) fn quadrants(side: usize, bright_first: bool) -> Vec<u8> {
    image(side, move |across, down| {
        if ((across < side / 2) == (down < side / 2)) == bright_first {
            [230, 230, 230]
        } else {
            [30, 30, 30]
        }
    })
}

/// Horizontal stripes two pixels high, dark first.
fn stripes() -> Vec<u8> {
    image(CHECKED_SIDE, |_, down| {
        if (down / 2).is_multiple_of(2) {
            [30, 30, 30]
        } else {
            [230, 230, 230]
        }
    })
}

/// The package `package check` checks, a whole package a run admits: the page `home` requires its
/// mark and the template `plate`; its one operation from `home` to `terminal` is a `target_center`
/// click on the template `icon` its guard found; the icon and the plate, 16 x 16; and the files
/// `extra`.
pub(super) fn checked_package_bytes(extra: &[(String, Vec<u8>)]) -> Vec<u8> {
    let space = json!({"width": 160, "height": 90});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.test.variants",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 20_000,
        "timeout_ms": 30_000,
        "max_steps": 2
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "terminal",
        "operations": [{
            "id": "press_icon", "from": "home", "to": "terminal",
            "click": {"kind": "target_center", "target_id": "icon"},
            "guard": {"page_id": "home", "target_id": "icon",
                      "expected_rect": {"x": 0, "y": 0, "width": 160, "height": 90},
                      "verify_template": "icon"}
        }]
    });
    let mark = json!({"x": 0, "y": 0, "width": 1, "height": 1});
    let around = |left: usize| json!({"x": left - 4, "y": 16, "width": CHECKED_SIDE + 8, "height": CHECKED_SIDE + 8});
    let recognition = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home", "region": mark, "expected": [255, 0, 0]},
            {"type": "color", "id": "page/terminal", "region": mark, "expected": [0, 255, 0]},
            {"type": "template", "id": "icon", "template_path": ICON_ASSET,
             "region": around(40), "threshold": 0.9},
            {"type": "template", "id": "plate", "template_path": PLATE_ASSET,
             "region": around(100), "threshold": 0.9}
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home", "plate"], "optional": ["icon"],
             "forbidden": []},
            {"id": "neutral/terminal", "required": ["page/terminal"], "optional": [],
             "forbidden": []}
        ]
    });
    let encoded = |value: &Value| serde_json::to_vec(value).expect("package JSON");
    let mut entries = vec![
        ("control.json".to_owned(), encoded(&control)),
        (
            "resources/manifest.json".to_owned(),
            encoded(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        (
            "resources/operations/task/task.json".to_owned(),
            encoded(&task),
        ),
        (
            "resources/recognition/neutral.test.pack.json".to_owned(),
            encoded(&recognition),
        ),
        (
            "resources/recognition/neutral.test.pages.json".to_owned(),
            encoded(&pages),
        ),
        (
            format!("resources/{ICON_ASSET}"),
            quadrants(CHECKED_SIDE, false),
        ),
        (format!("resources/{PLATE_ASSET}"), stripes()),
    ];
    entries.extend(extra.iter().cloned());
    zipped(entries)
}

/// A context with no configuration, no recording session and an empty Runtime state root, and the
/// two saved frames. The fields drop in order, the environment lock last.
struct Isolated {
    /// The frame whose badge only [`HANDSET`] holds.
    variant_scene: String,
    /// The frame of the package's own images.
    own_scene: String,
    files: TempDir,
    _runtime_env: RuntimeStateEnvGuard,
    _runtime: TempDir,
    _app_env: TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Isolated {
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
        let write = |name: &str, bytes: Vec<u8>| {
            let path = files.path().join(name);
            fs::write(&path, bytes).unwrap();
            path.display().to_string()
        };
        let variant_scene = write("variant_scene.png", scene_png(true));
        let own_scene = write("own_scene.png", scene_png(false));
        Self {
            variant_scene,
            own_scene,
            files,
            _runtime_env: runtime_env,
            _runtime: runtime,
            _app_env: app_env,
            _guard: guard,
        }
    }

    /// `bytes` written as `<name>.zip`: its path.
    fn file(&self, name: &str, bytes: Vec<u8>) -> String {
        let path = self.files.path().join(format!("{name}.zip"));
        fs::write(&path, bytes).unwrap();
        path.display().to_string()
    }

    /// The command line `--json <words> --scene <scene> [--template-variants <variants>] --zip
    /// <package>`.
    fn line(
        &self,
        scene: &str,
        package: &str,
        words: &[&str],
        variants: Option<&str>,
    ) -> Vec<String> {
        let mut line = vec!["--json".to_owned()];
        line.extend(words.iter().map(|word| (*word).to_owned()));
        line.extend(["--scene".to_owned(), scene.to_owned()]);
        if let Some(variants) = variants {
            line.extend([TEMPLATE_VARIANTS_FLAG.to_owned(), variants.to_owned()]);
        }
        line.extend(["--zip".to_owned(), package.to_owned()]);
        line
    }

    /// The answer of `words` on `scene` with `package`, with `variants` when given: a success; its
    /// data.
    #[track_caller]
    fn answered(
        &self,
        scene: &str,
        package: &str,
        words: &[&str],
        variants: Option<&str>,
    ) -> Value {
        let result = run_cli(self.line(scene, package, words, variants), true);
        let shown = result.envelope_json();
        assert_eq!(result.exit_code(), 0, "{words:?}, {variants:?}: {shown}");
        result
            .envelope
            .data
            .clone()
            .unwrap_or_else(|| panic!("{words:?}, {variants:?}: no data: {shown}"))
    }
}

/// The eleven rows that take the option, each by the words of a line that evaluates a frame of the
/// package's own images and answers.
const ROWS: [&[&str]; 11] = [
    &["observe"],
    &["--dry-run", "do", "ui/free"],
    &["--dry-run", "ensure", ENTRY_PAGE],
    &["wait", "--page", ENTRY_PAGE, "--timeout-ms", "0"],
    &["recognize", "--target", "ui/free"],
    &["is-visible", "ui/free"],
    &["detect-page"],
    &["current-page"],
    &["--dry-run", "tap-target", "ui/free"],
    &["--dry-run", "navigate", "--to", ENTRY_PAGE],
    &["layout", "probe"],
];

/// The badge's mark on the entry page of a `layout probe` answer.
fn probed_badge(answer: &Value) -> Value {
    answer["pages"]
        .as_array()
        .and_then(|pages| pages.iter().find(|page| page["page"] == ENTRY_PAGE))
        .and_then(|page| page["marks"].as_array())
        .and_then(|marks| marks.iter().find(|mark| mark["id"] == BADGE))
        .cloned()
        .unwrap_or_else(|| panic!("no badge mark on the entry page: {answer}"))
}

#[test]
fn v5b_t1_a_reader_reads_the_variant_image_in_the_order_given() {
    let context = Isolated::new();
    let package = context.file("variants", package_bytes(&variants()));
    let scene = context.variant_scene.clone();
    let recognize = ["recognize", "--target", BADGE];

    // Without the option the package's own badge, the frame's inverse, is not seen.
    let without = context.answered(&scene, &package, &recognize, None);
    assert_eq!(without["passed"], json!(false), "{without}");
    assert!(without.get(TEMPLATE_VARIANTS_MEMBER).is_none(), "{without}");
    // `handset_a` holds the badge as the frame shows it.
    let handset = context.answered(&scene, &package, &recognize, Some(HANDSET));
    assert_eq!(handset["passed"], json!(true), "{handset}");
    assert_eq!(
        handset[TEMPLATE_VARIANTS_MEMBER],
        json!([HANDSET]),
        "{handset}"
    );
    // The first name, in the order given, that holds an image of the badge decides.
    let handset_first = format!("{HANDSET},{TABLET}");
    let first = context.answered(&scene, &package, &recognize, Some(&handset_first));
    assert_eq!(first["passed"], json!(true), "{first}");
    let tablet_first = format!("{TABLET},{HANDSET}");
    let second = context.answered(&scene, &package, &recognize, Some(&tablet_first));
    assert_eq!(second["passed"], json!(false), "{second}");
    assert_eq!(
        second[TEMPLATE_VARIANTS_MEMBER],
        json!([TABLET, HANDSET]),
        "{second}"
    );
    // A name the package holds no image under is passed over.
    let absent_first = format!("absent_c,{HANDSET}");
    let passed_over = context.answered(&scene, &package, &recognize, Some(&absent_first));
    assert_eq!(passed_over["passed"], json!(true), "{passed_over}");
    // The mark, which `handset_a` does not hold, is read from the package's own image.
    let mark = context.answered(
        &scene,
        &package,
        &["recognize", "--target", MARK],
        Some(HANDSET),
    );
    assert_eq!(mark["passed"], json!(true), "{mark}");

    let is_visible = ["is-visible", BADGE];
    let hidden = context.answered(&scene, &package, &is_visible, None);
    assert_eq!(hidden["visible"], json!(false), "{hidden}");
    assert!(hidden.get(TEMPLATE_VARIANTS_MEMBER).is_none(), "{hidden}");
    let visible = context.answered(&scene, &package, &is_visible, Some(HANDSET));
    assert_eq!(visible["visible"], json!(true), "{visible}");
    assert_eq!(
        visible[TEMPLATE_VARIANTS_MEMBER],
        json!([HANDSET]),
        "{visible}"
    );
}

#[test]
fn v5b_t2_page_detection_and_a_plan_see_the_page_the_variant_shows() {
    let context = Isolated::new();
    let package = context.file("variants", package_bytes(&variants()));
    let scene = context.variant_scene.clone();
    // The page that forbids the badge without the option, the page that requires it with
    // `handset_a`.
    let pages: [&[&str]; 3] = [&["detect-page"], &["current-page"], &["observe"]];
    for words in pages {
        let plain = context.answered(&scene, &package, words, None);
        assert_eq!(plain["page"], json!(PLAIN_PAGE), "{words:?}: {plain}");
        assert!(
            plain.get(TEMPLATE_VARIANTS_MEMBER).is_none(),
            "{words:?}: {plain}"
        );
        let entry = context.answered(&scene, &package, words, Some(HANDSET));
        assert_eq!(entry["page"], json!(ENTRY_PAGE), "{words:?}: {entry}");
        assert_eq!(
            entry[TEMPLATE_VARIANTS_MEMBER],
            json!([HANDSET]),
            "{words:?}: {entry}"
        );
    }
    // A plan to the page the badge tells finds the instance there.
    let plan = context.answered(
        &scene,
        &package,
        &["--dry-run", "ensure", ENTRY_PAGE],
        Some(HANDSET),
    );
    assert_eq!(plan["state"], json!("already_at_target"), "{plan}");
    assert_eq!(plan[TEMPLATE_VARIANTS_MEMBER], json!([HANDSET]), "{plan}");

    // The layout probe searches the whole frame with the badge's image: the package's own, which
    // is the mark's picture too, is best where the mark lies; `handset_a`'s is best where the badge
    // lies.
    let probe = ["layout", "probe", "--page", ENTRY_PAGE];
    let own = context.answered(&scene, &package, &probe, None);
    assert_eq!(probed_badge(&own)["best"]["x"], json!(MARK_AT), "{own}");
    assert!(own.get(TEMPLATE_VARIANTS_MEMBER).is_none(), "{own}");
    let handset = context.answered(&scene, &package, &probe, Some(HANDSET));
    assert_eq!(
        probed_badge(&handset)["best"]["x"],
        json!(BADGE_AT),
        "{handset}"
    );
    assert_eq!(
        handset[TEMPLATE_VARIANTS_MEMBER],
        json!([HANDSET]),
        "{handset}"
    );
}

#[test]
fn v5b_t3_each_offline_row_names_the_variants_only_when_given() {
    let context = Isolated::new();
    unsafe {
        env::remove_var(ENVIRONMENT_VARIABLE);
    }
    let package = context.file("variants", package_bytes(&variants()));
    // `tablet_b` holds the package's own images: every line answers as without it.
    let scene = context.own_scene.clone();
    for words in ROWS {
        let with = context.answered(&scene, &package, words, Some(TABLET));
        assert_eq!(
            with[TEMPLATE_VARIANTS_MEMBER],
            json!([TABLET]),
            "{words:?}: {with}"
        );
        let without = context.answered(&scene, &package, words, None);
        assert!(
            without.get(TEMPLATE_VARIANTS_MEMBER).is_none(),
            "{words:?}: {without}"
        );
    }
    // `recognize`'s answer holds no identifier a run mints: with the option it is the answer
    // without it and the member.
    let words = ROWS[4];
    let mut with = context.answered(&scene, &package, words, Some(TABLET));
    let member = with
        .as_object_mut()
        .expect("recognize answers an object")
        .remove(TEMPLATE_VARIANTS_MEMBER);
    assert_eq!(member, Some(json!([TABLET])), "{words:?}");
    assert_eq!(
        with,
        context.answered(&scene, &package, words, None),
        "{words:?}"
    );

    // The MCP face: `recognize` with the member `template_variants`, on the variant frame.
    let request = |variants: Option<&str>| {
        let mut params = json!({"target": BADGE, "scene": [context.variant_scene], "zip": package});
        if let Some(variants) = variants {
            params[TEMPLATE_VARIANTS_MEMBER] = json!(variants);
        }
        json!({"op": "recognize", "params": params})
    };
    let requests = [request(Some(HANDSET)), request(None)];
    let table = cli_module::table().expect("the operation table");
    let input = requests
        .iter()
        .map(|request| format!("{request}\n"))
        .collect::<String>();
    let mut output = Vec::new();
    let mut developer = Vec::new();
    serve::serve_as(
        table,
        Some(serve::Front::Mcp),
        input.as_bytes(),
        &mut output,
        &mut developer,
    )
    .expect("the loop ends");
    let printed = String::from_utf8(output).expect("UTF-8 lines");
    let envelopes = printed
        .lines()
        .map(|text| {
            serde_json::from_str::<Value>(text)
                .unwrap_or_else(|error| panic!("one JSON line ({error}): {text}"))
        })
        .collect::<Vec<_>>();
    assert_eq!(envelopes.len(), requests.len(), "one line each: {printed}");
    let named = &envelopes[0];
    assert_eq!(named["exit_code"], 0, "{named}");
    assert_eq!(named["line"]["passed"], json!(true), "{named}");
    assert_eq!(
        named["line"][TEMPLATE_VARIANTS_MEMBER],
        json!([HANDSET]),
        "{named}"
    );
    let plain = &envelopes[1];
    assert_eq!(plain["exit_code"], 0, "{plain}");
    assert_eq!(plain["line"]["passed"], json!(false), "{plain}");
    assert!(
        plain["line"].get(TEMPLATE_VARIANTS_MEMBER).is_none(),
        "{plain}"
    );
}

/// The refusal `result` is: `validation_failed` (exit 2), no data; the details that name the
/// argument (`detect-page`, `tap-target` and `navigate` carry them inside their trace's).
#[track_caller]
fn refusal(result: &CliResult, what: &str) -> Value {
    let shown = result.envelope_json();
    assert_eq!(result.exit_code(), 2, "{what}: {shown}");
    assert!(result.envelope.data.is_none(), "{what}: {shown}");
    let error = result
        .envelope
        .error
        .as_ref()
        .unwrap_or_else(|| panic!("{what} was not refused: {shown}"));
    assert_eq!(error.code, "validation_failed", "{what}: {shown}");
    let details = error.details.clone().unwrap_or(Value::Null);
    if details.get("blocked_error").is_some() {
        details["details"].clone()
    } else {
        details
    }
}

#[test]
fn v5b_t4_a_list_off_the_instance_keys_rule_is_refused() {
    let context = Isolated::new();
    let package = context.file("variants", package_bytes(&variants()));
    let scene = context.own_scene.clone();
    let named =
        |problem: &str| json!({"argument": TEMPLATE_VARIANTS_FLAG, "argument_problem": problem});
    // A capital is no byte of a variant name: refused on every row before anything is read.
    for words in ROWS {
        let result = run_cli(context.line(&scene, &package, words, Some("Handset")), true);
        assert_eq!(
            refusal(&result, &format!("{words:?} Handset")),
            named("not_recognised"),
            "{words:?}"
        );
    }
    let words = ROWS[4];
    let refused = |variants: &str| {
        let result = run_cli(context.line(&scene, &package, words, Some(variants)), true);
        refusal(&result, variants)
    };
    // More names than an instance names.
    let mut five = named("out_of_range");
    five["range_min"] = json!(1);
    five["range_max"] = json!(4);
    assert_eq!(refused("a,b,c,d,e"), five);
    // A name twice, and an empty name.
    assert_eq!(refused(&format!("{HANDSET},{HANDSET}")), named("repeated"));
    assert_eq!(refused(&format!(",{HANDSET}")), named("not_recognised"));
    // Four names are taken, in their order.
    let four = context.answered(&scene, &package, words, Some("a,b,c,d"));
    assert_eq!(
        four[TEMPLATE_VARIANTS_MEMBER],
        json!(["a", "b", "c", "d"]),
        "{four}"
    );

    // A live frame: the capture forms read the instance's own variants from no option.
    let live: [&[&str]; 6] = [
        &["observe", "--capture"],
        &["--dry-run", "do", "ui/free", "--capture"],
        &["do", "--tap", "1,0", "--capture"],
        &["--dry-run", "ensure", ENTRY_PAGE, "--capture"],
        &["ensure", ENTRY_PAGE, "--capture"],
        &["wait", "--page", ENTRY_PAGE, "--capture"],
    ];
    for words in live {
        let mut line = vec!["--json".to_owned()];
        line.extend(words.iter().map(|word| (*word).to_owned()));
        line.extend([TEMPLATE_VARIANTS_FLAG.to_owned(), HANDSET.to_owned()]);
        line.extend(["--zip".to_owned(), package.clone()]);
        let result = run_cli(line, true);
        let details = refusal(&result, &format!("{words:?}"));
        assert_eq!(
            (&details["argument"], &details["argument_problem"]),
            (&json!(TEMPLATE_VARIANTS_FLAG), &json!("conflicting")),
            "{words:?}: {details}"
        );
    }
}

/// The answer of `package check --package <package>`: exit 0 and its data, or exit 2 and the
/// refusal's error.
fn package_check(package: &str) -> CliResult {
    run_cli(["--json", "package", "check", "--package", package], true)
}

#[test]
fn v5b_t5_package_check_answers_how_far_each_variant_covers_the_templates() {
    let context = Isolated::new();
    let members = |data: &Value| {
        data.as_object()
            .expect("an object")
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>()
    };
    let before = BTreeSet::from(
        [
            "entry_task_id",
            "package_id",
            "server",
            "status",
            "warnings",
        ]
        .map(String::from),
    );

    // Without variants: the members every admitted package has, no `template_variants`.
    let plain = package_check(&context.file("plain", checked_package_bytes(&[])));
    let shown = plain.envelope_json();
    assert_eq!(plain.exit_code(), 0, "{shown}");
    let data = plain.envelope.data.clone().expect("the answer");
    assert_eq!(members(&data), before, "{shown}");

    // Two variants: `handset_a` holds the icon, `tablet_b` the icon and the plate.
    let two = [
        (
            variant_entry(HANDSET, ICON_ASSET),
            quadrants(CHECKED_SIDE, true),
        ),
        (
            variant_entry(TABLET, ICON_ASSET),
            quadrants(CHECKED_SIDE, false),
        ),
        (variant_entry(TABLET, PLATE_ASSET), stripes()),
    ];
    let covered = package_check(&context.file("covered", checked_package_bytes(&two)));
    let shown = covered.envelope_json();
    assert_eq!(covered.exit_code(), 0, "{shown}");
    let data = covered.envelope.data.clone().expect("the answer");
    let mut with = before.clone();
    with.insert(TEMPLATE_VARIANTS_MEMBER.to_owned());
    assert_eq!(members(&data), with, "{shown}");
    assert_eq!(
        data[TEMPLATE_VARIANTS_MEMBER],
        json!({
            "templates": 2,
            "variants": [
                {"name": HANDSET, "covers": 1},
                {"name": TABLET, "covers": 2}
            ]
        }),
        "{shown}"
    );

    // A variant image of another size: refused, naming the rule's word and the image.
    let small = variant_entry(HANDSET, ICON_ASSET);
    let refused = package_check(&context.file(
        "small",
        checked_package_bytes(&[(small.clone(), quadrants(CHECKED_SIDE / 2, true))]),
    ));
    let shown = refused.envelope_json();
    assert_eq!(refused.exit_code(), 2, "{shown}");
    let error = refused.envelope.error.as_ref().expect("a refusal");
    assert_eq!(error.code, "package_invalid", "{shown}");
    let details = error.details.clone().expect("its details");
    let code = PackContainmentCode::PackageTemplateVariantInvalid.as_str();
    assert_eq!(details["code"], json!(code), "{shown}");
    assert_eq!(details["outcome"]["code"], json!(code), "{shown}");
    assert_eq!(
        details["outcome"]["values"]["template_variant_problem"],
        json!(TemplateVariantProblem::SizeDiffers.as_str()),
        "{shown}"
    );
    assert_eq!(
        details["outcome"]["values"]["path"],
        json!(small),
        "{shown}"
    );
}
