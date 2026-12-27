// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 C4. C3's synthetic marks and geometry in NAV-T's feature package.
// Both pages match: the root says whether one of them is an overlay.

use super::*;
use crate::standard_pack_cli::gate_373_navt::{FEATURES, HOME_TO_SHOP, game_root};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};

fn cell(mark: usize, x: usize, y: usize) -> u8 {
    let marks = [["#.#", ".##", "#.."], ["##.", "..#", ".#."]];
    if marks[mark][y / 4].as_bytes()[x / 4] == b'#' {
        255
    } else {
        0
    }
}

fn image(width: usize, height: usize, gray: impl Fn(usize, usize) -> u8) -> Vec<u8> {
    let pixels = (0..width * height)
        .flat_map(|i| [gray(i % width, i / width); 3])
        .collect();
    Frame::from_pixels(
        width as u32,
        height as u32,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .unwrap()
    .encode_png_fast()
    .unwrap()
}

// The 280x112 frame with the two marks drawn by 1.75 at these places of its 160x64 scale frame;
// `broken` blackens one cell of `last` that its template has white.
fn scene(first: (usize, usize), last: (usize, usize), broken: bool) -> Vec<u8> {
    image(280, 112, |x, y| {
        let (x, y) = (x * 160 / 280, y * 64 / 112);
        for (mark, (left, top)) in [(0, first), (1, last)] {
            if (left..left + 12).contains(&x) && (top..top + 12).contains(&y) {
                let (x, y) = (x - left, y - top);
                if broken && (mark, x / 4, y / 4) == (1, 1, 0) {
                    return 0;
                }
                return cell(mark, x, y);
            }
        }
        128
    })
}

fn write(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn draw(root: &Path) {
    let feature = root.join(FEATURES);
    let control = feature.join("control.json");
    let mut value = read(&control);
    value["resolution"] = json!({"width":128,"height":72});
    write(&control, &value);
    let directory = feature.join("resources/operations/task");
    let path = directory.join("task.json");
    let mut task = read(&path);
    task["coordinate_space"] = value["resolution"].clone();
    task["defaults"]["template_threshold"] = json!(0.95);
    let rect = |x, y| json!({"mode":"rect","rect":{"x":x,"y":y,"width":68,"height":68}});
    task["verify_templates"] = json!([
        {"id":"first","template":"assets/first.png","region":rect(0,0)},
        {"id":"last","template":"assets/last.png","region":rect(60,4)}
    ]);
    for probe in task["color_probes"].as_array_mut().unwrap() {
        probe["expected"] = json!([128, 128, 128]);
    }
    write(&path, &task);
    let assets = directory.join("assets");
    fs::create_dir_all(&assets).unwrap();
    for (mark, file) in ["first.png", "last.png"].into_iter().enumerate() {
        fs::write(assets.join(file), image(12, 12, |x, y| cell(mark, x, y))).unwrap();
    }
    fs::write(root.join("frame.png"), scene((8, 8), (140, 44), false)).unwrap();
    write(
        &root.join("display-calibration.json"),
        &json!({
            "schema_version":"actingcommand.display-calibration.v1","game":"neutral",
            "pages":[{"page":"shop","marks":["last","first"]},{"page":"home","marks":["first","last"]}]
        }),
    );
}

fn probe(root: &Path, more: &[&str]) -> CliResult {
    let scene = root.join("frame.png");
    let package = root.join(FEATURES);
    let mut line = vec![
        "--json",
        "layout",
        "probe",
        "--scene",
        scene.to_str().unwrap(),
        "--package",
        package.to_str().unwrap(),
        "--calibration-root",
        root.to_str().unwrap(),
    ];
    line.extend(more);
    run_cli(line, true)
}

#[track_caller]
fn refused(result: CliResult, code: &str) -> Value {
    assert_eq!(result.exit_code(), 2, "{}", result.envelope_json());
    let error = result.envelope.error.as_ref().unwrap();
    assert_eq!(error.code, code, "{}", result.envelope_json());
    error.details.clone().unwrap_or(Value::Null)
}

#[test]
fn c4_the_first_frame_uses_the_runs_placement_and_checks_every_page() {
    let _guard = env_lock();
    let _app = set_isolated_app_env();
    set_missing_config_env();
    let files = TempDir::new().unwrap();
    let _runtime = use_runtime_state_root(files.path());
    let root = game_root(&files, HOME_TO_SHOP);
    draw(&root);
    let error = refused(probe(&root, &[]), "display_map_unresolved");
    assert_eq!(
        error["outcome"]["values"]["display_problem"],
        "calibration_unverified"
    );

    // The first declared page is now an overlay. It cannot win in the presence
    // of the whole home page; the latter can win in the presence of the overlay.
    let path = root.join("pages.json");
    let mut pages = read(&path);
    pages["pages"][1]["kind"] = json!("overlay");
    write(&path, &pages);
    let result = probe(&root, &[]);
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    let answer = result.envelope.data.as_ref().unwrap();
    assert_eq!(answer["status"], "first_frame_candidate");
    assert_eq!(answer["second_frame_required"], true);
    assert_eq!(answer["page"], "home");
    assert_eq!(answer["marks"], json!(["first", "last"]));
    assert_eq!(answer["steps_milli"], json!([100, 10, 1]));
    assert_eq!(answer["misplaced_px"], 0);
    assert_eq!(answer["tolerance_px"], 2);
    assert!((1749..=1751).contains(&answer["rule"]["factor_milli"].as_u64().unwrap()));
    assert_eq!(answer["from_milli"], 1555);
    assert_eq!(answer["to_milli"], 2188);
    // What a refusal names since 0.12.197 adds nothing to a candidate's answer.
    let mut members = answer
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    members.sort_unstable();
    assert_eq!(
        members,
        [
            "base",
            "frame",
            "from_milli",
            "limit_s",
            "marks",
            "misplaced_px",
            "page",
            "rule",
            "score",
            "second_frame_required",
            "status",
            "steps_milli",
            "to_milli",
            "tolerance_px",
            "widened",
        ]
    );

    // With both pages overlays, the first eligible declaration wins. Only
    // the lower bound changes when the safe height is 111 instead of 112.
    pages["pages"][0]["kind"] = json!("overlay");
    write(&path, &pages);
    let result = probe(
        &root,
        &[
            "--anchor-area",
            "safe_area",
            "--inset-bottom-px",
            "1",
            "--sweep-limit-s",
            "60",
        ],
    );
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    let answer = result.envelope.data.as_ref().unwrap();
    assert_eq!(answer["page"], "shop");
    assert_eq!(answer["from_milli"], 1541);
    assert_eq!(answer["to_milli"], 2188);
    assert_eq!(answer["rule"]["insets"]["bottom"], 1);
}

// Since 0.12.197: the probe's refusal names what it measured by a run's keys (the pictures of
// `gate_522_c3`). Both declared pages measure alike, so the earlier one, `shop`, is told, whose
// first mark is `last`.
#[test]
fn c4_a_refused_measurement_answers_its_page_its_candidate_and_the_farthest_mark() {
    let _guard = env_lock();
    let _app = set_isolated_app_env();
    set_missing_config_env();
    let files = TempDir::new().unwrap();
    let _runtime = use_runtime_state_root(files.path());
    let root = game_root(&files, HOME_TO_SHOP);
    draw(&root);
    for (frame, problem, score, farthest, recognised) in [
        // The score's peak at 1.75, `last` where a layout by 2.1 puts it.
        (
            scene((8, 10), (136, 40), false),
            "calibration_misplaced",
            988,
            Some(4),
            None,
        ),
        (
            scene((8, 8), (140, 44), true),
            "calibration_unmatched",
            903,
            None,
            None,
        ),
        // Two whole pages show at once.
        (
            scene((8, 8), (140, 44), false),
            "calibration_unverified",
            1000,
            Some(0),
            Some(["home", "shop"]),
        ),
    ] {
        fs::write(root.join("frame.png"), frame).unwrap();
        let error = refused(probe(&root, &[]), "display_map_unresolved");
        let values = &error["outcome"]["values"];
        assert_eq!(values["display_problem"], problem, "{values}");
        assert_eq!(values["page_id"], "shop", "{values}");
        assert!(
            matches!(values["factor_milli"].as_u64(), Some(1749..=1751)),
            "{values}"
        );
        assert_eq!(values["score_milli"], score, "{values}");
        assert_eq!(
            values.get("misplaced_px"),
            farthest.map(|off| json!(off)).as_ref(),
            "{values}"
        );
        assert_eq!(
            values.get("target_id"),
            farthest.map(|_| json!("last")).as_ref(),
            "{values}"
        );
        let mut pages = values
            .get("page_ids")
            .map(|pages| pages.as_array().unwrap().clone());
        if let Some(pages) = &mut pages {
            pages.sort_by_key(|page| page.to_string());
        }
        assert_eq!(
            pages,
            recognised.map(|pages| pages.map(|page| json!(page)).to_vec()),
            "{values}"
        );
    }
}

#[test]
fn c4_a_conflict_bad_declaration_wrong_package_or_unmatched_frame_gives_no_candidate() {
    let _guard = env_lock();
    let _app = set_isolated_app_env();
    set_missing_config_env();
    let files = TempDir::new().unwrap();
    let _runtime = use_runtime_state_root(files.path());
    let root = game_root(&files, HOME_TO_SHOP);
    for args in [
        &["--sweep"][..],
        &["--factor-milli", "1750"],
        &["--page", "home"],
        &["--tolerance-px", "4"],
        &["--sweep-fine-milli", "1"],
        &["--sweep-marks", "first,last"],
    ] {
        let error = refused(probe(&root, args), "validation_failed");
        assert_eq!(error["argument_problem"], "conflicting");
        assert_eq!(error["argument"], args[0]);
    }
    draw(&root);
    fs::write(root.join("frame.png"), image(280, 112, |_, _| 128)).unwrap();
    let error = refused(probe(&root, &[]), "display_map_unresolved");
    assert_eq!(
        error["outcome"]["values"]["display_problem"],
        "calibration_unmatched"
    );

    let path = root.join("display-calibration.json");
    let mut declaration = read(&path);
    declaration["pages"][1]["marks"][0] = json!("unknown");
    write(&path, &declaration);
    let error = refused(probe(&root, &[]), "standard_pack_root_invalid");
    assert_eq!(
        error["outcome"]["values"]["json_pointer"],
        "/pages/1/marks/0"
    );
    declaration["pages"][1]["marks"][0] = json!("first");
    write(&path, &declaration);
    let path = root.join("pages.json");
    let mut pages = read(&path);
    pages["features"] = json!([HOME_TO_SHOP]);
    write(&path, &pages);
    refused(probe(&root, &[]), "package_invalid");
}
