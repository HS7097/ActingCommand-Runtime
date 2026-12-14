// SPDX-License-Identifier: AGPL-3.0-only

// D1 (the coordinator's ruling of 12-08 on the Lab's gaps, second slice; contracts/package-
// variables.md, "Shared names and the root check"): `actinglab standard-pack check` refuses a game
// root whose packages' variables break the root check, where until 0.12.144 it warned. Each case
// fails the check with `standard_pack_root_invalid` (`usage_validation`, which the CLI answers with
// a non-zero exit), the first problem as `details.outcome` and every one in `details.issues`, each
// naming the declaring package's `control.json` and (fix round 1) its `package_id`:
// - `vb_t1_a_variable_two_packages_declare_differently_fails_the_check`: `variable_conflict` at
//   each declaration;
// - `vb_t2_a_root_of_more_than_96_names_fails_the_check`: `variable_out_of_limits` at the 97th
//   name and after;
// - `vb_t3_a_cap_read_from_a_variable_out_of_its_range_fails_the_check`: `variable_cap_range` at
//   the `max` of a variable a press count reads;
// - `vb_t4_a_root_without_a_problem_is_checked_as_before`: two packages declaring one variable
//   byte for byte, a third none: checked, no `standard_pack_root_invalid`, the variable listed.
// A made-up game `neutral`, server `test`, 16x9; every package, variable and text is a
// placeholder. No device, no Runtime, no clock read, no sleep.

use crate::{StandardPackCheckRequest, check_standard_pack_root};
use actingcommand_contract::LabErrorClass;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const GAME: &str = "neutral";
const SERVER: &str = "test";
const ROOT_INVALID: &str = "standard_pack_root_invalid";

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    fs::write(path, serde_json::to_vec_pretty(value).expect("JSON")).expect("a file");
}

fn probe(page: &str, expected: [u8; 3]) -> Value {
    json!({
        "id": format!("{page}_colour"),
        "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
        "expected": expected
    })
}

/// Writes the package `package_id` as a package directory: its control (with `variables` when
/// given), its resource table and its one task, from page `home` (a blue first pixel) to page
/// `page_b` (a red one), as `gate_463_v1` writes it.
fn write_pack(directory: &Path, package_id: &str, variables: Option<&Value>) {
    let mut control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_id,
        "execution_mode": "navigable_route",
        "game": GAME,
        "server": SERVER,
        "resolution": {"width": 16, "height": 9},
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 2
    });
    if let Some(variables) = variables {
        control["variables"] = variables.clone();
    }
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "locale": "en-US",
        "goal": "D1 fixture",
        "coordinate_space": {"width": 16, "height": 9},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [probe("home", [0, 0, 255]), probe("page_b", [255, 0, 0])],
        "page_rules": {
            "home": {"required": ["home_colour"]},
            "page_b": {"required": ["page_b_colour"]}
        },
        "entry_page": "home",
        "target_page": "page_b",
        "operations": [{
            "id": "go", "from": "home", "to": "page_b",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true, "retryable": false
        }]
    });
    write_json(&directory.join("control.json"), &control);
    write_json(
        &directory.join("resources/operations/resources.json"),
        &json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
    );
    write_json(
        &directory.join("resources/operations/task/task.json"),
        &task,
    );
}

/// A trusted click `id` at pixel 1 from `from` to `to`.
fn click(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "from": from, "to": to,
           "click": {"kind": "point", "x": 1, "y": 0},
           "unguarded_trusted_coordinate": true, "retryable": false})
}

/// Writes the press package `package_id` as `gate_477_lr1` writes it: its `linear_steps` control
/// declares the integer variable `turns` from 0 to `max`, and its press step `plus` presses as
/// many times as `turns` says, minus one.
fn write_press_pack(directory: &Path, package_id: &str, max: i64) {
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_id,
        "execution_mode": "linear_steps",
        "game": GAME,
        "server": SERVER,
        "resolution": {"width": 16, "height": 9},
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 3,
        "variables": [{"name": "turns", "type": "integer", "title": {"en": "Turns"},
                       "min": 0, "max": max, "default": 1}]
    });
    let mut plus = click("plus", "list", "list");
    plus["presses"] = json!({"fact_key": "session.dispatch.parameter.turns", "minus": 1});
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "locale": "en-US",
        "goal": "D1 press fixture",
        "coordinate_space": {"width": 16, "height": 9},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [
            probe("home", [0, 0, 255]),
            probe("list", [255, 0, 0]),
            probe("done", [255, 255, 0])
        ],
        "page_rules": {
            "home": {"required": ["home_colour"]},
            "list": {"required": ["list_colour"]},
            "done": {"required": ["done_colour"]}
        },
        "entry_page": "home",
        "target_page": "done",
        "max_steps": 3,
        "operations": [click("open", "home", "list"), plus, click("start", "list", "done")]
    });
    write_json(&directory.join("control.json"), &control);
    write_json(
        &directory.join("resources/operations/resources.json"),
        &json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
    );
    write_json(
        &directory.join("resources/operations/task/task.json"),
        &task,
    );
}

