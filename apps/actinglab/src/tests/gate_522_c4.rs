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
    // What a refusal names since 0.12.197 adds nothing to a candidate's answer, and marks this near
    // their anchors give no factor by their places (since 0.12.198), of which nothing is told; how
    // the page check compared always is.
    assert_eq!(answer["smoothed_retry"], false);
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
            "smoothed_retry",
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
        // `shop` was recognised, beside `home`: no target kept it from being so.
        assert_eq!(values.get("unmet_target_id"), None, "{values}");
        assert_eq!(error["smoothed_retry"], false, "{error}");
    }
}

// The marks of the runtime host's `gate_522_refine`: each one's picture of 3x3 cells of 5x5 and its
// base place in 176x72. `apart_scene` shows them on a 288x82 frame, each drawn from its device pixel
// on at 6/5, the first corner in the colour of a page.
const APART: [(&str, [&str; 3], (usize, usize)); 3] = [
    ("first", ["#.#", ".##", "#.."], (143, 8)),
    ("second", ["##.", "..#", ".#."], (18, 49)),
    ("third", [".#.", "#..", "#.#"], (143, 49)),
];

fn apart_cell(picture: [&str; 3], x: usize, y: usize) -> u8 {
    if picture[y / 5].as_bytes()[x / 5] == b'#' {
        255
    } else {
        0
    }
}

/// The colours of the first pixel by which NAV-T's feature package tells its two pages.
const HOME_COLOUR: [u8; 3] = [0, 0, 255];
const SHOP_COLOUR: [u8; 3] = [255, 0, 0];

