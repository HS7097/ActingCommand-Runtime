// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-S1 (0.12.111; contracts/component-interfaces.md, the `package` row 38;
// contracts/resource-verify.md, "The `package` revision"; contracts/selection-graph.md, "Passing over
// a name out of the dictionary"): a select step that writes `others` is refused by every Runtime
// before this slice at its declaration gate, whose `select` object denies unknown members, so such
// a pack takes the `package` revision 38, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it, in a pack of either mode, and
// for nothing else; the same `select` without it keeps its revision, and a list reading's `others`
// keeps row 27's. The zip entries are built in memory as the table reads them; every name is made
// up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.pass_over.cards";

/// A zip entry: its name and its bytes.
type Entry = (String, Vec<u8>);

/// The entry `name` holding `value`.
fn entry(name: String, value: &Value) -> Entry {
    (name, serde_json::to_vec(value).expect("entry JSON"))
}

/// [`PACK`]'s `control.json`, naming the execution mode `mode`.
fn control(mode: &str) -> Entry {
    entry(
        format!("packs/{PACK}/control.json"),
        &json!({"execution_mode": mode}),
    )
}

/// [`PACK`]'s task file: one operation holding `operation`'s members beside its id and pages.
fn task(operation: Value) -> Entry {
    let mut declared = json!({"id": "pick", "from": "list", "to": "detail"});
    for (name, member) in operation.as_object().into_iter().flatten() {
        declared[name] = member.clone();
    }
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &json!({"operations": [declared]}),
    )
}

/// A select over the cards, with `others` holding `others` where it is given.
fn select(others: Option<Value>) -> Value {
    let mut declared =
        json!({"layout_id": "layout/cards", "policy": {"path": "policies/cards.json"}});
    if let Some(others) = others {
        declared["others"] = others;
    }
    json!({"select": declared})
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// The row of revision 38: `others` under a select step's `select` needs 38 in a pack of either
// mode, whatever it holds (`null` too: every Runtime before it refuses the name); the same `select`
// without it keeps what the pack needs otherwise (13 for a select step of a `linear_steps` pack, 3
// in a page graph); a list reading's `others` stays row 27's.
#[test]
fn k1s_a_select_step_that_writes_others_needs_revision_38_and_nothing_else_does() {
    for (mode, without) in [("linear_steps", 13), ("navigable_route", 3)] {
        assert_eq!(
            revision_of(&[control(mode), task(select(Some(json!("pass_over"))))]),
            38,
            "{mode}"
        );
        assert_eq!(
            revision_of(&[control(mode), task(select(Some(Value::Null)))]),
            38,
            "{mode}: whatever the member holds"
        );
        assert_eq!(
            revision_of(&[control(mode), task(select(None))]),
            without,
            "{mode}: without the member"
        );
    }
    let list_reading = json!({"read_list": {"layout_id": "layout/cards", "others": "pass_over"}});
    assert_eq!(
        revision_of(&[control("navigable_route"), task(list_reading)]),
        27,
        "a list reading's member"
    );
}

/// Workflow #482 K1-S2: [`PACK`]'s task file, one select step passing over whose `on_empty` holds
/// `on_empty`, beside the scheduling outcome `scheduling`.
fn second_key_task(on_empty: Value, scheduling: Value) -> Entry {
    let mut declared = select(Some(json!("pass_over")));
    declared["select"]["on_empty"] = on_empty;
    declared["id"] = json!("pick");
    declared["from"] = json!("list");
    declared["to"] = json!("detail");
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &json!({"operations": [declared], "scheduling_outcome": scheduling}),
    )
}

// Workflow #482 K1-S2 (0.12.112; contracts/component-interfaces.md, the `package` row 39;
// contracts/resource-verify.md, "The `package` revision"; contracts/selection-graph.md, "A second
// key for a passed-over end"): `passed_over_key` under a select step's `on_empty` and `uncertain`
// under a mapping each need 39 in a pack of either mode, whatever they hold (`null` and `false`
// too: every Runtime before it refuses the names at its declaration gate); the same step and
// mappings without them keep revision 38's count (the step's `others`), so a pack of revision 38
// is counted as before.
#[test]
fn k1s2_a_second_key_or_an_uncertain_mapping_needs_revision_39_and_nothing_else_does() {
    let mappings = |uncertain: Option<Value>| {
        let mut unsure = json!({"outcome_key": "card_unsure", "effect": "no_designated_effect",
                                "terminal_pages": ["list"]});
        if let Some(held) = uncertain {
            unsure["uncertain"] = held;
        }
        json!({"mappings": [
            {"outcome_key": "card_absent", "effect": "no_designated_effect",
             "terminal_pages": ["detail"]},
            unsure
        ]})
    };
    let plain = json!({"outcome_key": "card_absent"});
    let second = |held: Value| json!({"outcome_key": "card_absent", "passed_over_key": held});
    for mode in ["linear_steps", "navigable_route"] {
        for (case, on_empty, scheduling) in [
            (
                "both",
                second(json!("card_unsure")),
                mappings(Some(json!(true))),
            ),
            (
                "the second key",
                second(json!("card_unsure")),
                mappings(None),
            ),
            ("a null second key", second(Value::Null), mappings(None)),
            (
                "an uncertain mapping",
                plain.clone(),
                mappings(Some(json!(true))),
            ),
            (
                "uncertain false",
                plain.clone(),
                mappings(Some(json!(false))),
            ),
        ] {
            assert_eq!(
                revision_of(&[control(mode), second_key_task(on_empty, scheduling)]),
                39,
                "{mode}: {case}"
            );
        }
        assert_eq!(
            revision_of(&[
                control(mode),
                second_key_task(plain.clone(), mappings(None))
            ]),
            38,
            "{mode}: revision 38's step and mappings"
        );
    }
}
