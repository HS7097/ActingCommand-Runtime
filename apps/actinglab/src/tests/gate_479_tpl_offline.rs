// SPDX-License-Identifier: AGPL-3.0-only

// #479 TPL-OFFLINE (0.12.120; coordinator work order rd-1123/brief-479-tpl-offline.md;
// `contracts/runtime-config.md`, "Template allowance", "Offline"; `contracts/lab-operations.json`,
// the parameter `template_allowance_milli`): every offline reading of a saved frame that judges
// templates without an instance takes `--template-allowance-milli <n>`, the template allowance of
// the instance whose frame it is, and judges by the evaluator's own rule, the one a run of that
// instance judges by.
// - `tpl_offline_t1_a_badge_below_its_threshold_fails_without_and_passes_with_thirty`: on one saved
//   frame and one template whose threshold is 0.024 above the score it reaches there, `recognize`
//   and `is-visible` fail without the option, with 0 and with 20, and pass with 30, the evaluation
//   saying `reached` `allowance` (with 20 `neither`), its threshold the declared one; `detect-page`,
//   `current-page` and `observe` see the page that forbids the template without it and the page
//   that requires it with 30; `layout probe` probes the template under it; every answer given the
//   option names it (`template_allowance_milli`), and none without it.
// - `tpl_offline_t2_each_offline_row_names_the_allowance_only_when_given`: on a saved frame, each
//   of the eleven rows that take the option (`observe`, `do --dry-run`, `ensure --dry-run`, `wait`,
//   `recognize`, `is-visible`, `detect-page`, `current-page`, `tap-target --dry-run`, `navigate
//   --dry-run` and `layout probe`) answers `template_allowance_milli` 30 with it and has no such
//   member without it; `recognize`'s answer, which holds no identifier, is otherwise the same.
// - `tpl_offline_t3_an_allowance_outside_the_instance_range_is_refused`: 81, above the instance
//   key's 80, on each of the eleven rows, and a word that is no whole number, are refused before
//   anything is evaluated: `validation_failed` (exit 2) naming the option, `out_of_range` with
//   `range_min` 0 and `range_max` 80, or `wrong_type`; 80 is taken. Beside `--capture` the four
//   verbs refuse it, `conflicting`: their live forms read no allowance of a saved frame.
// - `tpl_offline_t4_without_the_option_the_answer_is_as_before`: without the option `recognize`'s
//   answer holds the members it held before (and, since 0.12.199, `smoothed_retry`, which every
//   answer of an offline reader has), its template evaluations none named `allowance`, and no answer
//   of the readers on the template mentions an allowance.
// - `tpl_offline_t5_the_mcp_face_takes_the_member`: through `serve --stdio --front mcp`, the row
//   `recognize` with `template_allowance_milli` 30 passes and names it, without it fails, and with
//   81 is refused `validation_failed`.
// The package and the frame are synthetic and neutral: a black 64 x 16 frame with a page marker, a
// button and a patterned 8 x 6 badge whose right half is dimmed to three tenths, so that the badge
// template scores below 1 there; its score is read from the evaluation itself. No Runtime, no
// device, no OCR model, no clock.

use super::*;
use crate::cli_module::{self, serve};
use crate::readonly_cli::{TEMPLATE_ALLOWANCE_FLAG, TEMPLATE_ALLOWANCE_MEMBER};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab_ops::initiator::ENVIRONMENT_VARIABLE;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 16;
const BADGE_WIDTH: u32 = 8;
const BADGE_HEIGHT: u32 = 6;
/// The badge's top left corner on the frame.
const BADGE_AT: (u32, u32) = (20, 2);
/// The first pixel of the frame tells its page, the second shows the button.
const ENTRY: [u8; 3] = [40, 90, 160];
const PAGE_A: [u8; 3] = [200, 60, 60];
const BUTTON: [u8; 3] = [60, 200, 60];

const BADGE: &str = "icon/badge";
const BADGE_ASSET: &str = "operations/task/assets/badge.png";
/// The page that requires the badge beside the entry marker.
const ENTRY_PAGE: &str = "neutral/entry_page";
/// The page that has the entry marker and forbids the badge.
const PLAIN_PAGE: &str = "neutral/plain_page";
/// The threshold the badge reaches with no allowance: above the template's flat-field floor
/// (about 0.57, below) and below the score its dimmed copy reaches on the frame (about 0.88).
const LOW_THRESHOLD: f64 = 0.75;

