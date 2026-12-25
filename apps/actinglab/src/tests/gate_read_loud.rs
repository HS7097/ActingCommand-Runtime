// SPDX-License-Identifier: AGPL-3.0-only

// READ-LOUD (contracts/component-interfaces.md, the `package` row 46; contracts/resource-verify.md,
// "The `package` revision"; contracts/resource-readings.md, "A list that must be read whole"; the
// coordinator's test T5): a list reading's `on_unresolved` holding the word `warn` is refused by
// every Runtime before it at its declaration gate (`InvalidValue`: it took `fail` alone), and a
// field list's `on_unresolved` there too, whatever it holds (`UnknownField`), so such a pack takes
// the `package` revision 46, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it, in a pack of either mode, and
// for nothing else; `fail` keeps row 39's revision. This build declares [3, 53] since a drag's
// pause written as a range. The zip entries are built in memory as the table reads them; every
// name is made up.

use actingcommand_contract::package_edge_holds;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.read_loud";

/// This build's own declaration of its interface ranges.
const OWN_DECLARATION: &str =
    include_str!("../../../../distribution/windows/component-interfaces.json");

/// This build's own `package` range.
fn own_package_range() -> [u64; 2] {
    let declared: Value =
        serde_json::from_str(OWN_DECLARATION).expect("the build's declaration is JSON");
    match declared["speaks"]["package"].as_array().map(Vec::as_slice) {
        Some([min, max]) => [
            min.as_u64().expect("a minimum"),
            max.as_u64().expect("a maximum"),
        ],
        other => panic!("the build's package range: {other:?}"),
    }
}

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

/// [`PACK`]'s task file holding `task`'s members.
fn task(task: &Value) -> Entry {
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        task,
    )
}

/// A task whose one operation reads a list, its `on_unresolved` holding `word` when one is given.
fn read_list(word: Option<Value>) -> Value {
    let mut read =
        json!({"layout_id": "layout/cards", "fact_key": "inventory.list.example_kind_a"});
    if let Some(word) = word {
        read["on_unresolved"] = word;
    }
    json!({"operations": [{"id": "read_members", "from": "list", "to": "list", "read_list": read}]})
}

/// A task whose one field list holds `on_unresolved` with `word` when one is given.
fn field_list(word: Option<Value>) -> Value {
    let mut list = json!({"id": "list_a", "fact_key": "inventory.list.example_kind_b"});
    if let Some(word) = word {
        list["on_unresolved"] = word;
    }
    json!({"field_lists": [list]})
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// Test T5: in a pack of either mode, a list reading's `on_unresolved: warn` needs 46, where `fail`
// and `null` keep row 39's revision; a field list's `on_unresolved` needs 46 whatever it holds
// (`warn`, `fail`, `null`: every Runtime before it refuses the name), where the same field list
// without it keeps row 11's revision; the word `warn` under a select step's member of the same
// name counts nothing here. This build's range, [3, 53] (Workflow #501 S3 raised it from [3, 46],
// an OCR region between two templates to [3, 48], Workflow #522 S4b to [3, 49], Workflow #463
// SELECT-STAY to [3, 50], Workflow #522 S4d to [3, 51], a drag's pause written as a range to
// [3, 52]), holds 46, and one that ends at 45 does not.
#[test]
fn read_loud_a_list_that_only_warns_and_a_field_lists_member_need_revision_46() {
    for mode in ["linear_steps", "navigable_route"] {
        assert_eq!(
            revision_of(&[control(mode), task(&read_list(Some(json!("warn"))))]),
            46,
            "{mode}: read_list warn"
        );
        for word in [json!("fail"), Value::Null] {
            assert_eq!(
                revision_of(&[control(mode), task(&read_list(Some(word.clone())))]),
                39,
                "{mode}: read_list {word}"
            );
        }
        for word in [json!("warn"), json!("fail"), Value::Null] {
            assert_eq!(
                revision_of(&[control(mode), task(&field_list(Some(word.clone())))]),
                46,
                "{mode}: field list {word}"
            );
        }
        assert_eq!(
            revision_of(&[control(mode), task(&field_list(None))]),
            11,
            "{mode}: a field list without the member"
        );
    }
    let select = json!({"operations": [{"id": "pick", "select": {"layout_id": "layout/cards",
                                                                 "on_unresolved": "warn"}}]});
    assert_eq!(
        revision_of(&[control("navigable_route"), task(&select)]),
        3,
        "a select step's member of the same name"
    );
    let own = own_package_range();
    assert_eq!(own, [3, 57]);
    assert!(package_edge_holds(own, [46, 46]));
    assert!(!package_edge_holds([3, 45], [46, 46]));
}
