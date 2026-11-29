// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S2 (0.12.107; register §1.570; contracts/component-interfaces.md, the `package`
// row 34; contracts/resource-verify.md, "The `package` revision"; contracts/linear-steps.md, "What
// a round reads"): a loop's `reads` in a `linear_steps` pack is refused by a Runtime of 0.12.106 at
// its declaration gate (`UnknownField` at `/loop/reads`), so such a pack takes the `package`
// revision 34, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it and for nothing else; a loop
// without it keeps row 33's revision. The zip entries are built in memory as the table reads them;
// every name is made up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.loop.reads";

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

/// [`PACK`]'s task file, its two operations and its loop, with `reads` as the loop's when it is
/// given, and `beside` as a member of the task file itself named `reads` when it is given.
fn task(reads: Option<Value>, beside: Option<Value>) -> Entry {
    let mut declared = json!({"first": "pick", "last": "ok", "rounds": {"at_most": 3},
                              "round_ms": 1000});
    if let Some(reads) = reads {
        declared["reads"] = reads;
    }
    let mut task = json!({"operations": [
        {"id": "pick", "from": "list", "to": "detail",
         "select": {"layout_id": "layout/cards", "policy": {"path": "policies/select.json"}}},
        {"id": "ok", "from": "detail", "to": "list", "click": {"kind": "point", "x": 1, "y": 0}}
    ], "loop": declared});
    if let Some(beside) = beside {
        task["reads"] = beside;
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

// The row of revision 34: a loop's `reads` in a pack whose control names `linear_steps` needs 34,
// whatever it holds but `null` (the marks a round reads, a malformed value the gate refuses); fix
// round 1 (the coordinator's ruling 1): `reads: null` reads as no `reads`, so that loop keeps row
// 33's 33, as the same loop without it does; a member `reads` of the task file itself is no loop's
// and needs nothing beyond the loop's 33; and the loop with its `reads` in a `navigable_route` pack
// (refused by this build, `loop requires linear_steps`) needs nothing.
#[test]
fn s2_a_loops_reads_in_a_linear_steps_pack_needs_revision_34_and_nothing_else_does() {
    let linear = control("linear_steps");
    let reads = json!(["balance"]);
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(reads.clone()), None)]),
        34
    );
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(json!("balance")), None)]),
        34,
        "whatever the member holds but null"
    );
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(Value::Null), None)]),
        33,
        "reads: null is no reads"
    );
    assert_eq!(
        revision_of(&[linear.clone(), task(None, None)]),
        33,
        "a loop without reads"
    );
    assert_eq!(
        revision_of(&[linear, task(None, Some(reads.clone()))]),
        33,
        "a member of the task file itself"
    );
    assert_eq!(
        revision_of(&[control("navigable_route"), task(Some(reads), None)]),
        3,
        "the member in a page-graph pack"
    );
}
