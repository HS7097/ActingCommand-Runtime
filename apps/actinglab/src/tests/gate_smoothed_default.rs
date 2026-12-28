// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.199 (contracts/runtime-config.md, "A second comparison on a resampled frame",
// "Offline"; contracts/actinglab-capabilities.md): an offline reading of a saved frame compares a
// template short of its bar once, as the Runtime ships, and a second time, both sides smoothed, only
// with `--smoothed-retry`; the answer, and the details of a refusal the reading decided, say which
// (`smoothed_retry`). Until then every one of them compared the second time and said nothing of it.
//
// One synthetic picture for all: 128x72, each pixel of a 64x36 base twice, a flat ground with the
// texture `grain` as a resampled frame softens it. The package `neutral.smoothed.a` tells its page
// `home` by the first pixel's colour and by the texture as it was before, at 0.75: 0.61 as it is and
// 0.90 with both sides smoothed (the picture of `gate_522_c4`'s page check). No text recognition, no
// Runtime, no device, no clock.
// - `smoothed_default_the_readers_compare_once_unless_told_otherwise`: `recognize`, `is-visible`,
//   `detect-page` and `current-page`.
// - `smoothed_default_the_scene_forms_compare_once_unless_told_otherwise`: `ensure --dry-run` plans
//   from no page and refuses; `observe` sees no page; with the switch both see `home`.
// - `smoothed_default_a_run_of_regression_cases_compares_once_unless_told_otherwise`: a case whose
//   page is `home` fails and passes, one switch for the run.
// - `smoothed_default_a_replay_compares_once_unless_told_otherwise`: the guarded press on `home` is
//   not made and is made.
// - `smoothed_default_the_switch_is_refused_where_no_saved_frame_is_judged`: beside `--capture`,
//   without `--scene`, with `--check-pages`, twice, and by a command that compares once in any case.

use super::*;
use crate::offline_rule::{SMOOTHED_RETRY_FLAG, SMOOTHED_RETRY_MEMBER};
use actingcommand_recognition::smoothing::smooth_gray_pixels;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const PACKAGE: &str = "neutral.smoothed.a";
const HOME: &str = "neutral/home";
const OTHER: &str = "neutral/other";
const HOME_COLOUR: [u8; 3] = [0, 0, 255];
const OTHER_COLOUR: [u8; 3] = [255, 0, 0];
const GO_COLOUR: [u8; 3] = [0, 255, 0];
/// The package's base; the picture shows each of its pixels twice along each axis.
const BASE: (usize, usize) = (64, 36);
/// The texture's side, and its first corner in the base.
const GRAIN: usize = 10;
const GRAIN_AT: (usize, usize) = (26, 4);
/// Where the mark of the press starts along the first row.
const GO_AT: usize = 60;
/// The texture's bar.
const BAR: f64 = 0.75;
/// A line without the switch and with it, and whether it then finds the texture.
const GIVEN: [(&[&str], bool); 2] = [(&[], false), (&[SMOOTHED_RETRY_FLAG], true)];

/// The texture: no two neighbours alike.
fn texture(x: usize, y: usize) -> u8 {
    (40 + (x * 53 + y * 97 + (x * y % 7) * 29 + ((x + 2 * y) % 5) * 41) % 176) as u8
}

fn sharp() -> Vec<u8> {
    (0..GRAIN * GRAIN)
        .map(|i| texture(i % GRAIN, i / GRAIN))
        .collect()
}

/// The picture, its first corner in the colour `page`.
fn frame(page: [u8; 3]) -> Vec<u8> {
    let side = GRAIN as u32;
    let softened = smooth_gray_pixels(&sharp(), (side, side)).expect("the softened texture");
    let (width, height) = (2 * BASE.0, 2 * BASE.1);
    let within = |at: usize, from: usize| at.checked_sub(from).filter(|off| *off < GRAIN);
    let pixels = (0..width * height)
        .map(|i| {
            let (x, y) = (i % width / 2, i / width / 2);
            if y < 2 && x < 2 {
                return page;
            }
            if y < 2 && (GO_AT..GO_AT + 2).contains(&x) {
                return GO_COLOUR;
            }
            match (within(x, GRAIN_AT.0), within(y, GRAIN_AT.1)) {
                (Some(column), Some(row)) => [softened[row * GRAIN + column]; 3],
                _ => [128; 3],
            }
        })
        .collect::<Vec<_>>();
    encode_rgb_png(width as u32, height as u32, &pixels)
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
    fs::write(path, bytes).expect("the file written");
}

