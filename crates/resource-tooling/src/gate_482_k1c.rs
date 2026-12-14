// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-C (0.12.112; contracts/standard-pack-schedule.md, "Outcome keys a rule names",
// "A stop on an uncertain end"): a mapping that declares `"uncertain": true` maps the end of a
// select step that passed over names out of its dictionary and found none it wants, so no rule may
// stop on its key. `standard-pack check` and `package bundle --schedule` run one step after their
// comparison with the declared keys (`uncertain_rule_stops`, whose deferred list `standard-pack
// adopt` refuses at the tree's first): every rule's `feedback_stop`, under `not` or not, that names
// such a key of a rule's outcome, by the policy crate's one comparison over the Runtime's metadata
// reader (`read_remedy_declarations`, its `uncertain_outcome_keys`); the first is refused
// `standard_pack_rule_stop_uncertain` (usage_validation) naming the file, the pointer, the rule,
// its package and the key. A `trigger` may name the key, and a package that declares no uncertain
// key gives nothing. The step is called as the check calls it, over a game root of assembled
// packages in a temporary directory (as `gate_ss5` and `gate_506_s4` call theirs): the whole check
// also admits every package, and a package that maps an uncertain end is admitted only beside a
// select step whose second key it is, which these packages do not need to be read.
// - `k1c_r1_the_checks_step_names_each_stop_on_an_uncertain_key_and_refuses_with_its_code`;
// - `k1c_r2_a_trigger_on_the_uncertain_key_and_a_package_without_one_name_nothing`.
// Neutral fixtures only: game `neutral`, server `test` (`gate_503_spc1`'s); no device, no Runtime,
// no clock read.

use crate::gate_503_spc1::{GAME, SERVER, hourly, outcome, rule};
use crate::standard_pack_check::{rule_stop_uncertain, uncertain_rule_stops};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::{
    LabError, LabErrorClass, StandardPackRoot, StandardPackRootBytes, read_standard_pack_root,
};
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::FileOptions;

/// Two packages that declare `card_unsure` uncertain, and one that declares no uncertain key.
const FIRST: &str = "neutral.k1c.first";
const SECOND: &str = "neutral.k1c.second";
const PLAIN: &str = "neutral.k1c.plain";
/// Each package's end on `terminal`, and, uncertain, its second one there.
const READ: &str = "read";
const UNSURE: &str = "card_unsure";

/// The rule `gate_503_spc1::rule` writes for `package_id`.
fn rule_of(package_id: &str) -> String {
    format!("{package_id}.rule")
}

fn schedule_of(rules: Vec<Value>) -> Value {
    json!({"schema_version": "actingcommand.schedule.v1", "rules": rules})
}

/// Writes the assembled package `package_id` at `path` (`gate_ss5`'s reader without its marks): a
/// guarded tap from `home` to `terminal`, its end `read` on `terminal` and, where `uncertain`,
/// `card_unsure` declared uncertain on the same page.
fn write_assembled(path: &Path, package_id: &str, uncertain: bool) {
    let mut mappings = vec![
        json!({"outcome_key": READ, "effect": "no_designated_effect",
                                   "terminal_pages": ["terminal"]}),
    ];
    if uncertain {
        mappings.push(
            json!({"outcome_key": UNSURE, "effect": "no_designated_effect",
                             "terminal_pages": ["terminal"], "uncertain": true}),
        );
    }
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "coordinate_space": {"width": 2, "height": 1},
        "entry_page": "home",
        "target_page": "terminal",
        "scheduling_outcome": {"mappings": mappings},
        "operations": [{
            "id": "open_terminal",
            "from": "home",
            "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "guard": {
                "page_id": "home",
                "target_id": "guard/ready",
                "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                "color_probe": "guard/ready"
            },
            "retryable": false
        }]
    });
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_id,
        "execution_mode": "navigable_route",
        "game": GAME,
        "server": SERVER,
        "resolution": {"width": 2, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 50,
        "timeout_ms": 5000,
        "max_steps": 2
    });
    let pack = json!({
        "schema_version": "0.7",
        "game": GAME,
        "server": SERVER,
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [255, 0, 0]},
            {"type": "color", "id": "page/terminal",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [0, 0, 255]},
            {"type": "color", "id": "guard/ready",
             "region": {"x": 1, "y": 0, "width": 1, "height": 1}, "expected": [0, 255, 0]}
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home"], "optional": [], "forbidden": []},
            {"id": "neutral/terminal", "required": ["page/terminal"], "optional": [],
             "forbidden": []}
        ]
    });
    let files = [
        ("control.json", control),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", pack),
        ("resources/recognition/neutral.test.pages.json", pages),
    ];
    let mut zip = ZipWriter::new(File::create(path).expect("package file"));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, contents) in files {
        zip.start_file(name, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&contents).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package");
}

