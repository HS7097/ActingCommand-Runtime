// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S1 (0.12.106; register §1.564; contracts/component-interfaces.md, the `package`
// row 33; contracts/resource-verify.md, "The `package` revision"; contracts/linear-steps.md, "A
// bounded loop"): a task's `loop` in a `linear_steps` pack is refused by every Runtime before
// 0.12.106 at its declaration gate (`UnknownField` at `/loop`), so such a pack takes the `package`
// revision 33, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it and for no other. The zip
// entries are built in memory as the table reads them; every name is made up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.loop";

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

/// [`PACK`]'s task file, its two operations, with `linear_loop` as its `loop` when it is given.
fn task(linear_loop: Option<Value>) -> Entry {
    let mut task = json!({"operations": [
        {"id": "buy", "from": "list", "to": "detail", "click": {"kind": "point", "x": 1, "y": 0}},
        {"id": "ok", "from": "detail", "to": "list", "click": {"kind": "point", "x": 1, "y": 0}}
    ]});
    if let Some(declared) = linear_loop {
        task["loop"] = declared;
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

// The row of revision 33: a task's `loop` in a pack whose control names `linear_steps` needs 33,
// whatever it holds (a declared loop, `null`); the same task without it stays at 3, and the same
// member in a `navigable_route` pack (refused by every build, `loop requires linear_steps` in this
// one) needs nothing either.
#[test]
fn s1_a_loop_of_a_linear_steps_pack_needs_revision_33_and_nothing_else_does() {
    let linear = control("linear_steps");
    let declared = json!({"first": "buy", "last": "ok", "rounds": {"at_most": 3},
                          "round_ms": 1000, "continue": {"present": "mark/can_buy"}});
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(declared.clone()))]),
        33
    );
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(Value::Null))]),
        33,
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
}