fn write_json(path: &Path, value: &Value) {
    write(path, &serde_json::to_vec_pretty(value).expect("JSON"));
}

/// The package as a source directory at `root`: the pages `home` and `other`, and the press on the
/// mark `go` from the one to the other, guarded by both.
fn write_package(root: &Path) {
    let space = json!({"width": BASE.0, "height": BASE.1});
    let probe = |id: &str, x: usize, expected: [u8; 3]| {
        json!({
            "id": id,
            "region": {"mode": "rect", "rect": {"x": x, "y": 0, "width": 1, "height": 1}},
            "expected": expected
        })
    };
    write_json(
        &root.join("control.json"),
        &json!({
            "schema_version": "Lab-1y.control.v2",
            "package_id": PACKAGE,
            "execution_mode": "navigable_route",
            "game": "neutral",
            "server": "test",
            "resolution": space,
            "entry_task_id": "task",
            "capture_interval_ms": 10,
            "step_timeout_ms": 600,
            "timeout_ms": 8000,
            "max_steps": 2
        }),
    );
    write_json(
        &root.join("resources/operations/resources.json"),
        &json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
    );
    let task = root.join("resources/operations/task");
    write_json(
        &task.join("task.json"),
        &json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "locale": "en-US",
            "goal": "a page told by a template a resampled frame softens",
            "coordinate_space": space,
            "defaults": {
                "template_threshold": 0.9,
                "color_max_distance": 0.0,
                "match_metric": "ccoeff_normed"
            },
            "color_probes": [
                probe("home_colour", 0, HOME_COLOUR),
                probe("other_colour", 0, OTHER_COLOUR),
                probe("go", GO_AT, GO_COLOUR)
            ],
            "verify_templates": [{
                "id": "grain",
                "template": "assets/grain.png",
                "threshold": BAR,
                "region": {"mode": "rect", "rect": {"x": 22, "y": 0, "width": 20, "height": 18}}
            }],
            "page_rules": {
                "home": {"required": ["home_colour", "grain"]},
                "other": {"required": ["other_colour"]}
            },
            "entry_page": "home",
            "target_page": "other",
            "operations": [{
                "id": "open_other",
                "from": "home",
                "to": "other",
                "click": {"kind": "point", "x": GO_AT, "y": 0},
                "guard": {
                    "page_id": "home",
                    "target_id": "go",
                    "expected_rect": {"x": GO_AT, "y": 0, "width": 1, "height": 1},
                    "color_probe": "go"
                },
                "retryable": false
            }]
        }),
    );
    let picture = sharp()
        .into_iter()
        .map(|gray| [gray; 3])
        .collect::<Vec<_>>();
    write(
        &task.join("assets/grain.png"),
        &encode_rgb_png(GRAIN as u32, GRAIN as u32, &picture),
    );
}

