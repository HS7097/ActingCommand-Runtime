// SPDX-License-Identifier: AGPL-3.0-only

// LINEAR-AGAIN (contracts/component-interfaces.md, the `package` row 45; contracts/resource-verify.md,
// "The `package` revision"; contracts/linear-steps.md, "Going again"): a task's `again` in a
// `linear_steps` pack is refused by every Runtime before it at its declaration gate (`UnknownField`
// at `/again`), so such a pack takes the `package` revision 45, which `standard-pack build`'s
// revision table (`apps/actinglab/src/resource_verify/revision.rs`) counts for it and for no other;
// this build declares [3, 52] since a drag's pause written as a range. The zip entries are built
// in memory as the table reads them; every name is made up.

use actingcommand_contract::package_edge_holds;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.again";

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

/// [`PACK`]'s task file, its two operations, with `again` as its member when it is given.
fn task(again: Option<Value>) -> Entry {
    let mut task = json!({"operations": [
        {"id": "start", "from": "list", "to": "detail", "click": {"kind": "point", "x": 1, "y": 0}},
        {"id": "go", "from": "detail", "to": "done", "click": {"kind": "point", "x": 1, "y": 0}}
    ]});
    if let Some(declared) = again {
        task["again"] = declared;
    }
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &task,
    )
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// Ruling test 9: a task's `again` in a pack whose control names `linear_steps` needs 45, whatever it
// holds (a declared block, `null`); the same task without it stays at 3, and the same member in a
// `navigable_route` pack (refused by every build, `again requires linear_steps` in this one) needs
// nothing either. This build's range, [3, 52] (READ-LOUD raised it from [3, 45], Workflow #501 S3
// to [3, 47], an OCR region between two templates to [3, 48], Workflow #522 S4b to [3, 49],
// Workflow #463 SELECT-STAY to [3, 50], Workflow #522 S4d to [3, 51], a drag's pause written as a
// range to [3, 52]), holds it, and one that ends at 44 does not.
#[test]
fn again_a_block_of_a_linear_steps_pack_needs_revision_45_and_nothing_else_does() {
    let linear = control("linear_steps");
    let declared = json!({"first": "start", "last": "go", "at_most": 3, "settle_ms": 2000});
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(declared.clone()))]),
        45
    );
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(Value::Null))]),
        45,
        "whatever the member holds"
    );
    assert_eq!(
        revision_of(&[linear, task(None)]),
        3,
        "a task without the member"
    );
    assert_eq!(
        revision_of(&[control("navigable_route"), task(Some(declared))]),
        3,
        "the member in a page-graph pack"
    );
    let own = own_package_range();
    assert_eq!(own, [3, 54]);
    assert!(package_edge_holds(own, [45, 45]));
    assert!(!package_edge_holds([3, 44], [45, 45]));
}
