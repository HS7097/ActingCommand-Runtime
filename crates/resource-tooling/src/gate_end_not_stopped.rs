// SPDX-License-Identifier: AGPL-3.0-only

// STOP-LINT (contracts/standard-pack-schedule.md, "A rule that runs again after nothing was done"):
// a rule bounded by nothing of its own whose package can end a run on an end where nothing was
// done, and that does not stop on that end, is warned of, `standard_pack_rule_end_not_stopped`,
// one warning per rule and end, naming the file, the rule's `feedback_stop`, the rule, its package
// and the end. Nothing is refused.
// - The check's own step (`rule_ends_not_stopped`) over packages on disk read by the Runtime's
//   metadata reader (its `no_effect_end_keys`): of a page-graph package the end mapped
//   `no_designated_effect`, not the one mapped `designated_effect_completed` (r1); of a
//   `linear_steps` package its ending page's end and its `on_empty` page's end, not its target
//   page's (r2); a package whose ends are busy, served by a remedy or uncertain gives none (r3);
//   nor does a package without `scheduling_outcome` (r4); a rule that stops on every end where
//   nothing was done is told nothing, the end where the work was done may keep it due (r5).
//   The step leaves the rules of a package the reader cannot read unjudged (the check's admission
//   of every package refuses such a root first), so every page a fixture's mapping ends on is
//   declared as every page of a task is, by a page rule, and r2 to r4 first hold their package to
//   reading.
// - The three callers, each warning beside what it did before: `standard-pack check` of an
//   installed root (c1), `package bundle --schedule` (c2), and `standard-pack adopt`, whose
//   derived stop names every normal end of the package, so its own rule is never told, while
//   another rule of the checkout is (c3).
// Neutral fixtures only: game `neutral`, server `test` (`gate_503_spc1`'s); no device, no Runtime,
// no clock read.

use crate::gate_464_p1::NoLab;
use crate::gate_503_spc1::{GAME, SERVER, hourly, outcome, rule};
use crate::package_directory::PACK_DEADLINE;
use crate::standard_pack_check::{CHECK_LABEL, rule_ends_not_stopped};
use crate::{
    AdoptDecision, AdoptLab, AdoptSource, AdoptWorktree, PackageBundleRequest,
    StandardPackAdoptRequest, StandardPackCheckRequest, StandardPackRootFiles,
    check_standard_pack_root, package_bundle, standard_pack_adopt,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    StandardPackRoot, StandardPackRootBytes, canonical_json_bytes, read_standard_pack_root,
};
use actingcommand_execution_kernel::PreparedContainedTask;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tempfile::TempDir;

/// A page-graph package whose designated operation `go` maps `done` and whose other end on the
/// same page maps `nothing`.
const GRAPH: &str = "neutral.ens.graph";
/// A page-graph package whose three ends are busy, served by a remedy and uncertain.
const MARKED: &str = "neutral.ens.marked";
/// A `linear_steps` package: `done_k` on its target page, `ended_k` on an ending page (a page no
/// step leaves or reaches, declared by its page rule as a package declares its ending pages),
/// `empty_k` on the last step's page, where a select step's `on_empty` would end it (the metadata
/// reader runs no linear admission, which would want that select step there).
const LINEAR: &str = "neutral.ens.linear";
/// A page-graph package without `scheduling_outcome`.
const PLAIN: &str = "neutral.ens.plain";
/// The package of the callers' tests, its one end `completed` on `page_b`, as `gate_503_spc1`
/// writes its packages.
const OWN: &str = "neutral.ens.own";
/// The end of the callers' package.
const COMPLETED: &str = "completed";

fn write_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    fs::write(path, serde_json::to_vec_pretty(value).expect("JSON")).expect("a file");
}