/// An installed game root `<temporary>/packages/neutral/` whose `bundle.json` lists `packs` in
/// this order, each written by `write` into its directory; no other root file.
fn installed_with(packs: &[&str], write: &dyn Fn(&Path, &str)) -> (TempDir, PathBuf) {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join("packages").join(GAME);
    let mut listed = Vec::new();
    for package_id in packs {
        write(&game_root.join(package_id), package_id);
        listed.push(json!({
            "package_id": package_id, "server": SERVER, "entry_task_id": "task",
            "path": format!("packs/{package_id}"), "file_count": 3, "byte_count": 64
        }));
    }
    write_json(
        &game_root.join("bundle.json"),
        &json!({"schema_version": "actingcommand.bundle.v4", "game": GAME, "packs": listed}),
    );
    (temp, game_root)
}

/// The values of the problem `problem` at `pointer` in the control declaration of the package
/// `package_id` of `game_root`, which it names (fix round 1).
fn problem_at(game_root: &Path, package_id: &str, problem: &str, pointer: &str) -> Value {
    let path = std::path::absolute(game_root)
        .expect("absolute game root")
        .join(package_id)
        .join("control.json");
    json!({
        "game": GAME,
        "path": path.to_string_lossy(),
        "standard_pack_problem": problem,
        "json_pointer": pointer,
        "package_id": package_id
    })
}

/// The check of `game_root`, which must refuse it with the root check of variables: the values of
/// each issue its refusal lists, in order, `details.outcome` being the first.
fn refused(game_root: &Path) -> Vec<Value> {
    let error = check_standard_pack_root(StandardPackCheckRequest {
        root: game_root.to_owned(),
    })
    .expect_err("the root check of variables refuses the root");
    assert_eq!(error.code, ROOT_INVALID, "{}", error.message);
    assert_eq!(
        error.class,
        LabErrorClass::UsageValidation,
        "{}",
        error.message
    );
    let details = error
        .details
        .as_ref()
        .unwrap_or_else(|| panic!("no details: {}", error.message));
    let issues = details["issues"]
        .as_array()
        .unwrap_or_else(|| panic!("no details.issues: {details}"));
    assert!(!issues.is_empty(), "{details}");
    assert_eq!(details["outcome"], issues[0], "{details}");
    issues
        .iter()
        .map(|issue| {
            assert_eq!(issue["code"], ROOT_INVALID, "{issue}");
            issue["values"].clone()
        })
        .collect()
}

/// A switch named `name` with its `default`.
fn switch(name: &str, default: bool) -> Value {
    json!({"name": name, "type": "switch", "title": {"en": "Switch"}, "default": default})
}

#[test]
fn vb_t1_a_variable_two_packages_declare_differently_fails_the_check() {
    let (_temp, game_root) = installed_with(
        &["neutral.a", "neutral.b"],
        &|directory: &Path, id: &str| {
            let default = id == "neutral.b";
            write_pack(directory, id, Some(&json!([switch("extra", default)])));
        },
    );
    assert_eq!(
        refused(&game_root),
        [
            problem_at(&game_root, "neutral.a", "variable_conflict", "/variables/0"),
            problem_at(&game_root, "neutral.b", "variable_conflict", "/variables/0"),
        ]
    );
}

#[test]
fn vb_t2_a_root_of_more_than_96_names_fails_the_check() {
    let packs = (0..7)
        .map(|pack| format!("neutral.p{pack}"))
        .collect::<Vec<_>>();
    let ids = packs.iter().map(String::as_str).collect::<Vec<_>>();
    let (_temp, game_root) = installed_with(&ids, &|directory: &Path, id: &str| {
        let pack = id.trim_start_matches("neutral.p");
        let variables = (0..14)
            .map(|index| switch(&format!("p{pack}_v{index}"), false))
            .collect::<Vec<_>>();
        write_pack(directory, id, Some(&json!(variables)));
    });
    assert_eq!(
        refused(&game_root),
        [
            problem_at(
                &game_root,
                "neutral.p6",
                "variable_out_of_limits",
                "/variables/12/name"
            ),
            problem_at(
                &game_root,
                "neutral.p6",
                "variable_out_of_limits",
                "/variables/13/name"
            ),
        ]
    );
}

#[test]
fn vb_t3_a_cap_read_from_a_variable_out_of_its_range_fails_the_check() {
    let (_temp, game_root) = installed_with(&["neutral.press"], &|directory: &Path, id: &str| {
        write_press_pack(directory, id, 2000);
    });
    assert_eq!(
        refused(&game_root),
        [problem_at(
            &game_root,
            "neutral.press",
            "variable_cap_range",
            "/variables/0/max"
        )]
    );
}

#[test]
fn vb_t4_a_root_without_a_problem_is_checked_as_before() {
    let floor = json!([{"name": "floor", "type": "integer", "title": {"en": "Keep at least"},
                        "min": 0, "max": 200, "step": 10, "default": 0}]);
    let (_temp, game_root) = installed_with(
        &["neutral.a", "neutral.b", "neutral.c"],
        &|directory: &Path, id: &str| {
            let declared = (id != "neutral.c").then_some(&floor);
            write_pack(directory, id, declared);
        },
    );
    let checked = check_standard_pack_root(StandardPackCheckRequest {
        root: game_root.clone(),
    })
    .unwrap_or_else(|error| panic!("the root is checked: {}: {}", error.code, error.message));
    assert_eq!(checked.status, "checked");
    assert_eq!(checked.root_files, ["bundle.json"]);
    assert!(
        checked
            .warnings
            .iter()
            .all(|warning| warning.code().as_str() != ROOT_INVALID),
        "{:?}",
        checked.warnings
    );
    assert_eq!(
        serde_json::to_value(&checked.variable_provenance).expect("the listing"),
        json!({"pack": ["floor"], "model": []})
    );
}
