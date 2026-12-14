// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S4 (0.12.108; register §1.572; contracts/standard-pack-schedule.md, "A maximum press
// and the opt-in"; the coordinator's ruling 4 in the work order of board #506): a rule whose
// package presses a dialog's maximum and that does not opt in to the schedule values of its
// dispatch (`dispatch_parameters`) can never run under the scheduler, every scheduled run of it
// being refused before it touches the device. `standard-pack check` says so as a warning, one per
// rule, held or not, naming the rule, its package and the step, by the policy crate's one
// comparison (`standard_pack_maximum_not_opted_in`) over the Runtime's metadata reader
// (`read_remedy_declarations`, its `maximum_press`), in the check's own step
// (`maximum_rules_not_opted_in`), which the check runs after its comparison of rules with the
// outcome keys their packages declare. Over a game root on disk in a temporary directory, as the
// check reads one; the step is called as the check calls it (the whole check also admits every
// package, which `gate_477_lr1`'s fixture does not ask of a source package either).
// A made-up game `neutral`, server `test`, 16x9; every package, page and rule is a placeholder.

use crate::standard_pack_check::maximum_rules_not_opted_in;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::{StandardPackRoot, StandardPackRootBytes, read_standard_pack_root};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const GAME: &str = "neutral";
const SERVER: &str = "test";
/// The package whose press step presses the dialog's maximum.
const MAXIMUM: &str = "neutral.maximum.open";
/// The same package under a hold.
const HELD: &str = "neutral.maximum.held";
/// A package whose press step presses a constant count.
const PLAIN: &str = "neutral.maximum.plain";

/// A colour probe of the page `page`, told by its first pixel `expected`.
fn probe(page: &str, expected: [u8; 3]) -> Value {
    json!({
        "id": format!("{page}_colour"),
        "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
        "expected": expected
    })
}

/// A trusted click `id` at pixel 1 from `from` to `to`.
fn click(id: &str, from: &str, to: &str) -> Value {
    json!({"id": id, "from": from, "to": to,
           "click": {"kind": "point", "x": 1, "y": 0},
           "unguarded_trusted_coordinate": true, "retryable": false})
}

/// Writes the package `package_id` as a package directory (`gate_477_lr1`'s press package): its
/// `linear_steps` control and its one task, `open` from home into the list, `plus` on the list
/// pressing as `presses` says, `start` from the list to done.
fn write_pack(directory: &Path, package_id: &str, presses: Value) {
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
        "max_steps": 3
    });
    let mut plus = click("plus", "list", "list");
    plus["presses"] = presses;
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "locale": "en-US",
        "goal": "S4 fixture",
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
    for (path, value) in [
        ("control.json", control),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ] {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().expect("pack file parent")).expect("pack directory");
        fs::write(path, serde_json::to_vec_pretty(&value).expect("pack JSON")).expect("pack file");
    }
}

/// The rule `<package_id>.rule` of `package_id`, hourly, with `dispatch_parameters: true` where
/// `opted_in` (`gate_503_spc1`'s rule, without its stop).
fn rule(package_id: &str, opted_in: bool) -> Value {
    let mut written = json!({
        "id": format!("{package_id}.rule"),
        "package_id": package_id,
        "priority": 100,
        "trigger": {
            "kind": "clock",
            "schedule": {
                "kind": "interval",
                "clock_source": {"kind": "local"},
                "every_ms": 3600000,
                "anchor_ms": 0
            }
        },
        "consumes": [],
        "produces": [],
        "on_failure": {
            "action": "continue",
            "retry_limit": 2,
            "retry_backoff_ms": 30000,
            "escalation_threshold": 3
        },
        "sensitive": false,
        "next_run_clamp_ms": 86400000,
        "yield_points": [],
        "expected_duration_ms": 60000,
        "cooldown_ms": 1000,
        "load_profile": {"kind": "light"},
        "strategic_weight_milli": 1000
    });
    if opted_in {
        written["dispatch_parameters"] = json!(true);
    }
    written
}