/// The game root: a bundle index v4 with the three packages on the one server.
fn root() -> StandardPackRoot {
    let pack = |package_id: &str| {
        json!({
            "package_id": package_id, "server": SERVER, "entry_task_id": "task",
            "path": format!("packs/{package_id}"), "file_count": 5, "byte_count": 64
        })
    };
    let bundle = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": [pack(FIRST), pack(SECOND), pack(PLAIN)]
    }))
    .expect("bundle bytes");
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

/// One stop the step finds: its pointer, the rule whose end it names, that rule's package and the
/// key.
type Found = (String, String, String, String);

/// The check's step over `document` and the three packages: each stop it finds, and the refusal of
/// the first as the check makes it.
fn step_of(document: &Value) -> (Vec<Found>, Option<LabError>) {
    let temp = TempDir::new().expect("temporary directory");
    for (package_id, uncertain) in [(FIRST, true), (SECOND, true), (PLAIN, false)] {
        write_assembled(
            &temp.path().join(format!("{package_id}.zip")),
            package_id,
            uncertain,
        );
    }
    let path = temp.path().join("schedule.json");
    let bytes = serde_json::to_vec_pretty(document).expect("schedule bytes");
    let packs = |directory: &str| -> PathBuf { temp.path().join(format!("{directory}.zip")) };
    let found = uncertain_rule_stops(GAME, &root(), &bytes, &path, &packs)
        .unwrap_or_else(|error| panic!("the check's step runs: {}: {}", error.code, error.message));
    let refusal = found
        .first()
        .map(|first| rule_stop_uncertain(GAME, &path, &first.reference.file_pointer(), first));
    let named = found
        .iter()
        .map(|stop| {
            (
                stop.reference.file_pointer(),
                stop.reference.task_id.clone(),
                stop.package_id.clone(),
                stop.reference.outcome_key.clone(),
            )
        })
        .collect();
    (named, refusal)
}

// The step finds the first rule's stop on its own `card_unsure` and the second rule's stop while
// its own end is not `card_unsure` (through `not`), not the second rule's trigger on the same key,
// rule by rule; the refusal of the first is the new code naming the file, the pointer, the rule,
// its package and the key.
#[test]
fn k1c_r1_the_checks_step_names_each_stop_on_an_uncertain_key_and_refuses_with_its_code() {
    let first = rule_of(FIRST);
    let second = rule_of(SECOND);
    let (found, refusal) = step_of(&schedule_of(vec![
        rule(FIRST, hourly(), outcome(&first, UNSURE)),
        rule(
            SECOND,
            json!({"kind": "any", "predicates": [hourly(), outcome(&second, UNSURE)]}),
            json!({"kind": "not", "predicate": outcome(&second, UNSURE)}),
        ),
    ]));
    let named = |pointer: &str, rule: &str, package: &str| -> Found {
        (
            pointer.to_owned(),
            rule.to_owned(),
            package.to_owned(),
            UNSURE.to_owned(),
        )
    };
    assert_eq!(
        found,
        [
            named("/rules/0/feedback_stop/outcome_key", &first, FIRST),
            named(
                "/rules/1/feedback_stop/predicate/outcome_key",
                &second,
                SECOND
            ),
        ]
    );

    let error = refusal.expect("a refusal of the first");
    let code = SharedCode::StandardPackRuleStopUncertain.as_str();
    assert_eq!(error.code, code, "{}", error.message);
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
    assert_eq!(outcome["code"], code, "{outcome}");
    let values = &outcome["values"];
    assert_eq!(values["game"], GAME, "{values}");
    assert!(
        values["path"]
            .as_str()
            .is_some_and(|path| Path::new(path).ends_with("schedule.json")),
        "{values}"
    );
    assert_eq!(
        values["json_pointer"], "/rules/0/feedback_stop/outcome_key",
        "{values}"
    );
    assert_eq!(values["task_id"], first, "{values}");
    assert_eq!(values["package_id"], FIRST, "{values}");
    assert_eq!(values["outcome_key"], UNSURE, "{values}");
}

// A trigger may name the uncertain key: the rule that is due on it and stops on `read` is not
// named; nor is a rule that stops on the end of a package that declares no uncertain key.
#[test]
fn k1c_r2_a_trigger_on_the_uncertain_key_and_a_package_without_one_name_nothing() {
    let first = rule_of(FIRST);
    let (found, refusal) = step_of(&schedule_of(vec![
        rule(
            FIRST,
            json!({"kind": "any", "predicates": [hourly(), outcome(&first, UNSURE)]}),
            outcome(&first, READ),
        ),
        rule(PLAIN, hourly(), outcome(&rule_of(PLAIN), READ)),
    ]));
    assert!(found.is_empty(), "{found:?}");
    assert!(refusal.is_none());
}
