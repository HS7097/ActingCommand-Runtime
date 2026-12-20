// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4b (contracts/component-interfaces.md, the `package` row 49;
// contracts/resource-verify.md, "The `package` revision"; contracts/resource-declarations.md, "A
// box's display anchor"): a recognition target's `display_anchor`, or its colour check's, is
// refused by every Runtime before it at its declaration gate (`UnknownField` at the member), so a
// pack whose task file writes it takes the `package` revision 49, which `standard-pack build`'s
// revision table (`apps/actinglab/src/resource_verify/revision.rs`) counts for it, in a pack of
// either mode, whatever it holds; a task file without it keeps its revision. This build declares
// [3, 53] (Workflow #463 SELECT-STAY raised it from [3, 49] to [3, 50], Workflow #522 S4d to
// [3, 51], a drag's pause written as a range to [3, 52]). The zip entries are built in memory as
// the table reads them; every name is made up.

use actingcommand_contract::package_edge_holds;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.anchored";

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

/// [`PACK`]'s task file with the recognition members `members`.
fn task(members: Value) -> Entry {
    let mut task = json!({
        "operations": [
            {"id": "open", "from": "home", "to": "list", "click": {"kind": "point", "x": 1, "y": 0}}
        ]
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

fn rect() -> Value {
    json!({"mode": "rect", "rect": {"x": 0, "y": 0, "width": 40, "height": 14}})
}

// A display anchor needs 49 wherever a task file writes it, on a target of each family or on a
// colour check alone, whatever it holds (a word, `null`), in a pack of either mode; the same
// targets without it stay at 3. This build's range, [3, 53], holds it, and one that ends at 48,
// every earlier build's, does not.
#[test]
fn s4b_a_display_anchor_needs_revision_49_and_a_task_without_it_keeps_its_revision() {
    let probe = |anchor: Option<Value>| {
        let mut probe = json!({"id": "probe/top", "region": rect(), "expected": [1, 2, 3]});
        if let Some(anchor) = anchor {
            probe["display_anchor"] = anchor;
        }
        json!({"color_probes": [probe]})
    };
    for mode in ["linear_steps", "navigable_route"] {
        for word in [json!("top"), Value::Null] {
            assert_eq!(
                revision_of(&[control(mode), task(probe(Some(word.clone())))]),
                49,
                "{mode}: {word}"
            );
        }
        assert_eq!(
            revision_of(&[control(mode), task(probe(None))]),
            3,
            "{mode}: a task without the member"
        );
    }
    let ocr = json!({"ocr_targets": [{"id": "text/count", "region": rect(),
                                      "display_anchor": "right"}]});
    let template = json!({"verify_templates": [{"id": "icon/left", "template": "left.png",
                                                "region": rect(), "display_anchor": "left"}]});
    let check = json!({"anchors": [{"id": "mark", "template": "mark.png", "region": rect(),
                                    "color_check": {"region": rect(), "expected": [1, 2, 3],
                                                    "display_anchor": "bottom_right"}}]});
    for members in [ocr, template, check] {
        assert_eq!(
            revision_of(&[control("navigable_route"), task(members.clone())]),
            49,
            "{members}"
        );
    }
    let own = own_package_range();
    assert_eq!(own, [3, 55]);
    assert!(package_edge_holds(own, [49, 49]));
    assert!(!package_edge_holds([3, 48], [49, 49]));
}