/// The rules of [`MAXIMUM`], [`PLAIN`] and [`HELD`] (held), in that order, the two packages that
/// press the maximum opted in where `opted_in`; the plain one never.
fn schedule(opted_in: bool) -> Value {
    json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [rule(MAXIMUM, opted_in), rule(PLAIN, false), rule(HELD, opted_in)],
        "held": [{"package_id": HELD, "reason": "Fixture: waits for its first trial."}]
    })
}

/// A game root in a new temporary directory: `bundle.json` registering the three packages, each
/// in its directory ([`MAXIMUM`] and [`HELD`] pressing the maximum, [`PLAIN`] a constant 3); with
/// the root as the contract crate reads it.
fn installed() -> (TempDir, PathBuf, StandardPackRoot) {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join(GAME);
    let mut listed = Vec::new();
    for (package_id, presses) in [
        (MAXIMUM, json!({"maximum": true})),
        (PLAIN, json!(3)),
        (HELD, json!({"maximum": true})),
    ] {
        write_pack(&game_root.join(package_id), package_id, presses);
        listed.push(json!({
            "package_id": package_id, "server": SERVER, "entry_task_id": "task",
            "path": format!("packs/{package_id}"), "file_count": 3, "byte_count": 64
        }));
    }
    let bundle = serde_json::to_vec_pretty(&json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": listed
    }))
    .expect("bundle JSON");
    fs::write(game_root.join("bundle.json"), &bundle).expect("bundle.json");
    let root = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: Some(bundle.as_slice()),
            ..StandardPackRootBytes::default()
        },
        GAME,
    )
    .unwrap_or_else(|issue| panic!("the root reads: {issue}"))
    .expect("the root holds bundle.json");
    (temp, game_root, root)
}

/// The check's warnings of the `schedule.json` `document` over the root of [`installed`], each as
/// its values (its code asserted).
fn warnings_of(document: &Value) -> Vec<Value> {
    let (_temp, game_root, root) = installed();
    let path = game_root.join("schedule.json");
    let bytes = serde_json::to_vec_pretty(document).expect("schedule JSON");
    fs::write(&path, &bytes).expect("schedule.json");
    maximum_rules_not_opted_in(GAME, &root, &bytes, &path, &|directory: &str| {
        game_root.join(directory)
    })
    .unwrap_or_else(|error| panic!("the check's step runs: {}: {}", error.code, error.message))
    .iter()
    .map(|warning| {
        assert!(
            warning.is(SharedCode::StandardPackRuleMaximumNotOptedIn),
            "{warning:?}"
        );
        let values = Value::Object(warning.values().clone());
        assert_eq!(values["game"], GAME, "{values}");
        assert!(
            values["path"]
                .as_str()
                .is_some_and(|written| Path::new(written).ends_with("schedule.json")),
            "{values}"
        );
        json!({"json_pointer": values["json_pointer"], "task_id": values["task_id"],
               "package_id": values["package_id"],
               "pack_operation_id": values["pack_operation_id"]})
    })
    .collect()
}

// Ruling 4: of a file whose rules do not opt in, the check warns of the rule of the package that
// presses the maximum (`/rules/0`) and of the held one (`/rules/2`), each naming the rule, its
// package and the step (`plus`), in file order; the rule of the package that presses a constant
// count gets no warning.
#[test]
fn s4_r1_the_check_warns_of_each_rule_whose_package_presses_the_maximum_and_does_not_opt_in() {
    assert_eq!(
        warnings_of(&schedule(false)),
        [
            json!({"json_pointer": "/rules/0", "task_id": format!("{MAXIMUM}.rule"),
                   "package_id": MAXIMUM, "pack_operation_id": "plus"}),
            json!({"json_pointer": "/rules/2", "task_id": format!("{HELD}.rule"),
                   "package_id": HELD, "pack_operation_id": "plus"}),
        ]
    );
}

// Ruling 4: the same rules opted in (`dispatch_parameters: true`) get no warning: the evaluation
// tells their dispatches `spend_bounded`, and the maximum is pressed where it is false.
#[test]
fn s4_r2_a_rule_that_opts_in_gets_no_warning() {
    assert!(warnings_of(&schedule(true)).is_empty());
}