fn apart_scene(from: [(usize, usize); 3], page: [u8; 3]) -> Vec<u8> {
    let of = |from: usize, at: usize| {
        at.checked_sub(from)
            .map(|off| (2 * off + 1) * 5 / 12)
            .filter(|pixel| *pixel < 15)
    };
    let pixels = (0..288 * 82)
        .flat_map(|i| {
            let (x, y) = (i % 288, i / 288);
            if x < 4 && y < 4 {
                return page;
            }
            let gray = APART
                .into_iter()
                .zip(from)
                .find_map(|((_, picture, _), (left, top))| {
                    Some(apart_cell(picture, of(left, x)?, of(top, y)?))
                })
                .unwrap_or(128);
            [gray; 3]
        })
        .collect();
    Frame::from_pixels(
        288,
        82,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .unwrap()
    .encode_png_fast()
    .unwrap()
}

fn draw_apart(root: &Path) {
    let feature = root.join(FEATURES);
    let control = feature.join("control.json");
    let mut value = read(&control);
    value["resolution"] = json!({"width":176,"height":72});
    write(&control, &value);
    let directory = feature.join("resources/operations/task");
    let path = directory.join("task.json");
    let mut task = read(&path);
    task["coordinate_space"] = value["resolution"].clone();
    task["defaults"]["template_threshold"] = json!(0.87);
    task["defaults"]["match_metric"] = json!("ccoeff_normed");
    // The crop grown by 48 on each side and held to the base, as a recording declares it.
    let grown = |at: usize, base: usize| {
        let start = at.saturating_sub(48);
        (start, (at + 15 + 48).min(base) - start)
    };
    let templates = APART.map(|(id, _, at)| {
        let ((x, width), (y, height)) = (grown(at.0, 176), grown(at.1, 72));
        json!({"id":id,"template":format!("assets/{id}.png"),
            "region":{"mode":"rect","rect":{"x":x,"y":y,"width":width,"height":height}}})
    });
    task["verify_templates"] = json!(templates);
    write(&path, &task);
    let assets = directory.join("assets");
    fs::create_dir_all(&assets).unwrap();
    for (id, picture, _) in APART {
        let png = image(15, 15, |x, y| apart_cell(picture, x, y));
        fs::write(assets.join(format!("{id}.png")), png).unwrap();
    }
    write(
        &root.join("display-calibration.json"),
        &json!({
            "schema_version":"actingcommand.display-calibration.v1","game":"neutral",
            "pages":[{"page":"home","marks":["first","second","third"]}]
        }),
    );
}

// Since 0.12.198: the probe's candidate is a run's (the pictures and the factors of the runtime
// host's `gate_522_refine`). Marks laid out by 1.2226, whose scores place a factor pixels out of
// place, give the factor of their places; with `third` apart from the other two that factor, 1.221,
// is no nearer, and the placed one, 1.225, stays.
#[test]
fn c4_the_candidate_is_the_factor_of_the_marks_places_where_a_run_takes_it() {
    let _guard = env_lock();
    let _app = set_isolated_app_env();
    set_missing_config_env();
    let files = TempDir::new().unwrap();
    let _runtime = use_runtime_state_root(files.path());
    let root = game_root(&files, HOME_TO_SHOP);
    draw_apart(&root);
    let laid_out = [(175, 10), (95, 54), (175, 54)];
    for (from, factors, off, code, own) in [
        (
            laid_out,
            1220..=1224,
            0..=1,
            "display_calibration_refined",
            "refined_factor_milli",
        ),
        (
            [(173, 10), (97, 54), (178, 54)],
            1224..=1226,
            2..=2,
            "display_calibration_refinement_refused",
            "factor_milli",
        ),
    ] {
        fs::write(root.join("frame.png"), apart_scene(from, HOME_COLOUR)).unwrap();
        let result = probe(&root, &[]);
        assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
        let answer = result.envelope.data.as_ref().unwrap();
        assert_eq!(answer["page"], "home");
        let factor = answer["rule"]["factor_milli"].as_u64().unwrap();
        assert!(factors.contains(&factor), "{answer}");
        assert!(
            off.contains(&answer["misplaced_px"].as_u64().unwrap()),
            "{answer}"
        );
        // What became of the places' factor, as a run records it, the answer's one member more.
        let told = one_refinement(&answer["refinements"]);
        assert_eq!(told["code"], code, "{told}");
        assert_eq!(told["values"]["page_id"], "home", "{told}");
        assert_eq!(told["values"][own], factor, "{told}");
        assert_eq!(answer.as_object().unwrap().len(), 17, "{answer}");
    }

    // The other page shows: the refusal is the one before 0.12.198, and beside it stands what was
    // tried and why it was refused.
    fs::write(root.join("frame.png"), apart_scene(laid_out, SHOP_COLOUR)).unwrap();
    let error = refused(probe(&root, &[]), "display_map_unresolved");
    let values = &error["outcome"]["values"];
    assert_eq!(values["display_problem"], "calibration_misplaced");
    let told = one_refinement(&error["refinements"]);
    assert_eq!(told["code"], "display_calibration_refinement_refused");
    assert_eq!(told["values"]["display_problem"], "calibration_unverified");
    assert_eq!(told["values"]["factor_milli"], values["factor_milli"]);
    assert_eq!(told["values"]["unmet_target_id"], "home_colour", "{told}");
    assert_eq!(told["values"]["unmet_target_problem"], "color_mismatch");
}

// Since 0.12.199: the picture and the bars of the runtime host's
// `refine_a_mark_a_little_below_its_bar_is_found_by_its_place_and_one_far_below_is_not`, and what
// its run concludes and records. Under the factor of the places `second` scores 0.9187 at its
// place: 0.020 below its bar it is found, and that factor is the candidate; 0.056 below it is not.
#[test]
fn c4_a_mark_a_little_below_its_bar_is_found_by_its_place_as_in_a_run() {
    let _guard = env_lock();
    let _app = set_isolated_app_env();
    set_missing_config_env();
    let files = TempDir::new().unwrap();
    let _runtime = use_runtime_state_root(files.path());
    let root = game_root(&files, HOME_TO_SHOP);
    draw_apart(&root);
    fs::write(
        root.join("frame.png"),
        apart_scene([(169, 8), (101, 54), (169, 54)], HOME_COLOUR),
    )
    .unwrap();
    let path = root
        .join(FEATURES)
        .join("resources/operations/task/task.json");
    for (bar, code, problem, factor) in [
        (0.939, "display_calibration_refined", None, 1183),
        (
            0.975,
            "display_calibration_refinement_refused",
            Some("calibration_unmatched"),
            1175,
        ),
    ] {
        let mut task = read(&path);
        assert_eq!(task["verify_templates"][1]["id"], "second");
        task["verify_templates"][1]["threshold"] = json!(bar);
        write(&path, &task);
        let result = probe(&root, &[]);
        assert_eq!(result.exit_code(), 0, "{bar}: {}", result.envelope_json());
        let answer = result.envelope.data.as_ref().unwrap();
        assert_eq!(answer["rule"]["factor_milli"], factor, "{answer}");
        assert_eq!(answer["misplaced_px"], 1, "{answer}");
        let told = one_refinement(&answer["refinements"]);
        assert_eq!(told["code"], code, "{told}");
        let values = &told["values"];
        assert_eq!(
            values.get("display_problem"),
            problem.map(|problem| json!(problem)).as_ref(),
            "{told}"
        );
        for (key, value) in [
            ("factor_milli", Some(1175)),
            ("misplaced_px", Some(1)),
            ("refined_factor_milli", Some(1183)),
            ("refined_misplaced_px", problem.is_none().then_some(1)),
            ("refined_score_milli", Some(918)),
        ] {
            assert_eq!(
                values.get(key),
                value.map(|value| json!(value)).as_ref(),
                "{key}: {told}"
            );
        }
    }
}

/// The side and the first corner of the picture beside the marks on the scale frame of
/// [`grain_scene`].
const GRAIN: usize = 10;
const GRAIN_AT: (usize, usize) = (26, 4);

/// #392 RM-1's texture: no two neighbours alike.
fn texture(x: usize, y: usize) -> u8 {
    (40 + (x * 53 + y * 97 + (x * y % 7) * 29 + ((x + 2 * y) % 5) * 41) % 176) as u8
}

// The frame of the runtime host's `gate_522_unmet`: 320x144, each pixel of a 160x72 scale frame
// twice, with `home`'s colour in the first corner, both marks where a factor of 2 puts them, and the
// texture as a resampled frame softens it.
fn grain_scene() -> Vec<u8> {
    let sharp = (0..GRAIN * GRAIN)
        .map(|i| texture(i % GRAIN, i / GRAIN))
        .collect::<Vec<_>>();
    let side = GRAIN as u32;
    let softened =
        actingcommand_recognition::smoothing::smooth_gray_pixels(&sharp, (side, side)).unwrap();
    let within =
        |at: usize, from: usize, side: usize| at.checked_sub(from).filter(|off| *off < side);
    let pixels = (0..320 * 144)
        .flat_map(|i| {
            let (x, y) = (i % 320 / 2, i / 320 / 2);
            if x < 2 && y < 2 {
                return HOME_COLOUR;
            }
            let mark =
                [(8, 8), (140, 52)]
                    .into_iter()
                    .enumerate()
                    .find_map(|(mark, (left, top))| {
                        Some(cell(mark, within(x, left, 12)?, within(y, top, 12)?))
                    });
            let grain = || {
                let column = within(x, GRAIN_AT.0, GRAIN)?;
                let row = within(y, GRAIN_AT.1, GRAIN)?;
                Some(softened[row * GRAIN + column])
            };
            [mark.or_else(grain).unwrap_or(128); 3]
        })
        .collect();
    Frame::from_pixels(
        320,
        144,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .unwrap()
    .encode_png_fast()
    .unwrap()
}

// `home` is told by its colour and by the template `grain`, the texture as it is, at 0.75.
fn draw_grain(root: &Path) {
    draw(root);
    let directory = root.join(FEATURES).join("resources/operations/task");
    let path = directory.join("task.json");
    let mut task = read(&path);
    task["defaults"]["match_metric"] = json!("ccoeff_normed");
    for probe in task["color_probes"].as_array_mut().unwrap() {
        let colour = if probe["id"] == "home_colour" {
            HOME_COLOUR
        } else {
            SHOP_COLOUR
        };
        probe["expected"] = json!(colour);
    }
    task["verify_templates"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id":"grain","template":"assets/grain.png","threshold":0.75,
            "region":{"mode":"rect","rect":{"x":22,"y":0,"width":20,"height":18}}
        }));
    task["page_rules"]["home"]["required"] = json!(["home_colour", "grain"]);
    write(&path, &task);
    fs::write(
        directory.join("assets/grain.png"),
        image(GRAIN, GRAIN, texture),
    )
    .unwrap();
    fs::write(root.join("frame.png"), grain_scene()).unwrap();
    write(
        &root.join("display-calibration.json"),
        &json!({
            "schema_version":"actingcommand.display-calibration.v1","game":"neutral",
            "pages":[{"page":"home","marks":["first","last"]}]
        }),
    );
}

