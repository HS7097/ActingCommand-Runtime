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