/// A checkout with the package, and the picture beside it, with no configuration and an empty
/// Runtime state root. The fields drop in order, the environment lock last.
struct Bench {
    files: TempDir,
    _runtime: RuntimeStateEnvGuard,
    _app: TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Bench {
    fn new() -> Self {
        let guard = env_lock();
        let app = set_isolated_app_env();
        set_missing_config_env();
        let files = TempDir::new().expect("a temporary directory");
        let runtime = use_runtime_state_root(files.path());
        let bench = Self {
            files,
            _runtime: runtime,
            _app: app,
            _guard: guard,
        };
        write_package(&bench.package());
        write(&bench.scene(), &frame(HOME_COLOUR));
        bench
    }

    fn repo(&self) -> PathBuf {
        self.files.path().join("repo")
    }

    fn package(&self) -> PathBuf {
        self.repo().join("packs").join(PACKAGE)
    }

    fn scene(&self) -> PathBuf {
        self.files.path().join("frame.png")
    }

    /// `words` on the picture and the package, then `more`.
    fn read(&self, words: &[&str], more: &[&str]) -> CliResult {
        let (scene, package) = (self.scene(), self.package());
        let mut line = vec!["--json"];
        line.extend(words);
        line.extend(["--scene", text(&scene), "--package", text(&package)]);
        line.extend(more);
        run_cli(line, true)
    }
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

#[track_caller]
fn answered(result: CliResult) -> Value {
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    result.envelope.data.clone().expect("an answer")
}

/// The details of the refusal `result` is, which has the code `code`.
#[track_caller]
fn refused(result: CliResult, code: &str) -> Value {
    let shown = result.envelope_json();
    assert_ne!(result.exit_code(), 0, "{shown}");
    let error = result.envelope.error.as_ref().expect("a refusal");
    assert_eq!(error.code, code, "{shown}");
    error.details.clone().unwrap_or(Value::Null)
}

#[test]
fn smoothed_default_the_readers_compare_once_unless_told_otherwise() {
    let bench = Bench::new();
    let recognize = ["recognize", "--target", "grain"];

    let once = answered(bench.read(&recognize, &[]));
    assert_eq!(once["passed"], false, "{once}");
    assert_eq!(once[SMOOTHED_RETRY_MEMBER], false, "{once}");
    let short = |answer: &Value| answer["template"]["score"].as_f64().expect("a score") < BAR;
    assert!(short(&once), "{once}");
    assert!(once["template"].get("smoothed").is_none(), "{once}");

    let twice = answered(bench.read(&recognize, &[SMOOTHED_RETRY_FLAG]));
    assert_eq!(twice["passed"], true, "{twice}");
    assert_eq!(twice[SMOOTHED_RETRY_MEMBER], true, "{twice}");
    assert!(!short(&twice), "{twice}");
    assert!(twice["template"]["smoothed"].is_object(), "{twice}");

    let readers: [(&[&str], &str); 3] = [
        (&["is-visible", "grain"], "visible"),
        (&["detect-page"], "matched"),
        (&["current-page"], "matched"),
    ];
    for (words, found) in readers {
        for (more, expected) in GIVEN {
            let answer = answered(bench.read(words, more));
            assert_eq!(answer[found], expected, "{words:?} {more:?}: {answer}");
            assert_eq!(
                answer[SMOOTHED_RETRY_MEMBER], expected,
                "{words:?} {more:?}: {answer}"
            );
        }
    }
}

#[test]
fn smoothed_default_the_scene_forms_compare_once_unless_told_otherwise() {
    let bench = Bench::new();
    let ensure = ["--dry-run", "ensure", HOME];

    let details = refused(bench.read(&ensure, &[]), "current_page_unknown");
    assert_eq!(details[SMOOTHED_RETRY_MEMBER], false, "{details}");

    let answer = answered(bench.read(&ensure, &[SMOOTHED_RETRY_FLAG]));
    assert_eq!(answer["state"], "already_at_target", "{answer}");
    assert_eq!(answer["page"], HOME, "{answer}");
    assert_eq!(answer[SMOOTHED_RETRY_MEMBER], true, "{answer}");

    // `observe` judges its page on a copy of the frame, which is a resampled one too.
    let observe = ["--verbose", "observe"];
    let once = answered(bench.read(&observe, &[]));
    assert_eq!(once["page"], "unknown", "{once}");
    assert_eq!(once[SMOOTHED_RETRY_MEMBER], false, "{once}");
    let twice = answered(bench.read(&observe, &[SMOOTHED_RETRY_FLAG]));
    assert_eq!(twice["page"], HOME, "{twice}");
    assert_eq!(twice[SMOOTHED_RETRY_MEMBER], true, "{twice}");
}

#[test]
fn smoothed_default_a_run_of_regression_cases_compares_once_unless_told_otherwise() {
    let bench = Bench::new();
    let scene = fs::read(bench.scene()).expect("the picture");
    let case = bench.repo().join("regression/neutral/softened");
    write(&case.join("scene.png"), &scene);
    let rect = |x: usize, y: usize, side: usize| {
        json!({"x": 2 * x, "y": 2 * y, "width": 2 * side, "height": 2 * side,
               "content": "neutral patch"})
    };
    write_json(
        &case.join("case.json"),
        &json!({
            "schema_version": "actingcommand.resource-regression-case.v1",
            "id": "neutral-softened",
            "package_id": PACKAGE,
            "scene": "scene.png",
            "scene_construction": {
                "kind": "roi_patch",
                "canvas": {"width": 2 * BASE.0, "height": 2 * BASE.1, "fill": [128, 128, 128]},
                "rects": [rect(0, 0, 2), rect(GO_AT, 0, 2), rect(GRAIN_AT.0, GRAIN_AT.1, GRAIN)],
                "scene_sha256": format!("{:x}", Sha256::digest(&scene))
            },
            "source": {"page_shown": "a synthetic picture"},
            "expect": {"observe": {"page": HOME}}
        }),
    );
    let repo = bench.repo();
    let run = |more: &[&str]| {
        let mut line = vec!["--json", "resource", "regression", "--repo", text(&repo)];
        line.extend(more);
        run_cli(line, true)
    };

    let details = refused(run(&[]), "resource_regression_failed");
    assert_eq!(details[SMOOTHED_RETRY_MEMBER], false, "{details}");
    assert_eq!(details["counts"]["failed"], 1, "{details}");
    assert_eq!(
        details["cases"][0]["checks"][0]["problem"], "page_mismatch",
        "{details}"
    );

    let answer = answered(run(&[SMOOTHED_RETRY_FLAG]));
    assert_eq!(answer[SMOOTHED_RETRY_MEMBER], true, "{answer}");
    assert_eq!(answer["counts"]["passed"], 1, "{answer}");
    assert_eq!(answer["counts"]["cases"], 1, "{answer}");
}

#[test]
fn smoothed_default_a_replay_compares_once_unless_told_otherwise() {
    let bench = Bench::new();
    let package = bench.package();
    let replay = |frames: &Path, more: &[&str]| {
        let mut line = vec!["--json", "replay", "--package", text(&package)];
        line.extend(["--frames", text(frames)]);
        line.extend(more);
        run_cli(line, true)
    };
    // The picture alone: the run needs a frame more either way, before the press or after it.
    let alone = bench.files.path().join("alone");
    write(&alone.join("0001.png"), &frame(HOME_COLOUR));
    for (more, pressed) in GIVEN {
        let details = refused(replay(&alone, more), "replay_run_refused");
        assert_eq!(details[SMOOTHED_RETRY_MEMBER], pressed, "{details}");
        let effects = details["steps"]
            .as_array()
            .expect("the steps")
            .iter()
            .map(|step| step["effects"].as_array().map_or(0, Vec::len))
            .sum::<usize>();
        assert_eq!(effects, usize::from(pressed), "{details}");
    }
    // The other page after it: the run told so completes there.
    let both = bench.files.path().join("both");
    write(&both.join("0001.png"), &frame(HOME_COLOUR));
    for name in ["0002.png", "0003.png"] {
        write(&both.join(name), &frame(OTHER_COLOUR));
    }
    let answer = answered(replay(&both, &[SMOOTHED_RETRY_FLAG]));
    assert_eq!(answer[SMOOTHED_RETRY_MEMBER], true, "{answer}");
    assert_eq!(answer["end"]["status"], "completed", "{answer}");
    assert_eq!(answer["end"]["final_page"], OTHER, "{answer}");

    let given_twice = replay(&both, &[SMOOTHED_RETRY_FLAG, SMOOTHED_RETRY_FLAG]);
    let details = refused(given_twice, "validation_failed");
    assert_eq!(
        details,
        json!({"argument": SMOOTHED_RETRY_FLAG, "argument_problem": "repeated"})
    );
}

#[test]
fn smoothed_default_the_switch_is_refused_where_no_saved_frame_is_judged() {
    let bench = Bench::new();
    let (scene, package) = (bench.scene(), bench.package());
    let (scene, package) = (text(&scene), text(&package));
    let lines: [(&[&str], &str); 6] = [
        // A live frame is compared as the Runtime's own key says.
        (
            &["observe", "--capture", "--package", package],
            "conflicting",
        ),
        (
            &[
                "--dry-run",
                "ensure",
                HOME,
                "--capture",
                "--package",
                package,
            ],
            "conflicting",
        ),
        // No frame, and one that is not evaluated.
        (
            &["recognize", "--target", "grain", "--package", package],
            "conflicting",
        ),
        (&["current-page", "--package", package], "conflicting"),
        (
            &[
                "detect-page",
                "--check-pages",
                "--scene",
                scene,
                "--package",
                package,
            ],
            "conflicting",
        ),
        // A frame no gate resamples is compared once in any case.
        (
            &["locate", "--scene", scene, "--template", scene],
            "unknown",
        ),
    ];
    for (words, problem) in lines {
        let mut line = vec!["--json"];
        line.extend(words);
        line.push(SMOOTHED_RETRY_FLAG);
        let details = refused(run_cli(line, true), "validation_failed");
        // `detect-page` carries the refusal's own details inside its trace's.
        let named = if details.get("blocked_error").is_some() {
            &details["details"]
        } else {
            &details
        };
        assert_eq!(
            named["argument"], SMOOTHED_RETRY_FLAG,
            "{words:?}: {details}"
        );
        assert_eq!(named["argument_problem"], problem, "{words:?}: {details}");
    }
}
