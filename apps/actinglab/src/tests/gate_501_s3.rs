// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 S3 (contracts/component-interfaces.md, the `package` row 47;
// contracts/resource-verify.md, "The `package` revision"; contracts/linear-steps.md, "External
// steps"): an operation's `external` in a `linear_steps` pack is refused by every Runtime before it
// at its declaration gate (`UnknownField` at `/operations/<i>/external`), so such a pack takes the
// `package` revision 47, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it and for no other; this build
// declares [3, 53] (an OCR region between two templates raised it from [3, 47], Workflow #522 S4b
// to [3, 49], Workflow #463 SELECT-STAY to [3, 50], Workflow #522 S4d to [3, 51], a drag's pause
// written as a range to [3, 52]). The zip entries are built in memory as the table reads them;
// every name is made up.

use actingcommand_contract::package_edge_holds;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.external";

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

/// [`PACK`]'s task file, its two operations, the second an external step holding `external` when
/// it is given.
fn task(external: Option<Value>) -> Entry {
    let mut run = json!({"id": "run", "from": "list", "to": "done"});
    match external {
        Some(declared) => run["external"] = declared,
        None => run["click"] = json!({"kind": "point", "x": 1, "y": 0}),
    }
    let task = json!({"operations": [
        {"id": "open", "from": "home", "to": "list", "click": {"kind": "point", "x": 1, "y": 0}},
        run
    ]});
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

// An operation's `external` in a pack whose control names `linear_steps` needs 47, whatever it
// holds (a declared step, `null`); the same task without it stays at 3, and the same member in a
// `navigable_route` pack (refused by every build, `external requires linear_steps` in this one)
// needs nothing either. This build's range, [3, 53], holds it, and one that ends at 46, every
// earlier build's, does not.
#[test]
fn s3_an_external_step_of_a_linear_steps_pack_needs_revision_47_and_nothing_else_does() {
    let linear = control("linear_steps");
    let declared = json!({"runner": "stage_runner", "args": ["{work_dir}"], "max_ms": 30_000});
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(declared.clone()))]),
        47
    );
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(Value::Null))]),
        47,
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
    assert_eq!(own, [3, 53]);
    assert!(package_edge_holds(own, [47, 47]));
    assert!(!package_edge_holds([3, 46], [47, 47]));
}
