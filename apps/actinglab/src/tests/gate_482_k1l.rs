// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-L and 6b (0.12.112; contracts/component-interfaces.md, the `package` row 39;
// contracts/resource-verify.md, "The `package` revision"; contracts/resource-readings.md, "How many
// were passed over" and "A list that must be read whole"): a list reading that writes
// `passed_over_fact_key` or `on_unresolved` is refused by every Runtime before this slice at its
// declaration gate, whose `read_list` object denies unknown members, so such a pack takes the
// `package` revision 39, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it, in a pack of either mode, and
// for nothing else; the same `read_list` without them keeps its revision (27 with `others`). The
// zip entries are built in memory as the table reads them; every name is made up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.pass_over.list";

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
    let mut declared = json!({"id": "read_members", "from": "list", "to": "list"});
    for (name, member) in operation.as_object().into_iter().flatten() {
        declared[name] = member.clone();
    }
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &json!({"operations": [declared]}),
    )
}

/// A list reading that passes over, holding `member` with `value` where it is given.
fn read_list(member: Option<(&str, Value)>) -> Value {
    let mut declared = json!({"layout_id": "layout/cards", "others": "pass_over"});
    if let Some((name, value)) = member {
        declared[name] = value;
    }
    json!({"read_list": declared})
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// The rows of revision 39: `passed_over_fact_key` and `on_unresolved` under a list reading's
// `read_list` need 39 in a pack of either mode, whatever they hold (`null` too: every Runtime before
// it refuses the name); the same `read_list` without them keeps what the pack needs otherwise (27,
// its `others`); either name under a select step's `select` counts nothing here.
#[test]
fn k1l_a_list_reading_that_writes_either_member_needs_revision_39_and_nothing_else_does() {
    for mode in ["linear_steps", "navigable_route"] {
        for (name, value) in [
            (
                "passed_over_fact_key",
                json!("inventory.example_passed_over"),
            ),
            ("passed_over_fact_key", Value::Null),
            ("on_unresolved", json!("fail")),
            ("on_unresolved", Value::Null),
        ] {
            assert_eq!(
                revision_of(&[control(mode), task(read_list(Some((name, value.clone()))))]),
                39,
                "{mode}: {name} {value}"
            );
        }
        assert_eq!(
            revision_of(&[control(mode), task(read_list(None))]),
            27,
            "{mode}: without the members"
        );
    }
    let select = json!({"select": {"layout_id": "layout/cards",
                                   "on_unresolved": "fail"}});
    assert_eq!(
        revision_of(&[control("navigable_route"), task(select)]),
        3,
        "a select step's member of the same name"
    );
}