/// Writes a package directory: `control`, its empty resource table and its one task `task`.
fn write_files(directory: &Path, control: Value, task: Value) {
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

/// A colour probe of `page`, told by its first pixel `expected`.
fn probe(page: &str, expected: [u8; 3]) -> Value {
    json!({
        "id": format!("{page}_colour"),
        "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
        "expected": expected
    })
}

/// The page-graph package `package_id` (`gate_503_spc1`'s): one trusted click `go` from `home` (a
/// blue first pixel) to `page_b` (a red one), with `scheduling_outcome` when given, and `ends`, the
/// further pages its mappings end on, each declared as `home` and `page_b` are, by a colour probe
/// of its first pixel and a page rule.
fn write_graph(
    directory: &Path,
    package_id: &str,
    scheduling_outcome: Option<Value>,
    ends: &[(&str, [u8; 3])],
) {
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
    let mut task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "locale": "en-US",
        "goal": "STOP-LINT fixture",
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
    for &(page, expected) in ends {
        task["color_probes"]
            .as_array_mut()
            .expect("the colour probes")
            .push(probe(page, expected));
        task["page_rules"][page] = json!({"required": [format!("{page}_colour")]});
    }
    if let Some(declaration) = scheduling_outcome {
        task["scheduling_outcome"] = declaration;
    }
    write_files(directory, control, task);
}

/// The `linear_steps` package `package_id` (`gate_506_s4`'s shape): `open` from `home` into
/// `list`, `start` from `list` to its target page `done`, with `scheduling_outcome`; its ending
/// page `ended` is declared as the others are, by a colour probe and a page rule (as the host's
/// `gate_463_k2` package declares its ending page), with no step to or from it.
fn write_linear(directory: &Path, package_id: &str, scheduling_outcome: Value) {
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
        "max_steps": 2
    });
    let click = |id: &str, from: &str, to: &str| {
        json!({"id": id, "from": from, "to": to,
               "click": {"kind": "point", "x": 1, "y": 0},
               "unguarded_trusted_coordinate": true, "retryable": false})
    };
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "locale": "en-US",
        "goal": "STOP-LINT fixture",
        "coordinate_space": {"width": 16, "height": 9},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [
            probe("home", [0, 0, 255]),
            probe("list", [255, 0, 0]),
            probe("done", [255, 255, 0]),
            probe("ended", [0, 255, 0])
        ],
        "page_rules": {
            "home": {"required": ["home_colour"]},
            "list": {"required": ["list_colour"]},
            "done": {"required": ["done_colour"]},
            "ended": {"required": ["ended_colour"]}
        },
        "entry_page": "home",
        "target_page": "done",
        "max_steps": 2,
        "operations": [click("open", "home", "list"), click("start", "list", "done")],
        "scheduling_outcome": scheduling_outcome
    });
    write_files(directory, control, task);
}

/// One mapping of `key` on `page`, of the effect `effect`, with `extra` members.
fn mapping(key: &str, effect: &str, page: &str, extra: Value) -> Value {
    let mut written = json!({"outcome_key": key, "effect": effect, "terminal_pages": [page]});
    if let (Some(members), Value::Object(extra)) = (written.as_object_mut(), extra) {
        members.extend(extra);
    }
    written
}

