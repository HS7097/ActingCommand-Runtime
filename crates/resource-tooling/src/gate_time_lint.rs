// SPDX-License-Identifier: AGPL-3.0-only

// TIME-LINT and PROFILE-LINT (contracts/standard-pack-schedule.md, "A time a rule's trigger fixes",
// "A server without an activity profile"; the owner's direction: the software is driven by goals,
// and a time is a trigger that is given, never written first; the coordinator's ruling of 12-20 on
// what is told): `standard-pack check` and `package bundle --schedule` list a clock of a rule's
// trigger that fixes a time no reset of the file gives, `standard_pack_rule_clock_fixed` naming the
// file, the clock's `schedule` and the rule, and a server of the rules without an activity profile,
// `standard_pack_activity_profile_missing` naming the file, `/activity`, the server and its number
// of rules. Nothing is refused.
// - `tl_c1_standard_pack_check_lists_both_and_checks_the_root`: an installed root whose one rule
//   waits on an hourly clock and whose file has no profile is checked with both warnings; the same
//   root whose rule waits on the reset's minute beside its reset event, with a profile for every
//   server, is checked with neither;
// - `tl_c2_package_bundle_with_a_schedule_lists_both_and_writes`: the bundle is written with both;
// - `tl_c3_the_readiness_answers_both_on_no_pack_row`: the readiness of the first root answers both
//   among its warnings, which name no pack, so no row carries either.
// Neutral fixtures only: game `neutral`, server `test` (`gate_503_spc1`'s); no device, no Runtime,
// no clock read.

use crate::gate_503_spc1::{GAME, SERVER, hourly, outcome, rule};
use crate::{
    PackageBundleRequest, StandardPackCheckRequest, StandardPackReadyRequest,
    StandardPackRootFiles, check_standard_pack_root, judge_standard_pack_readiness, package_bundle,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The one package of the fixtures, its one end `completed` on `page_b`.
const OWN: &str = "neutral.time.own";
/// The end of [`OWN`].
const COMPLETED: &str = "completed";
/// The game's refresh, minute of the day on [`server_clock`], as catalog-a's reset event writes it.
const REFRESH: u16 = 240;

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    fs::write(path, serde_json::to_vec_pretty(value).expect("JSON")).expect("a file");
}

/// The package `package_id` in `directory` (`gate_503_spc1`'s): one trusted click from `home` (a
/// blue first pixel) to `page_b` (a red one), whose one mapping declares [`COMPLETED`] on `page_b`.
fn write_pack(directory: &Path, package_id: &str) {
    let control = json!({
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
    let probe = |page: &str, expected: [u8; 3]| {
        json!({
            "id": format!("{page}_colour"),
            "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
            "expected": expected
        })
    };
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "locale": "en-US",
        "goal": "TIME-LINT fixture",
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
        }],
        "scheduling_outcome": {"mappings": [
            {"outcome_key": COMPLETED, "effect": "no_designated_effect",
             "terminal_pages": ["page_b"]}
        ]}
    });
    for (path, value) in [
        ("control.json", control),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ] {
        write_json(&directory.join(path), &value);
    }
}

/// The game's server clock (catalog-a's).
fn server_clock() -> Value {
    json!({
        "kind": "server",
        "timezone_id": "etc/utc",
        "utc_offset_minutes": 0,
        "dst_offset_minutes": 0,
        "maintenance_drift_ms": 0
    })
}

/// The rule of [`OWN`] on `trigger`, stopping on its own [`COMPLETED`].
fn own_rule(trigger: Value) -> Value {
    rule(OWN, trigger, outcome(&format!("{OWN}.rule"), COMPLETED))
}

/// The schedule of [`OWN`]'s rule on an hourly clock, without a profile or an event.
fn fixed() -> Value {
    json!({"schema_version": "actingcommand.schedule.v1", "rules": [own_rule(hourly())]})
}

/// The schedule of [`OWN`]'s rule on the game's refresh, beside catalog-a's reset event at that
/// minute and catalog-a's profile for every server.
fn at_the_refresh() -> Value {
    json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [own_rule(json!({
            "kind": "clock",
            "schedule": {"kind": "daily", "clock_source": server_clock(), "minutes_of_day": [REFRESH]}
        }))],
        "activity": [{
            "id": "neutral.time.activity",
            "windows": [{
                "weekdays": [1, 2, 3, 4, 5, 6, 7],
                "utc_offset_minutes": 0,
                "start_minute_of_day": 480,
                "end_minute_of_day": 1320
            }],
            "daily_budget": 24,
            "max_window_iterations": 4,
            "session_max_ms": 7200000,
            "detection_budget": {
                "window_dispatch_limit": 4,
                "window_runtime_ms": 300000,
                "expected_duration_ms": 60000
            },
            "minimum_interval_ms": 60000,
            "maximum_interval_ms": 300000,
            "seed_source": "ledger",
            "resample_policy": "same_round_stable",
            "importance_milli": 1000,
            "goals": []
        }],
        "timeline": [{
            "id": "neutral.time.reset",
            "event_kind": "reset",
            "schedule": {"kind": "daily", "clock_source": server_clock(), "minutes_of_day": [REFRESH]},
            "duration_ms": 0,
            "invalidates_fact_prefixes": ["session.", "timeline."],
            "validity": {"from_unix_ms": 0, "until_unix_ms": null}
        }]
    })
}

