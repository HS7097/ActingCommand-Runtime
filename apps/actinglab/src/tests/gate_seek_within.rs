// SPDX-License-Identifier: AGPL-3.0-only

// The drag within a sought page (contracts/component-interfaces.md, the `package` row 42;
// contracts/resource-verify.md, "The `package` revision"; contracts/selection-graph.md, "A scan
// that seeks its page", "The drag within the sought page"): a seek that writes `within_page` is
// refused by every Runtime before this slice at its kernel's reader of `seek`, which denies unknown
// members, so such a pack takes the `package` revision 42, which `standard-pack build`'s revision
// table (`apps/actinglab/src/resource_verify/revision.rs`) counts for it, in a pack of either mode,
// and for nothing else; the same seek without it keeps 37. The zip entries are built in memory as
// the table reads them; every name is made up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.seek.within";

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

/// [`PACK`]'s task file: one select step whose scan, with an end, pages by `page_order`.
fn task(page_order: Value) -> Entry {
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &json!({"operations": [{
            "id": "pick", "from": "map", "to": "detail",
            "select": {"layout_id": "layout/stages", "policy": {"path": "policies/select.json"},
                       "scan": {"advance": {"kind": "rect", "page_order": page_order},
                                "end": {"check": "check/list_end"}}}
        }]}),
    )
}

/// A `page_order` of two pages that seeks its page by `seek`.
fn seeking(seek: Value) -> Value {
    json!({"checks": ["check/page_0", "check/page_1"], "page_step_px": 48, "seek": seek})
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// The row of revision 42: `within_page` under a scan's `seek` needs 42 in a pack of either mode,
// whatever it holds (`null` too: every Runtime before it refuses the name); the same seek without
// it keeps 37; the same name beside `seek`, in `page_order`, is no seek's and needs nothing of its
// own (the seek beside it, 37).
#[test]
fn within_a_seek_that_drags_within_its_page_needs_revision_42_and_nothing_else_does() {
    let seek = json!({"variable": "stage", "members": [["stage_a"], ["stage_b"]]});
    let mut within = seek.clone();
    within["within_page"] = json!({"kind": "drag"});
    let mut null = seek.clone();
    null["within_page"] = Value::Null;
    for mode in ["linear_steps", "navigable_route"] {
        assert_eq!(
            revision_of(&[control(mode), task(seeking(within.clone()))]),
            42,
            "{mode}"
        );
        assert_eq!(
            revision_of(&[control(mode), task(seeking(null.clone()))]),
            42,
            "{mode}: whatever the member holds"
        );
        assert_eq!(
            revision_of(&[control(mode), task(seeking(seek.clone()))]),
            37,
            "{mode}: without the member"
        );
    }
    let mut beside = seeking(seek);
    beside["within_page"] = json!({"kind": "drag"});
    assert_eq!(
        revision_of(&[control("navigable_route"), task(beside)]),
        37,
        "the member beside seek"
    );
}
