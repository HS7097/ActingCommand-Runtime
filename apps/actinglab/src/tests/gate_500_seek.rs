// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #500 SEEK (0.12.110; contracts/component-interfaces.md, the `package` row 37;
// contracts/resource-verify.md, "The `package` revision"; contracts/selection-graph.md, "A scan
// that seeks its page"): a select step's scan whose `page_order` writes `seek` is refused by every
// Runtime before this slice at its kernel's reader of `page_order`, which denies unknown members,
// so such a pack takes the `package` revision 37, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it, in a pack of either mode, and
// for nothing else; the same `page_order` without it keeps its revision. The zip entries are built
// in memory as the table reads them; every name is made up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.seek.page";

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

/// [`PACK`]'s task file: one select step whose scan, with an end, pages by `page_order`, and
/// `beside` as a member `seek` of the task file itself where it is given.
fn task(page_order: Value, beside: Option<Value>) -> Entry {
    let mut document = json!({"operations": [{
        "id": "pick", "from": "map", "to": "detail",
        "select": {"layout_id": "layout/stages", "policy": {"path": "policies/select.json"},
                   "scan": {"advance": {"kind": "rect", "page_order": page_order},
                            "end": {"check": "check/list_end"}}}
    }]});
    if let Some(beside) = beside {
        document["seek"] = beside;
    }
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &document,
    )
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// The row of revision 37: `seek` under a scan's `page_order` needs 37 in a pack of either mode,
// whatever it holds (`null` too: every Runtime before it refuses the name); the same `page_order`
// without it keeps what the pack needs otherwise (13 for a select step of a `linear_steps` pack, 3
// in a page graph); a member `seek` of the task file itself is no scan's and needs nothing.
#[test]
fn seek_a_scan_that_seeks_its_page_needs_revision_37_and_nothing_else_does() {
    let order = json!({"checks": ["check/page_0", "check/page_1"], "page_step_px": 48});
    let mut seeking = order.clone();
    seeking["seek"] = json!({"variable": "stage", "members": [["stage-a"], ["stage-b"]]});
    let mut null = order.clone();
    null["seek"] = Value::Null;
    for (mode, without) in [("linear_steps", 13), ("navigable_route", 3)] {
        assert_eq!(
            revision_of(&[control(mode), task(seeking.clone(), None)]),
            37,
            "{mode}"
        );
        assert_eq!(
            revision_of(&[control(mode), task(null.clone(), None)]),
            37,
            "{mode}: whatever the member holds"
        );
        assert_eq!(
            revision_of(&[control(mode), task(order.clone(), None)]),
            without,
            "{mode}: without the member"
        );
    }
    assert_eq!(
        revision_of(&[
            control("navigable_route"),
            task(order, Some(json!({"variable": "stage"})))
        ]),
        3,
        "a member of the task file itself"
    );
}
