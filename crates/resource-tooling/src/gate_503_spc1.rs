// SPDX-License-Identifier: AGPL-3.0-only

// #503 SPC-1 (0.12.106; register §1.567; contracts/standard-pack-schedule.md, "Outcome keys a rule
// names"): `actinglab standard-pack check` holds every outcome key a member of `schedule.json`
// names of a rule's outcome, held or not, to what the rule's package declares in its entry task's
// `scheduling_outcome`, by the policy crate's one comparison; the first that it does not declare
// fails the check, `standard_pack_rule_outcome_undeclared`, naming the rule, the member, the key
// and the package.
// - `spc1_r1_a_rules_stop_on_an_undeclared_key_fails_the_check_naming_rule_member_key_package`;
// - `spc1_r2_a_held_rules_stop_on_an_undeclared_key_fails_the_check_alike`;
// - `spc1_r3_a_trigger_that_names_an_undeclared_key_through_any_fails_the_check`;
// - `spc1_r4_a_root_whose_rules_name_declared_keys_is_checked`;
// - fix round 1, `spc1_r5_an_adoption_is_refused_when_another_rule_names_an_undeclared_key`:
//   `standard-pack adopt` of a package whose own rule names only its declared key, into a
//   checkout whose existing rule stops on a key its package does not declare, is refused by the
//   check of its tree with the new code naming the checkout's `schedule.json`, and writes nothing.
// Neutral fixtures only: game `neutral`, server `test`, source packages that declare the key
// `completed` (as `gate_455_gr1` writes them since SPC-1); no device, no Runtime, no clock read.

use crate::gate_464_p1::NoLab;
use crate::{
    AdoptDecision, AdoptLab, AdoptSource, AdoptWorktree, StandardPackAdoptRequest,
    StandardPackCheckRequest, check_standard_pack_root, standard_pack_adopt,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{LabErrorClass, canonical_json_bytes};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

pub(crate) const GAME: &str = "neutral";
pub(crate) const SERVER: &str = "test";
/// The package of the open rule.
const OWN: &str = "neutral.spc1.own";
/// The package `schedule.json` holds.
const HELD: &str = "neutral.spc1.held";
const DECLARED: &str = "completed";
const UNDECLARED: &str = "gone";

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    fs::write(path, serde_json::to_vec_pretty(value).expect("JSON")).expect("a file");
}

/// The source package `package_id` in `directory`: one trusted click from `home` (a blue first
/// pixel) to `page_b` (a red one), whose one mapping declares [`DECLARED`] on `page_b`.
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
        "goal": "SPC-1 fixture",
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
            {"outcome_key": DECLARED, "effect": "no_designated_effect",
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

pub(crate) fn outcome(task_id: &str, key: &str) -> Value {
    json!({
        "kind": "outcome",
        "task_id": task_id,
        "outcome_key": key,
        "comparison": "eq",
        "value": {"type": "boolean", "value": true}
    })
}

pub(crate) fn hourly() -> Value {
    json!({
        "kind": "clock",
        "schedule": {
            "kind": "interval",
            "clock_source": {"kind": "local"},
            "every_ms": 3600000,
            "anchor_ms": 0
        }
    })
}

/// The rule `<package_id>.rule` of `package_id` on `trigger`, stopping on `feedback_stop`.
pub(crate) fn rule(package_id: &str, trigger: Value, feedback_stop: Value) -> Value {
    json!({
        "id": format!("{package_id}.rule"),
        "package_id": package_id,
        "priority": 100,
        "trigger": trigger,
        "feedback_stop": feedback_stop,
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
    })
}

/// The rule of [`OWN`] stopping on its own outcome `own_key`, the rule of [`HELD`] (held) on its
/// own `held_key`; both triggered hourly.
fn schedule(own_key: &str, held_key: &str) -> Value {
    let own = format!("{OWN}.rule");
    let held = format!("{HELD}.rule");
    json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [
            rule(OWN, hourly(), outcome(&own, own_key)),
            rule(HELD, hourly(), outcome(&held, held_key))
        ],
        "held": [{"package_id": HELD, "reason": "Fixture: waits for its first trial."}]
    })
}

/// An installed game root `<temporary>/packages/neutral/`: `bundle.json` listing both packages,
/// each in its directory, and `schedule`.
fn installed(schedule: &Value) -> (TempDir, PathBuf) {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join("packages").join(GAME);
    let mut listed = Vec::new();
    for package_id in [OWN, HELD] {
        write_pack(&game_root.join(package_id), package_id);
        listed.push(json!({
            "package_id": package_id, "server": SERVER, "entry_task_id": "task",
            "path": format!("packs/{package_id}"), "file_count": 3, "byte_count": 64
        }));
    }
    write_json(
        &game_root.join("bundle.json"),
        &json!({"schema_version": "actingcommand.bundle.v4", "game": GAME, "packs": listed}),
    );
    write_json(&game_root.join("schedule.json"), schedule);
    (temp, game_root)
}