/// The badge's pixels: one bright pixel in four on a nearly black ground (never black), a sparse
/// pattern whose flat-field score is about 0.52, so that a package may declare its template with
/// a threshold from about 0.57 up (REC-7: a `ccorr_normed` threshold lies at least 0.05 above the
/// template's flat-field score; a smooth pattern's is above 0.9, which leaves no threshold this
/// gate could use). Each half holds one bright pixel a row, so the halves weigh the same.
/// `dimmed` takes its right half to three tenths of its brightness.
fn badge(dimmed: bool) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..BADGE_HEIGHT {
        for x in 0..BADGE_WIDTH {
            let pixel = if (x + 3 * y) % 4 == 0 {
                [
                    (200 + (x * 7 + y * 5) % 50) as u8,
                    (180 + (x * 3 + y * 11) % 60) as u8,
                    (160 + (x * 13 + y * 2) % 80) as u8,
                ]
            } else {
                [3, 3, 3]
            };
            if dimmed && x >= BADGE_WIDTH / 2 {
                pixels.extend(pixel.map(|value| (u16::from(value) * 3 / 10) as u8));
            } else {
                pixels.extend_from_slice(&pixel);
            }
        }
    }
    pixels
}

/// `pixels` (RGB, row by row) as a PNG of `width` x `height`.
fn png(width: u32, height: u32, pixels: Vec<u8>) -> Vec<u8> {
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

/// The saved frame: black, the entry marker at (0, 0), the button at (1, 0) and the dimmed badge
/// at [`BADGE_AT`].
fn scene_png() -> Vec<u8> {
    let mut pixels = vec![0_u8; (WIDTH * HEIGHT * 3) as usize];
    let mut put = |x: u32, y: u32, rgb: &[u8]| {
        let start = ((y * WIDTH + x) * 3) as usize;
        pixels[start..start + 3].copy_from_slice(rgb);
    };
    put(0, 0, &ENTRY);
    put(1, 0, &BUTTON);
    let icon = badge(true);
    for y in 0..BADGE_HEIGHT {
        for x in 0..BADGE_WIDTH {
            let start = ((y * BADGE_WIDTH + x) * 3) as usize;
            put(BADGE_AT.0 + x, BADGE_AT.1 + y, &icon[start..start + 3]);
        }
    }
    png(WIDTH, HEIGHT, pixels)
}

/// The package: its pages told apart by the frame's first pixel and the badge (`entry_page`
/// requires the badge, `plain_page` forbids it, `page_a` has its own marker); its targets on the
/// second pixel are the same button, `ui/button` guarding `press_button` and `ui/free` guarding
/// nothing; the badge template, undimmed, at `threshold`, searched around the badge; one
/// navigation edge from the entry page to `page_a`.
fn package_bytes(threshold: f64) -> Vec<u8> {
    let colour = |id: &str, x: i32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let button = |id: &str| {
        let mut target = colour(id, 1, BUTTON);
        target["click"] = json!({"x": 1, "y": 0, "width": 1, "height": 1});
        target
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
            {"type": "template", "id": BADGE, "template_path": BADGE_ASSET,
             "region": {"x": 16, "y": 0, "width": 16, "height": 12}, "threshold": threshold}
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
    let entries = [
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
        (
            format!("resources/{BADGE_ASSET}"),
            png(BADGE_WIDTH, BADGE_HEIGHT, badge(false)),
        ),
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
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, bytes) in &entries {
        zip.start_file(path.as_str(), options).expect("zip entry");
        zip.write_all(bytes).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// A context with no configuration, no recording session and an empty Runtime state root, and the
/// saved frame. The fields drop in order, the environment lock last.
struct Isolated {
    scene: String,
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
        let scene = files.path().join("scene.png");
        fs::write(&scene, scene_png()).unwrap();
        Self {
            scene: scene.display().to_string(),
            files,
            _runtime_env: runtime_env,
            _runtime: runtime,
            _app_env: app_env,
            _guard: guard,
        }
    }

    /// The package of the badge at `threshold`, written as `<name>.zip`: its path.
    fn package(&self, name: &str, threshold: f64) -> String {
        let path = self.files.path().join(format!("{name}.zip"));
        fs::write(&path, package_bytes(threshold)).unwrap();
        path.display().to_string()
    }

    /// The command line `--json <words> --scene <scene> [--template-allowance-milli <allowance>]
    /// --zip <package>`.
    fn line(&self, package: &str, words: &[&str], allowance: Option<&str>) -> Vec<String> {
        let mut line = vec!["--json".to_owned()];
        line.extend(words.iter().map(|word| (*word).to_owned()));
        line.extend(["--scene".to_owned(), self.scene.clone()]);
        if let Some(allowance) = allowance {
            line.extend([TEMPLATE_ALLOWANCE_FLAG.to_owned(), allowance.to_owned()]);
        }
        line.extend(["--zip".to_owned(), package.to_owned()]);
        line
    }

    /// The answer of `words` on the saved frame with `package`, with `allowance` when given: a
    /// success; its data.
    #[track_caller]
    fn answered(&self, package: &str, words: &[&str], allowance: Option<&str>) -> Value {
        let result = run_cli(self.line(package, words, allowance), true);
        let shown = result.envelope_json();
        assert_eq!(result.exit_code(), 0, "{words:?}, {allowance:?}: {shown}");
        result
            .envelope
            .data
            .clone()
            .unwrap_or_else(|| panic!("{words:?}, {allowance:?}: no data: {shown}"))
    }
}

/// The badge's score on the saved frame, as `recognize` reads it from a package whose threshold
/// it reaches; the fixture keeps it low enough that a threshold above it is one.
#[track_caller]
fn badge_score(context: &Isolated) -> f64 {
    let low = context.package("low", LOW_THRESHOLD);
    let answer = context.answered(&low, &["recognize", "--target", BADGE], None);
    assert_eq!(answer["passed"], json!(true), "{answer}");
    let score = answer["template"]["score"].as_f64().expect("a score");
    assert!(
        score > LOW_THRESHOLD && score < 0.95,
        "the dimmed badge scores {score}"
    );
    score
}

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
fn tpl_offline_t1_a_badge_below_its_threshold_fails_without_and_passes_with_thirty() {
    let context = Isolated::new();
    let tight = context.package("tight", badge_score(&context) + 0.024);

    let recognize = ["recognize", "--target", BADGE];
    let without = context.answered(&tight, &recognize, None);
    assert_eq!(without["passed"], json!(false), "{without}");
    assert!(without["template"].get("allowance").is_none(), "{without}");
    assert!(
        without.get(TEMPLATE_ALLOWANCE_MEMBER).is_none(),
        "{without}"
    );
    // 0 is no allowance: the bar is the threshold, and the answer names the 0 it was given.
    let none = context.answered(&tight, &recognize, Some("0"));
    assert_eq!(none["passed"], json!(false), "{none}");
    assert!(none["template"].get("allowance").is_none(), "{none}");
    assert_eq!(none[TEMPLATE_ALLOWANCE_MEMBER], json!(0), "{none}");
    // 20 does not reach the score either.
    let twenty = context.answered(&tight, &recognize, Some("20"));
    assert_eq!(twenty["passed"], json!(false), "{twenty}");
    assert_eq!(
        twenty["template"]["allowance"],
        json!({"allowance_milli": 20, "reached": "neither"}),
        "{twenty}"
    );
    assert_eq!(twenty[TEMPLATE_ALLOWANCE_MEMBER], json!(20), "{twenty}");
    // 30 does, by the allowance alone; the declared threshold stays.
    let thirty = context.answered(&tight, &recognize, Some("30"));
    assert_eq!(thirty["passed"], json!(true), "{thirty}");
    let reached = json!({"allowance_milli": 30, "reached": "allowance"});
    assert_eq!(thirty["template"]["allowance"], reached, "{thirty}");
    assert_eq!(
        thirty["evaluation"]["template"]["allowance"], reached,
        "{thirty}"
    );
    let score = thirty["template"]["score"].as_f64().expect("a score");
    let threshold = thirty["template"]["threshold"]
        .as_f64()
        .expect("a threshold");
    assert!(score < threshold, "{thirty}");
    assert_eq!(thirty[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{thirty}");

    let is_visible = ["is-visible", BADGE];
    let hidden = context.answered(&tight, &is_visible, None);
    assert_eq!(hidden["visible"], json!(false), "{hidden}");
    assert!(hidden.get(TEMPLATE_ALLOWANCE_MEMBER).is_none(), "{hidden}");
    let visible = context.answered(&tight, &is_visible, Some("30"));
    assert_eq!(visible["visible"], json!(true), "{visible}");
    assert_eq!(visible["evaluation"]["template"]["allowance"], reached);
    assert_eq!(visible[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{visible}");

    // The page that forbids the badge without the allowance, the page that requires it with 30:
    // the required mark is seen and the forbidden one counted present by the allowance alone.
    let pages: [&[&str]; 3] = [&["detect-page"], &["current-page"], &["observe"]];
    for words in pages {
        let plain = context.answered(&tight, words, None);
        assert_eq!(plain["page"], json!(PLAIN_PAGE), "{words:?}: {plain}");
        assert!(
            plain.get(TEMPLATE_ALLOWANCE_MEMBER).is_none(),
            "{words:?}: {plain}"
        );
        let entry = context.answered(&tight, words, Some("30"));
        assert_eq!(entry["page"], json!(ENTRY_PAGE), "{words:?}: {entry}");
        assert_eq!(
            entry[TEMPLATE_ALLOWANCE_MEMBER],
            json!(30),
            "{words:?}: {entry}"
        );
    }

    // The probe judges the badge under the allowance it was given.
    let probe = ["layout", "probe", "--page", ENTRY_PAGE];
    let unallowed = context.answered(&tight, &probe, None);
    assert!(
        probed_badge(&unallowed).get("allowance").is_none(),
        "{unallowed}"
    );
    assert!(
        unallowed.get(TEMPLATE_ALLOWANCE_MEMBER).is_none(),
        "{unallowed}"
    );
    let allowed = context.answered(&tight, &probe, Some("30"));
    assert_eq!(
        probed_badge(&allowed)["allowance"]["allowance_milli"],
        json!(30),
        "{allowed}"
    );
    assert_eq!(allowed[TEMPLATE_ALLOWANCE_MEMBER], json!(30), "{allowed}");
}

/// The eleven rows that take the option, each by the words of a line that evaluates the saved
/// frame and answers.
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

#[test]
fn tpl_offline_t2_each_offline_row_names_the_allowance_only_when_given() {
    let context = Isolated::new();
    // The badge reaches its threshold with no allowance: every line answers the same page.
    let low = context.package("low", LOW_THRESHOLD);
    for words in ROWS {
        let with = context.answered(&low, words, Some("30"));
        assert_eq!(
            with[TEMPLATE_ALLOWANCE_MEMBER],
            json!(30),
            "{words:?}: {with}"
        );
        let without = context.answered(&low, words, None);
        assert!(
            without.get(TEMPLATE_ALLOWANCE_MEMBER).is_none(),
            "{words:?}: {without}"
        );
    }
    // `recognize`'s answer holds no identifier a run mints: with the option it is the answer
    // without it and the member.
    let words = ROWS[4];
    let mut with = context.answered(&low, words, Some("30"));
    let member = with
        .as_object_mut()
        .expect("recognize answers an object")
        .remove(TEMPLATE_ALLOWANCE_MEMBER);
    assert_eq!(member, Some(json!(30)), "{words:?}");
    assert_eq!(with, context.answered(&low, words, None), "{words:?}");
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
fn tpl_offline_t3_an_allowance_outside_the_instance_range_is_refused() {
    let context = Isolated::new();
    let low = context.package("low", LOW_THRESHOLD);
    for words in ROWS {
        let result = run_cli(context.line(&low, words, Some("81")), true);
        let named = refusal(&result, &format!("{words:?} 81"));
        assert_eq!(
            named,
            json!({
                "argument": TEMPLATE_ALLOWANCE_FLAG,
                "argument_problem": "out_of_range",
                "range_min": 0,
                "range_max": 80
            }),
            "{words:?}"
        );
    }
    let words = ROWS[4];
    let result = run_cli(context.line(&low, words, Some("thirty")), true);
    let named = refusal(&result, "a word that is no whole number");
    assert_eq!(
        named,
        json!({"argument": TEMPLATE_ALLOWANCE_FLAG, "argument_problem": "wrong_type"})
    );
    // The key's most is taken.
    let most = context.answered(&low, words, Some("80"));
    assert_eq!(most[TEMPLATE_ALLOWANCE_MEMBER], json!(80), "{most}");

    // A live frame: the capture forms read no allowance of a saved frame.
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
        line.extend([TEMPLATE_ALLOWANCE_FLAG.to_owned(), "30".to_owned()]);
        line.extend(["--zip".to_owned(), low.clone()]);
        let result = run_cli(line, true);
        let named = refusal(&result, &format!("{words:?}"));
        assert_eq!(
            (&named["argument"], &named["argument_problem"]),
            (&json!(TEMPLATE_ALLOWANCE_FLAG), &json!("conflicting")),
            "{words:?}: {named}"
        );
    }
}

#[test]
fn tpl_offline_t4_without_the_option_the_answer_is_as_before() {
    let context = Isolated::new();
    let tight = context.package("tight", badge_score(&context) + 0.024);
    let recognized = context.answered(&tight, &["recognize", "--target", BADGE], None);
    assert_eq!(
        members(&recognized),
        [
            "target",
            "passed",
            "message",
            "matched_rect",
            "template",
            "color",
            "evaluation",
            "match_metric",
            "smoothed_retry"
        ],
        "{recognized}"
    );
    let template = [
        "x",
        "y",
        "width",
        "height",
        "score",
        "raw_score",
        "threshold",
    ];
    assert_eq!(members(&recognized["template"]), template, "{recognized}");
    assert_eq!(
        members(&recognized["evaluation"]["template"]),
        template,
        "{recognized}"
    );
    let readers: [&[&str]; 4] = [
        &["recognize", "--target", BADGE],
        &["is-visible", BADGE],
        &["detect-page"],
        &["current-page"],
    ];
    for words in readers {
        let answer = context.answered(&tight, words, None);
        let text = serde_json::to_string(&answer).expect("JSON");
        assert!(!text.contains("allowance"), "{words:?}: {text}");
    }
}

#[test]
fn tpl_offline_t5_the_mcp_face_takes_the_member() {
    let context = Isolated::new();
    unsafe {
        env::remove_var(ENVIRONMENT_VARIABLE);
    }
    let tight = context.package("tight", badge_score(&context) + 0.024);
    let request = |allowance: Option<u32>| {
        let mut params = json!({"target": BADGE, "scene": [context.scene], "zip": tight});
        if let Some(allowance) = allowance {
            params[TEMPLATE_ALLOWANCE_MEMBER] = json!(allowance);
        }
        json!({"op": "recognize", "params": params})
    };
    let requests = [request(Some(30)), request(None), request(Some(81))];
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

    let allowed = &envelopes[0];
    assert_eq!(allowed["exit_code"], 0, "{allowed}");
    assert_eq!(allowed["line"]["passed"], json!(true), "{allowed}");
    assert_eq!(
        allowed["line"][TEMPLATE_ALLOWANCE_MEMBER],
        json!(30),
        "{allowed}"
    );
    assert_eq!(
        allowed["line"]["template"]["allowance"]["reached"],
        json!("allowance"),
        "{allowed}"
    );
    let plain = &envelopes[1];
    assert_eq!(plain["exit_code"], 0, "{plain}");
    assert_eq!(plain["line"]["passed"], json!(false), "{plain}");
    assert!(
        plain["line"].get(TEMPLATE_ALLOWANCE_MEMBER).is_none(),
        "{plain}"
    );
    // actinglab's own line exits 1 for every refusal; the envelope says so.
    let refused = &envelopes[2];
    assert_eq!(refused["exit_code"], 1, "{refused}");
    assert_eq!(
        refused["line"]["outcome"]["code"], "validation_failed",
        "{refused}"
    );
}