/// An installed game root `<temporary>/packages/neutral/` of [`OWN`] and `schedule`.
fn installed(schedule: &Value) -> (TempDir, PathBuf) {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join("packages").join(GAME);
    write_pack(&game_root.join(OWN), OWN);
    write_json(
        &game_root.join("bundle.json"),
        &json!({"schema_version": "actingcommand.bundle.v4", "game": GAME, "packs": [{
            "package_id": OWN, "server": SERVER, "entry_task_id": "task",
            "path": format!("packs/{OWN}"), "file_count": 3, "byte_count": 64
        }]}),
    );
    write_json(&game_root.join("schedule.json"), schedule);
    (temp, game_root)
}

/// The two new codes' warnings among `warnings`, each its code and values without `path`, which
/// must name a `schedule.json`.
fn told(warnings: &[Outcome]) -> Vec<Value> {
    warnings
        .iter()
        .filter(|warning| {
            warning.is(SharedCode::StandardPackRuleClockFixed)
                || warning.is(SharedCode::StandardPackActivityProfileMissing)
        })
        .map(|warning| {
            assert!(
                warning
                    .value("path")
                    .and_then(Value::as_str)
                    .is_some_and(|path| Path::new(path).ends_with("schedule.json")),
                "{warning:?}"
            );
            let values = warning
                .values()
                .iter()
                .filter(|(key, _)| key.as_str() != "path")
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect::<serde_json::Map<String, Value>>();
            json!({"code": warning.code().as_str(), "values": values})
        })
        .collect()
}

/// What both warnings of [`fixed`] answer: the clock at the rule's trigger, then the server.
fn both() -> Vec<Value> {
    vec![
        json!({"code": "standard_pack_rule_clock_fixed", "values": {
            "game": GAME, "json_pointer": "/rules/0/trigger/schedule", "task_id": format!("{OWN}.rule")
        }}),
        json!({"code": "standard_pack_activity_profile_missing", "values": {
            "game": GAME, "json_pointer": "/activity", "server": SERVER, "count": 1
        }}),
    ]
}

#[test]
fn tl_c1_standard_pack_check_lists_both_and_checks_the_root() {
    for (schedule, expected) in [(fixed(), both()), (at_the_refresh(), Vec::new())] {
        let (_temp, game_root) = installed(&schedule);
        let checked = check_standard_pack_root(StandardPackCheckRequest { root: game_root })
            .unwrap_or_else(|error| {
                panic!("the root is checked: {}: {}", error.code, error.message)
            });
        assert_eq!(checked.status, "checked");
        assert_eq!(told(&checked.warnings), expected, "{schedule}");
    }
}

#[test]
fn tl_c2_package_bundle_with_a_schedule_lists_both_and_writes() {
    let temp = TempDir::new().expect("temporary directory");
    let applications = temp.path().join("applications.json");
    write_json(
        &applications,
        &json!({
            "schema_version": "actingcommand.applications.v1",
            "game": GAME,
            "servers": {SERVER: {"application_id": "com.example.neutral", "label": "Test"}}
        }),
    );
    let packs_root = temp.path().join("sources");
    write_pack(&packs_root.join(OWN), OWN);
    let schedule_file = temp.path().join("schedule.json");
    write_json(&schedule_file, &fixed());
    let written = package_bundle(PackageBundleRequest {
        applications,
        packs_root,
        out: temp.path().join("bundle"),
        source: None,
        maintenance: None,
        root_files: StandardPackRootFiles {
            schedule: Some(schedule_file),
            ..StandardPackRootFiles::default()
        },
    })
    .unwrap_or_else(|error| panic!("the bundle is written: {}: {}", error.code, error.message));
    assert_eq!(written.status, "written");
    assert_eq!(told(&written.warnings), both());
}

#[test]
fn tl_c3_the_readiness_answers_both_on_no_pack_row() {
    let (_temp, game_root) = installed(&fixed());
    let readiness = judge_standard_pack_readiness(&StandardPackReadyRequest {
        root: game_root,
        declared_package: None,
        installation: None,
    })
    .unwrap_or_else(|error| panic!("the readiness: {}: {}", error.code, error.message));
    assert_eq!(told(&readiness.warnings), both());
    for row in &readiness.packs {
        assert!(told(&row.warnings).is_empty(), "{row:?}");
    }
}