/// The check of `schedule`'s root, which must fail with the new code; the values of its outcome.
fn refused(schedule: &Value) -> Value {
    let (_temp, game_root) = installed(schedule);
    let error = check_standard_pack_root(StandardPackCheckRequest { root: game_root })
        .expect_err("a rule names an outcome key its package does not declare");
    assert_eq!(
        error.code,
        SharedCode::StandardPackRuleOutcomeUndeclared.as_str(),
        "{}",
        error.message
    );
    assert_eq!(
        error.class,
        LabErrorClass::UsageValidation,
        "{}",
        error.message
    );
    let outcome = error
        .details
        .as_ref()
        .and_then(|details| details.get("outcome"))
        .unwrap_or_else(|| panic!("no details.outcome: {}", error.message))
        .clone();
    assert_eq!(
        outcome["code"],
        SharedCode::StandardPackRuleOutcomeUndeclared.as_str()
    );
    let values = outcome["values"].clone();
    assert_eq!(values["game"], GAME, "{values}");
    assert!(
        values["path"]
            .as_str()
            .is_some_and(|path| Path::new(path).ends_with("schedule.json")),
        "{values}"
    );
    values
}

#[test]
fn spc1_r1_a_rules_stop_on_an_undeclared_key_fails_the_check_naming_rule_member_key_package() {
    let values = refused(&schedule(UNDECLARED, DECLARED));
    assert_eq!(
        values["json_pointer"], "/rules/0/feedback_stop/outcome_key",
        "{values}"
    );
    assert_eq!(values["task_id"], format!("{OWN}.rule"), "{values}");
    assert_eq!(values["package_id"], OWN, "{values}");
    assert_eq!(values["outcome_key"], UNDECLARED, "{values}");
}

#[test]
fn spc1_r2_a_held_rules_stop_on_an_undeclared_key_fails_the_check_alike() {
    let values = refused(&schedule(DECLARED, UNDECLARED));
    assert_eq!(
        values["json_pointer"], "/rules/1/feedback_stop/outcome_key",
        "{values}"
    );
    assert_eq!(values["task_id"], format!("{HELD}.rule"), "{values}");
    assert_eq!(values["package_id"], HELD, "{values}");
    assert_eq!(values["outcome_key"], UNDECLARED, "{values}");
}

#[test]
fn spc1_r3_a_trigger_that_names_an_undeclared_key_through_any_fails_the_check() {
    let own = format!("{OWN}.rule");
    let mut document = schedule(DECLARED, DECLARED);
    document["rules"][0]["trigger"] = json!({
        "kind": "any",
        "predicates": [hourly(), outcome(&own, UNDECLARED)]
    });
    let values = refused(&document);
    assert_eq!(
        values["json_pointer"], "/rules/0/trigger/predicates/1/outcome_key",
        "{values}"
    );
    assert_eq!(values["task_id"], own, "{values}");
    assert_eq!(values["package_id"], OWN, "{values}");
    assert_eq!(values["outcome_key"], UNDECLARED, "{values}");
}

#[test]
fn spc1_r4_a_root_whose_rules_name_declared_keys_is_checked() {
    let (_temp, game_root) = installed(&schedule(DECLARED, DECLARED));
    let checked = check_standard_pack_root(StandardPackCheckRequest { root: game_root })
        .unwrap_or_else(|error| panic!("the root is checked: {}: {}", error.code, error.message));
    assert_eq!(checked.status, "checked");
    assert!(
        checked
            .warnings
            .iter()
            .all(|warning| !warning.is(SharedCode::StandardPackRuleOutcomeUndeclared)),
        "{:#?}",
        checked.warnings
    );
}

/// The package a checkout holds, with its rule (r5).
const EXISTING: &str = "neutral.spc1.existing";
/// The package r5 adopts.
const ADOPTED: &str = "neutral.spc1.adopted";

/// The version control of a checkout whose every change is committed.
struct Committed;

impl AdoptWorktree for Committed {
    fn changes_under(&self, _repo: &Path, _relative: &str) -> Result<Vec<String>, Outcome> {
        Ok(Vec::new())
    }

    fn lab(&self) -> &dyn AdoptLab {
        &NoLab
    }
}

