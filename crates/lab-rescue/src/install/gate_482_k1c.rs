// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-C (0.12.112; contracts/install-cli.md, "The Lab's rescue module", `place`;
// contracts/standard-pack-schedule.md, "A stop on an uncertain end"): after the comparison with
// the keys a rule's pack declares, the plan of `place` holds every rule's `feedback_stop` of the
// zip's `schedule.json`, under `not` or not, to the keys the pack's mappings declare
// `"uncertain": true`, by the policy crate's comparison of the stops: the first that names one of
// a rule's outcome refuses the placement in the plan, `pack_invalid` caused by
// `standard_pack_rule_stop_uncertain`, before anything is held or written. A `trigger` may name
// the key, and a pack that declares no uncertain key is planned as before.
// - `k1c_l1_a_rule_stopping_on_an_uncertain_key_refuses_the_plan_and_place_writes_nothing`;
// - `k1c_l2_a_stop_under_not_is_refused_alike_and_a_trigger_or_a_certain_key_is_planned`.
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock, the bundles
// `gate_503_spc1`'s with the pack's entry task declaring the second key: no device, no sleep;
// every root is a temporary folder with neutral files.

use super::fixture::FakeHost;
use super::gate_503_spc1::{
    ENTRY, GAME, PACK, RULE, journal_count, place, prepared, values_of, write_bundle_of,
};
use actingcommand_contract::codes::SharedCode;
use serde_json::{Value, json};
use std::fs;
use tempfile::TempDir;

/// The pack's two ends: the one `gate_503_spc1`'s pack declares, and a second, uncertain or not.
const DECLARED: &str = "completed";
const UNSURE: &str = "card_unsure";

/// The pack's two files (`gate_503_spc1`'s): its `control.json`, naming its entry task, and that
/// task's document, whose mappings declare [`DECLARED`] on `page_b` and [`UNSURE`] on `page_c`,
/// the second `"uncertain": true` where `uncertain`.
fn pack_files(uncertain: bool) -> Vec<(String, Vec<u8>)> {
    let control = serde_json::to_vec(&json!({"entry_task_id": ENTRY})).expect("JSON");
    let mut unsure = json!({"outcome_key": UNSURE, "effect": "no_designated_effect",
                            "terminal_pages": ["page_c"]});
    if uncertain {
        unsure["uncertain"] = json!(true);
    }
    let task = serde_json::to_vec(&json!({
        "task_id": ENTRY,
        "scheduling_outcome": {"mappings": [
            {"outcome_key": DECLARED, "effect": "no_designated_effect",
             "terminal_pages": ["page_b"]},
            unsure
        ]}
    }))
    .expect("JSON");
    vec![
        (format!("packs/{PACK}/control.json"), control),
        (
            format!("packs/{PACK}/resources/operations/{ENTRY}/task.json"),
            task,
        ),
    ]
}

/// An outcome predicate on [`RULE`]'s own end `key`.
fn own_end(key: &str) -> Value {
    json!({
        "kind": "outcome", "task_id": RULE, "outcome_key": key,
        "comparison": "eq", "value": {"type": "boolean", "value": true}
    })
}

/// The bundle's `schedule.json`: [`RULE`] due on `trigger`, stopping on `feedback_stop`.
fn schedule(trigger: Value, feedback_stop: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [{
            "id": RULE,
            "package_id": PACK,
            "trigger": trigger,
            "feedback_stop": feedback_stop
        }]
    }))
    .expect("JSON")
}

fn hourly() -> Value {
    json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"},
                     "every_ms": 3600000, "anchor_ms": 0}
    })
}

/// What [`placed`] answers: the line and the exit code, with the host, the root, the game root and
/// the root's journals before the call.
struct Placed {
    line: Value,
    exit: u8,
    host: FakeHost,
    root: std::path::PathBuf,
    game_root: std::path::PathBuf,
    journals_before: usize,
    _temp: TempDir,
}