// Since 0.12.198: a template that reaches its bar only when both sides are smoothed (0.61 as it is,
// 0.90 smoothed) is no page to a run of a Runtime as it ships, and none to the probe, which refuses
// the frame by the run's keys (the runtime host's `gate_522_unmet`, on the same frame). Until then
// the probe answered a candidate. Told that the Runtime's switch is on, it does as such a run.
#[test]
fn c4_the_page_check_judges_as_the_runtime_ships_and_as_its_switch_says() {
    let _guard = env_lock();
    let _app = set_isolated_app_env();
    set_missing_config_env();
    let files = TempDir::new().unwrap();
    let _runtime = use_runtime_state_root(files.path());
    let root = game_root(&files, HOME_TO_SHOP);
    draw_grain(&root);

    let error = refused(probe(&root, &[]), "display_map_unresolved");
    assert_eq!(error["smoothed_retry"], false, "{error}");
    let values = &error["outcome"]["values"];
    for (key, value) in [
        ("display_problem", json!("calibration_unverified")),
        ("page_id", json!("home")),
        ("page_ids", json!([])),
        ("unmet_target_id", json!("grain")),
        ("unmet_target_problem", json!("template_below_threshold")),
        ("unmet_target_score_milli", json!(610)),
    ] {
        assert_eq!(values[key], value, "{key}: {values}");
    }

    let result = probe(&root, &["--smoothed-retry"]);
    assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
    let answer = result.envelope.data.as_ref().unwrap();
    assert_eq!(answer["status"], "first_frame_candidate");
    assert_eq!(answer["page"], "home");
    assert_eq!(answer["smoothed_retry"], true);

    // Without a calibration no page is judged, so the switch has nothing to say.
    let (scene, package) = (root.join("frame.png"), root.join(FEATURES));
    let line = [
        "--json",
        "layout",
        "probe",
        "--scene",
        scene.to_str().unwrap(),
        "--package",
        package.to_str().unwrap(),
        "--smoothed-retry",
    ];
    let error = refused(run_cli(line, true), "validation_failed");
    assert_eq!(error["argument"], "--smoothed-retry");
    assert_eq!(error["argument_problem"], "conflicting");
}

#[track_caller]
fn one_refinement(refinements: &Value) -> &Value {
    match refinements.as_array().map(Vec::as_slice) {
        Some([told]) => told,
        other => panic!("one factor of the places: {other:?}"),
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