/// Writes `value` in the canonical form, as a checkout's root files are written.
fn write_canonical(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    fs::write(path, canonical_json_bytes(value).expect("canonical JSON")).expect("a file");
}

/// Every file below `root`, by its `/`-separated path relative to it.
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    collect(root, root, &mut files);
    files
}

fn collect(root: &Path, directory: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            collect(root, &path, files);
        } else {
            let relative = path
                .strip_prefix(root)
                .expect("below the root")
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            files.insert(relative, fs::read(&path).expect("the file"));
        }
    }
}

// Fix round 1 (the review's second test): a checkout whose existing rule stops on `gone`, a key
// its package does not declare, and a business adoption of another package whose own rule (its
// stop derived from the package's one key, `completed`) names only what that package declares.
// The adopted rule's own keys pass; the check of the tree as it would be written then refuses the
// adoption at the existing rule, `standard_pack_rule_outcome_undeclared` with its pointer, rule,
// package and key, its `path` the checkout's `schedule.json` (not the check tree's copy), and
// nothing is written in the checkout or kept.
#[test]
fn spc1_r5_an_adoption_is_refused_when_another_rule_names_an_undeclared_key() {
    let temp = TempDir::new().expect("temporary directory");
    let repo = temp.path().join("repo");
    let state = temp.path().join("state");
    write_canonical(
        &repo.join("applications.json"),
        &json!({
            "schema_version": "actingcommand.applications.v1",
            "game": GAME,
            "servers": {SERVER: {"application_id": "com.example.neutral", "label": "Test"}}
        }),
    );
    write_canonical(&repo.join("maintenance.json"), &json!([]));
    write_pack(&repo.join("packs").join(EXISTING), EXISTING);
    let existing_rule = format!("{EXISTING}.rule");
    write_canonical(
        &repo.join("schedule.json"),
        &json!({
            "schema_version": "actingcommand.schedule.v1",
            "rules": [rule(EXISTING, hourly(), outcome(&existing_rule, UNDECLARED))]
        }),
    );
    // The adopted package, its entry task's provenance a recording checked offline.
    let source = temp.path().join("source");
    write_pack(&source, ADOPTED);
    let task_path = source
        .join("resources")
        .join("operations")
        .join("task")
        .join("task.json");
    let mut task: Value =
        serde_json::from_slice(&fs::read(&task_path).expect("the task")).expect("task JSON");
    task["provenance"] = json!({
        "source": "lab_record",
        "record_id": "rec-1",
        "generator": "actinglab record stop",
        "steps": [{"step": 1, "click": {"needs_review": false}}],
        "warnings": [],
        "cross_check": {"status": "passed"}
    });
    write_json(&task_path, &task);
    let decision = temp.path().join("decision.json");
    write_json(
        &decision,
        &json!({
            "schema_version": "actingcommand.pack-decision.v1",
            "class": "business",
            "trigger": hourly(),
            "value": {"fixed_value_milli": 9000, "origin": "pack"}
        }),
    );
    let before = tree(&repo);

    let error = standard_pack_adopt(
        StandardPackAdoptRequest {
            repo: repo.clone(),
            source: AdoptSource::Package(source),
            decision: Some(AdoptDecision::Document(decision)),
            replace: false,
            dry_run: false,
            state_dir: state.clone(),
            at_unix_ms: 1_000,
        },
        &Committed,
    )
    .expect_err("another rule names a key its package does not declare");
    assert_eq!(
        error.code,
        SharedCode::StandardPackRuleOutcomeUndeclared.as_str(),
        "{}",
        error.message
    );
    assert_eq!(
        error.class,
        LabErrorClass::UsageValidation,
        "{}",
        error.message
    );
    let values = error
        .details
        .as_ref()
        .and_then(|details| details.get("outcome"))
        .map(|outcome| outcome["values"].clone())
        .unwrap_or_else(|| panic!("no details.outcome: {}", error.message));
    assert_eq!(values["game"], GAME, "{values}");
    assert_eq!(
        values["json_pointer"], "/rules/0/feedback_stop/outcome_key",
        "{values}"
    );
    assert_eq!(values["task_id"], existing_rule, "{values}");
    assert_eq!(values["package_id"], EXISTING, "{values}");
    assert_eq!(values["outcome_key"], UNDECLARED, "{values}");
    assert_eq!(
        values["path"].as_str().map(Path::new),
        Some(repo.join("schedule.json").as_path()),
        "the checkout's schedule.json: {values}"
    );
    assert_eq!(tree(&repo), before, "nothing written: {}", error.message);
    assert!(
        !state.join("adopt").exists(),
        "nothing kept: {}",
        error.message
    );
}