/// The answer of `place --plan` (or of `place` where not `plan_only`) to a bundle of the pack (its
/// second key uncertain where `uncertain`) and `schedule`, on a prepared root of a new fake host.
fn placed(uncertain: bool, schedule: &[u8], plan_only: bool) -> Placed {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, game_root) = prepared(temp.path(), &host);
    let journals_before = journal_count(&root);
    let zip = temp.path().join("neutral-k1c.zip");
    write_bundle_of(&zip, schedule, pack_files(uncertain));
    let (line, exit) = place(&host, &root, &zip, plan_only);
    Placed {
        line,
        exit,
        host,
        root,
        game_root,
        journals_before,
        _temp: temp,
    }
}

/// `placed`'s answer, which must be the refusal `pack_invalid` caused by the new code at
/// `pointer`, naming the game, the zip's `schedule.json`, the rule, its pack and the key, with no
/// pause, no journal and nothing in the game root.
fn assert_refused_in_the_plan(placed: &Placed, pointer: &str) {
    let code = SharedCode::StandardPackRuleStopUncertain.as_str();
    let line = &placed.line;
    assert_eq!(placed.exit, 1, "{line}");
    assert_eq!(line["outcome"]["code"], "install_command_refused", "{line}");
    assert_eq!(
        line["outcome"]["values"]["install_refusal"], "pack_invalid",
        "{line}"
    );
    let cause = values_of(line, code).unwrap_or_else(|| panic!("no {code} in {line}"));
    assert_eq!(cause["game"], GAME, "{cause}");
    assert!(
        cause["path"]
            .as_str()
            .is_some_and(|path| std::path::Path::new(path).ends_with("schedule.json")),
        "{cause}"
    );
    assert_eq!(cause["json_pointer"], pointer, "{cause}");
    assert_eq!(cause["task_id"], RULE, "{cause}");
    assert_eq!(cause["package_id"], PACK, "{cause}");
    assert_eq!(cause["outcome_key"], UNSURE, "{cause}");
    assert!(
        placed
            .host
            .runtime
            .calls
            .borrow()
            .iter()
            .all(|call| !call.starts_with("pause ")),
        "{:?}",
        placed.host.runtime.calls.borrow()
    );
    assert_eq!(
        journal_count(&placed.root),
        placed.journals_before,
        "no journal"
    );
    assert!(
        fs::read_dir(&placed.game_root)
            .expect("the game root")
            .next()
            .is_none(),
        "the game root holds nothing"
    );
}

#[test]
fn k1c_l1_a_rule_stopping_on_an_uncertain_key_refuses_the_plan_and_place_writes_nothing() {
    let stop = schedule(hourly(), own_end(UNSURE));
    for plan_only in [true, false] {
        assert_refused_in_the_plan(
            &placed(true, &stop, plan_only),
            "/rules/0/feedback_stop/outcome_key",
        );
    }
}

#[test]
fn k1c_l2_a_stop_under_not_is_refused_alike_and_a_trigger_or_a_certain_key_is_planned() {
    let under_not = schedule(
        hourly(),
        json!({"kind": "not", "predicate": own_end(UNSURE)}),
    );
    assert_refused_in_the_plan(
        &placed(true, &under_not, true),
        "/rules/0/feedback_stop/predicate/outcome_key",
    );

    let code = SharedCode::StandardPackRuleStopUncertain.as_str();
    for (case, uncertain, bytes) in [
        (
            "a trigger on the uncertain key",
            true,
            schedule(
                json!({"kind": "any", "predicates": [hourly(), own_end(UNSURE)]}),
                own_end(DECLARED),
            ),
        ),
        (
            "a stop on a key the pack does not declare uncertain",
            false,
            schedule(hourly(), own_end(UNSURE)),
        ),
    ] {
        let planned = placed(uncertain, &bytes, true);
        assert_eq!(planned.exit, 0, "{case}: {}", planned.line);
        assert!(
            values_of(&planned.line, code).is_none(),
            "{case}: {}",
            planned.line
        );
        let items = planned.line["plan"]["items"]
            .as_array()
            .unwrap_or_else(|| panic!("{case}: the plan's items: {}", planned.line))
            .iter()
            .map(|item| {
                format!(
                    "{} {} {}",
                    item["item"].as_str().unwrap_or_default(),
                    item["kind"].as_str().unwrap_or_default(),
                    item["state"].as_str().unwrap_or_default()
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            items,
            [
                "neutral.pack pack new",
                "bundle.json root new",
                "schedule.json root new"
            ],
            "{case}: {}",
            planned.line
        );
    }
}