/// The four packages of the step's tests in `game_root`, each in the directory of its id, and the
/// root as the contract crate reads its `bundle.json`.
fn installed(game_root: &Path) -> StandardPackRoot {
    write_graph(
        &game_root.join(GRAPH),
        GRAPH,
        Some(json!({"designated_operation": "go", "mappings": [
            mapping("done", "designated_effect_completed", "page_b", json!({})),
            mapping("nothing", "no_designated_effect", "page_b", json!({})),
        ]})),
        &[],
    );
    write_graph(
        &game_root.join(MARKED),
        MARKED,
        Some(json!({"mappings": [
            mapping("busy_k", "no_designated_effect", "busy_page", json!({"busy": true})),
            mapping("short_k", "no_designated_effect", "short_page", json!({"remedy":
                {"need": "need_a", "capabilities": ["cap_z"], "default": ["cap_z"]}})),
            mapping("unsure_k", "no_designated_effect", "page_b", json!({"uncertain": true})),
        ]})),
        &[("busy_page", [0, 255, 0]), ("short_page", [255, 255, 255])],
    );
    write_linear(
        &game_root.join(LINEAR),
        LINEAR,
        json!({"mappings": [
            mapping("done_k", "no_designated_effect", "done", json!({})),
            mapping("ended_k", "no_designated_effect", "ended", json!({})),
            mapping("empty_k", "no_designated_effect", "list", json!({})),
        ]}),
    );
    write_graph(&game_root.join(PLAIN), PLAIN, None, &[]);
    let listed = [GRAPH, MARKED, LINEAR, PLAIN]
        .iter()
        .map(|package_id| {
            json!({
                "package_id": package_id, "server": SERVER, "entry_task_id": "task",
                "path": format!("packs/{package_id}"), "file_count": 3, "byte_count": 64
            })
        })
        .collect::<Vec<_>>();
    let bundle = serde_json::to_vec_pretty(&json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": listed
    }))
    .expect("bundle JSON");
    fs::write(game_root.join("bundle.json"), &bundle).expect("bundle.json");
    read_standard_pack_root(
        StandardPackRootBytes {
            bundle: Some(bundle.as_slice()),
            ..StandardPackRootBytes::default()
        },
        GAME,
    )
    .unwrap_or_else(|issue| panic!("the root reads: {issue}"))
    .expect("the root holds bundle.json")
}

/// The trigger of a rule bounded by nothing of its own: the negation of a clock.
fn unbounded() -> Value {
    json!({"kind": "not", "predicate": hourly()})
}

/// The rule of `package_id` on [`unbounded`], stopping on `feedback_stop`.
fn unbounded_rule(package_id: &str, feedback_stop: Value) -> Value {
    rule(package_id, unbounded(), feedback_stop)
}

fn schedule_of(rules: Vec<Value>) -> Value {
    json!({"schema_version": "actingcommand.schedule.v1", "rules": rules})
}

/// One warning: the pointer, the rule, its package and the end.
type Told = (String, String, String, String);

fn told(index: usize, package_id: &str, key: &str) -> Told {
    (
        format!("/rules/{index}/feedback_stop"),
        format!("{package_id}.rule"),
        package_id.to_owned(),
        key.to_owned(),
    )
}

/// The values of `warning`, which must be the new code naming `game` and a `schedule.json`.
fn values_of(warning: &Outcome) -> Told {
    assert!(
        warning.is(SharedCode::StandardPackRuleEndNotStopped),
        "{warning:?}"
    );
    let values = Value::Object(warning.values().clone());
    assert_eq!(values["game"], GAME, "{values}");
    assert!(
        values["path"]
            .as_str()
            .is_some_and(|path| Path::new(path).ends_with("schedule.json")),
        "{values}"
    );
    let text = |member: &str| {
        values[member]
            .as_str()
            .unwrap_or_else(|| panic!("no {member}: {values}"))
            .to_owned()
    };
    (
        text("json_pointer"),
        text("task_id"),
        text("package_id"),
        text("outcome_key"),
    )
}

/// The step's warnings of the `schedule.json` `document` over the four packages.
fn step_of(document: &Value) -> Vec<Told> {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join(GAME);
    let root = installed(&game_root);
    let path = game_root.join("schedule.json");
    let bytes = serde_json::to_vec_pretty(document).expect("schedule JSON");
    fs::write(&path, &bytes).expect("schedule.json");
    rule_ends_not_stopped(GAME, &root, &bytes, &path, &|directory: &str| {
        game_root.join(directory)
    })
    .unwrap_or_else(|error| panic!("the check's step runs: {}: {}", error.code, error.message))
    .iter()
    .map(values_of)
    .collect()
}

/// The outcome keys and the ends on which a run did nothing of the package `package_id` of
/// [`installed`], as the Runtime's metadata reader reads them for the step; a package it cannot
/// read fails the test, since the step would leave its rules unjudged and so tell nothing.
fn read_ends(package_id: &str) -> (Vec<String>, Vec<String>) {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join(GAME);
    installed(&game_root);
    let read = PreparedContainedTask::read_remedy_declarations(
        CHECK_LABEL,
        &game_root.join(package_id),
        Instant::now() + PACK_DEADLINE,
    )
    .unwrap_or_else(|error| panic!("{package_id} reads: {error}"));
    (read.outcome_keys, read.no_effect_end_keys)
}

