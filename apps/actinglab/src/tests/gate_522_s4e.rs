// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4e (contracts/component-interfaces.md, the `package` row 55;
// contracts/resource-verify.md, "The `package` revision"; contracts/resource-declarations.md, "A
// box's display anchor"; the coordinator's rulings of 12-20 on anchored scans, item 7): a candidate
// layout's `display_anchor` is refused by every Runtime before it at its declaration gate
// (`UnknownField` at `/candidate_layouts/<i>/display_anchor`), so a pack whose task file writes it on
// a layout of either kind takes the `package` revision 55, which `standard-pack build`'s revision
// table (`apps/actinglab/src/resource_verify/revision.rs`) counts for it, in a pack of either mode,
// whatever it holds; a pack without it keeps its revision, and the same name on a recognition target
// or in a click keeps its own row (49, 51). This build declares [3, 60]. The zip entries are built in
// memory as the table reads them; every name is made up.

use actingcommand_contract::package_edge_holds;
use serde_json::{Value, json};
use std::collections::BTreeMap;

// Since 0.12.206: a layout's `instance_suppress_iou_milli` takes `package` 60, over this module's
// packs.
#[path = "gate_instance_suppress.rs"]
mod gate_instance_suppress;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.layout.anchored";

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

/// [`PACK`]'s task file of one tap and the members `members`.
fn task(members: Value) -> Entry {
    let mut task = json!({
        "operations": [{"id": "open", "from": "home", "to": "list",
                        "click": {"kind": "point", "x": 1, "y": 0}}]
    });
    for (member, value) in members.as_object().expect("the task's members") {
        task[member] = value.clone();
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

/// A `fixed_slots` layout of one slot, with `anchor` as its `display_anchor` when given.
fn slotted(anchor: Option<Value>) -> Value {
    let mut layout = json!({
        "id": "layout/slots", "page_id": "home", "kind": "fixed_slots",
        "features": [{"name": "open", "value": "passed"}],
        "slots": [{"rect": {"x": 0, "y": 0, "width": 8, "height": 8},
                   "click": {"x": 0, "y": 0, "width": 8, "height": 8},
                   "targets": {"open": "state/open"}}]
    });
    if let Some(anchor) = anchor {
        layout["display_anchor"] = anchor;
    }
    layout
}

/// A `repeated_anchor` layout of rows, with `anchor` as its `display_anchor` when given.
fn rows(anchor: Option<Value>) -> Value {
    let mut layout = json!({
        "id": "layout/rows", "page_id": "home", "kind": "repeated_anchor",
        "anchor": "ui/row", "max_instances": 4, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 40, "height": 12},
        "click": {"x": 0, "y": 0, "width": 20, "height": 6},
        "readable_band": {"x": 0, "y": 0, "width": 96, "height": 40},
        "features": [{"name": "score", "value": "anchor_milli"}]
    });
    if let Some(anchor) = anchor {
        layout["display_anchor"] = anchor;
    }
    layout
}

/// A layout of either kind whose `display_anchor` is a word or `null` needs 55, in a pack of either
/// mode; the same layouts without it stay below the anchors' rows (49, 51 and 55), at what their
/// other members need (a `repeated_anchor` layout's own are past 3). A colour probe's own anchor
/// keeps row 49 and a click's row 51, beside a layout that writes none. This build's range,
/// [3, 60], holds 55, and one that ends at 54, every earlier build's, does not.
#[test]
fn s4e_a_layouts_anchor_needs_revision_55_and_a_pack_without_it_keeps_its_revision() {
    type LayoutOf = fn(Option<Value>) -> Value;
    let kinds: [(&str, LayoutOf); 2] = [("fixed_slots", slotted), ("repeated_anchor", rows)];
    for mode in ["linear_steps", "navigable_route"] {
        for (kind, layout) in kinds {
            for word in [json!("right"), Value::Null] {
                assert_eq!(
                    revision_of(&[
                        control(mode),
                        task(json!({"candidate_layouts": [layout(Some(word.clone()))]}))
                    ]),
                    55,
                    "{mode} {kind}: {word}"
                );
            }
            let plain = revision_of(&[
                control(mode),
                task(json!({"candidate_layouts": [layout(None)]})),
            ]);
            assert!(
                plain < 49,
                "{mode} {kind}: a layout without the member, {plain}"
            );
        }
    }

    let probe = json!({"id": "probe/top",
                       "region": {"mode": "rect",
                                  "rect": {"x": 0, "y": 0, "width": 4, "height": 4}},
                       "expected": [1, 2, 3], "display_anchor": "top"});
    assert_eq!(
        revision_of(&[
            control("navigable_route"),
            task(json!({"candidate_layouts": [rows(None)], "color_probes": [probe]}))
        ]),
        49,
        "a box's own anchor keeps row 49"
    );
    let mut clicked = task(json!({"candidate_layouts": [slotted(None)]}));
    let mut document: Value = serde_json::from_slice(&clicked.1).expect("the task's JSON");
    document["operations"][0]["click"]["display_anchor"] = json!("left");
    clicked.1 = serde_json::to_vec(&document).expect("the task's JSON");
    assert_eq!(
        revision_of(&[control("navigable_route"), clicked]),
        51,
        "a click's own anchor keeps row 51"
    );

    let own = own_package_range();
    assert_eq!(own, [3, 60]);
    assert!(package_edge_holds(own, [55, 55]));
    assert!(!package_edge_holds([3, 54], [55, 55]));
}