// Of the page-graph package the end mapped `no_designated_effect` is told, at the rule's
// `feedback_stop`; the end its designated operation completed is not, though the rule stops on
// neither (its stop is a clock).
#[test]
fn ens_r1_a_page_graph_pack_tells_its_end_without_the_effect_not_the_one_with_it() {
    assert_eq!(
        step_of(&schedule_of(vec![unbounded_rule(GRAPH, hourly())])),
        [told(0, GRAPH, "nothing")]
    );
}

// Of the `linear_steps` package, which declares no effect, by its pages: its ending page's end and
// the end on the page of a select step's `on_empty` are told, two warnings of one rule in mapping
// order; its target page's end is not. The reader reads the package and those two ends of it.
#[test]
fn ens_r2_a_linear_pack_tells_its_ending_and_on_empty_ends_not_its_target_pages() {
    assert_eq!(
        read_ends(LINEAR),
        (
            vec![
                "done_k".to_owned(),
                "ended_k".to_owned(),
                "empty_k".to_owned()
            ],
            vec!["ended_k".to_owned(), "empty_k".to_owned()],
        )
    );
    assert_eq!(
        step_of(&schedule_of(vec![unbounded_rule(LINEAR, hourly())])),
        [told(0, LINEAR, "ended_k"), told(0, LINEAR, "empty_k")]
    );
}

// Ends that are busy, served by a remedy or uncertain are no normal ends: the reader reads the
// package's three keys and none of them as an end on which a run did nothing, and nothing is told.
#[test]
fn ens_r3_busy_remedy_and_uncertain_ends_tell_nothing() {
    assert_eq!(
        read_ends(MARKED),
        (
            vec![
                "busy_k".to_owned(),
                "short_k".to_owned(),
                "unsure_k".to_owned()
            ],
            Vec::new(),
        )
    );
    assert!(step_of(&schedule_of(vec![unbounded_rule(MARKED, hourly())])).is_empty());
}

// A package without `scheduling_outcome` declares no end: the reader reads it and no key of it,
// and nothing is told.
#[test]
fn ens_r4_a_pack_without_scheduling_outcome_tells_nothing() {
    assert_eq!(read_ends(PLAIN), (Vec::new(), Vec::new()));
    assert!(step_of(&schedule_of(vec![unbounded_rule(PLAIN, hourly())])).is_empty());
}

// A rule that stops on every end where nothing was done is told nothing: of the page-graph package
// its own `nothing`, of the linear package its own `ended_k` and `empty_k` under `any`. The end
// where the work was done may keep it due.
#[test]
fn ens_r5_a_rule_that_stops_on_every_end_where_nothing_was_done_is_told_nothing() {
    let graph = format!("{GRAPH}.rule");
    let linear = format!("{LINEAR}.rule");
    assert!(
        step_of(&schedule_of(vec![
            unbounded_rule(GRAPH, outcome(&graph, "nothing")),
            unbounded_rule(
                LINEAR,
                json!({"kind": "any", "predicates": [
                    outcome(&linear, "ended_k"), outcome(&linear, "empty_k")
                ]}),
            ),
        ]))
        .is_empty()
    );
}

/// An installed game root `<temporary>/packages/neutral/` of [`OWN`] and `schedule`.
fn installed_own(schedule: &Value) -> (TempDir, PathBuf) {
    let temp = TempDir::new().expect("temporary directory");
    let game_root = temp.path().join("packages").join(GAME);
    write_graph(&game_root.join(OWN), OWN, Some(own_outcome()), &[]);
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

/// The one mapping of [`OWN`]: `completed` on `page_b`.
fn own_outcome() -> Value {
    json!({"mappings": [mapping(COMPLETED, "no_designated_effect", "page_b", json!({}))]})
}

/// The warnings of the new code among `warnings`.
fn new_code(warnings: &[Outcome]) -> Vec<Told> {
    warnings
        .iter()
        .filter(|warning| warning.is(SharedCode::StandardPackRuleEndNotStopped))
        .map(values_of)
        .collect()
}

// `standard-pack check` of an installed root whose rule of OWN is bounded by nothing and stops on a
// clock checks the root and warns of the rule's `completed`; the same root whose rule stops on its
// own `completed` is checked as well, without the warning.
#[test]
fn ens_c1_standard_pack_check_warns_and_checks_the_root() {
    let rule_id = format!("{OWN}.rule");
    for (stop, expected) in [
        (hourly(), vec![told(0, OWN, COMPLETED)]),
        (outcome(&rule_id, COMPLETED), Vec::new()),
    ] {
        let (_temp, game_root) = installed_own(&schedule_of(vec![unbounded_rule(OWN, stop)]));
        let checked = check_standard_pack_root(StandardPackCheckRequest { root: game_root })
            .unwrap_or_else(|error| {
                panic!("the root is checked: {}: {}", error.code, error.message)
            });
        assert_eq!(checked.status, "checked");
        assert_eq!(new_code(&checked.warnings), expected);
    }
}

// `package bundle --schedule` of the same package and rule writes the bundle and lists the
// warning, naming the `--schedule` file.
#[test]
fn ens_c2_package_bundle_with_a_schedule_warns_and_writes() {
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
    write_graph(&packs_root.join(OWN), OWN, Some(own_outcome()), &[]);
    let schedule_file = temp.path().join("schedule.json");
    write_json(
        &schedule_file,
        &schedule_of(vec![unbounded_rule(OWN, hourly())]),
    );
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
    assert_eq!(new_code(&written.warnings), [told(0, OWN, COMPLETED)]);
}

/// The package a checkout holds, with its rule (c3).
const EXISTING: &str = "neutral.ens.existing";
/// The package c3 adopts.
const ADOPTED: &str = "neutral.ens.adopted";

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

// `standard-pack adopt` (`gate_503_spc1`'s checkout and package) of a business package whose
// decision gives a trigger bounded by nothing: the derived `feedback_stop` names every normal end
// of the package (`completed`), so its rule is never told; the checkout's existing rule, bounded by
// nothing and stopping on a clock, is, and the answer counts that warning among those of other
// packages.
#[test]
fn ens_c3_an_adopted_rule_with_its_derived_stop_is_never_told() {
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
    write_graph(
        &repo.join("packs").join(EXISTING),
        EXISTING,
        Some(own_outcome()),
        &[],
    );
    write_canonical(
        &repo.join("schedule.json"),
        &schedule_of(vec![unbounded_rule(EXISTING, hourly())]),
    );
    // The adopted package, its entry task's provenance a recording checked offline.
    let source = temp.path().join("source");
    write_graph(&source, ADOPTED, Some(own_outcome()), &[]);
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
            "trigger": unbounded(),
            "value": {"fixed_value_milli": 9000, "origin": "pack"}
        }),
    );

    let answer = standard_pack_adopt(
        StandardPackAdoptRequest {
            repo: repo.clone(),
            source: AdoptSource::Package(source),
            decision: Some(AdoptDecision::Document(decision)),
            replace: false,
            dry_run: true,
            state_dir: state,
            at_unix_ms: 1_000,
        },
        &Committed,
    )
    .unwrap_or_else(|error| panic!("the package is adopted: {}: {}", error.code, error.message));
    // The new rule's id is its package's.
    assert_eq!(
        answer.rule.as_ref().map(|rule| &rule["feedback_stop"]),
        Some(&outcome(ADOPTED, COMPLETED)),
        "the stop derived from the package's one normal end"
    );
    assert!(
        new_code(&answer.warnings).is_empty(),
        "{:#?}",
        answer.warnings
    );
    let code = SharedCode::StandardPackRuleEndNotStopped.as_str();
    assert_eq!(
        answer
            .other_packages_warnings
            .as_ref()
            .and_then(|others| others.counts.get(code)),
        Some(&1),
        "the existing rule's warning: {:#?}",
        answer.other_packages_warnings
    );
}
