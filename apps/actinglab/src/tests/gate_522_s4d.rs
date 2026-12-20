// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4d (contracts/component-interfaces.md, the `package` row 51;
// contracts/resource-verify.md, "The `package` revision"; contracts/resource-declarations.md, "A
// box's display anchor"): an input's own `display_anchor`, in a click of a task operation or of a
// navigation edge, a page operation or a control point, and a recognition target's
// `click_display_anchor` are refused by every Runtime before it at its declaration gate
// (`UnknownField` at the member), so a pack that writes either takes the `package` revision 51,
// which `standard-pack build`'s revision table (`apps/actinglab/src/resource_verify/revision.rs`)
// counts for it, in a pack of either mode, whatever it holds; a pack without them keeps its
// revision. This build declares [3, 53] (a drag's pause written as a range raised it from
// [3, 51]). The zip entries are built in memory as the table reads them; every name is made up.

use actingcommand_contract::package_edge_holds;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration, task and navigation.
const PACK: &str = "neutral.input.anchored";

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

/// [`PACK`]'s task file whose one operation's click is `click`, with the members `members` too.
fn task(click: Value, members: Value) -> Entry {
    let mut task = json!({
        "operations": [{"id": "open", "from": "home", "to": "list", "click": click}]
    });
    for (member, value) in members.as_object().expect("the task's members") {
        task[member] = value.clone();
    }
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &task,
    )
}

/// [`PACK`]'s navigation projection whose member `member` lists `row`.
fn navigation(member: &str, row: Value) -> Entry {
    let mut document = json!({});
    document[member] = json!([row]);
    entry(
        format!("packs/{PACK}/resources/navigation/neutral.test.projection.json"),
        &document,
    )
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

fn point(anchor: Option<Value>) -> Value {
    let mut click = json!({"kind": "point", "x": 1, "y": 0});
    if let Some(anchor) = anchor {
        click["display_anchor"] = anchor;
    }
    click
}

// An operation's click that writes `display_anchor` needs 51 whatever it holds (a word, `null`), in
// a pack of either mode, and so does an OCR target's `click_display_anchor`; the same task without
// them stays at 3. A navigation edge's, a page operation's and a control point's click that writes
// it needs 51 too, and the same rows without it need nothing. A box's own `display_anchor` beside a
// target's region keeps row 49. This build's range, [3, 53], holds 51, and one that ends at 50, every
// earlier build's, does not.
#[test]
fn s4d_an_inputs_own_anchor_needs_revision_51_and_a_pack_without_it_keeps_its_revision() {
    let none = json!({});
    for mode in ["linear_steps", "navigable_route"] {
        for word in [json!("top"), Value::Null] {
            assert_eq!(
                revision_of(&[control(mode), task(point(Some(word.clone())), none.clone())]),
                51,
                "{mode}: {word}"
            );
        }
        assert_eq!(
            revision_of(&[control(mode), task(point(None), none.clone())]),
            3,
            "{mode}: a task without the member"
        );
    }
    let text = json!({"ocr_targets": [{"id": "text/count",
                                       "region": {"mode": "rect", "rect": {"x": 0, "y": 0,
                                                                           "width": 40,
                                                                           "height": 14}},
                                       "click": {"x": 0, "y": 0, "width": 8, "height": 8},
                                       "click_display_anchor": "bottom"}]});
    assert_eq!(
        revision_of(&[control("navigable_route"), task(point(None), text)]),
        51,
        "a target's click_display_anchor"
    );
    let probe = json!({"color_probes": [{"id": "probe/top",
                                         "region": {"mode": "rect",
                                                    "rect": {"x": 0, "y": 0, "width": 4,
                                                             "height": 4}},
                                         "expected": [1, 2, 3], "display_anchor": "top"}]});
    assert_eq!(
        revision_of(&[control("navigable_route"), task(point(None), probe)]),
        49,
        "a box's own anchor keeps row 49"
    );

    let edge = |click: Value| {
        json!({"id": "edge", "from_page": "neutral/home", "to_page": "neutral/list",
               "click": click})
    };
    for (member, row, needs) in [
        ("navigation", edge(point(Some(json!("left")))), 51),
        ("navigation", edge(point(None)), 3),
        (
            "page_operations",
            json!({"task_id": "task", "page": "neutral/home", "id": "stay",
                   "click": point(Some(json!("right")))}),
            51,
        ),
        (
            "control_points",
            json!({"name": "back", "click": point(Some(json!("bottom")))}),
            51,
        ),
        ("control_points", json!({"name": "back", "x": 1, "y": 0}), 3),
    ] {
        assert_eq!(
            revision_of(&[control("navigable_route"), navigation(member, row.clone())]),
            needs,
            "{member}: {row}"
        );
    }

    let own = own_package_range();
    assert_eq!(own, [3, 55]);
    assert!(package_edge_holds(own, [51, 51]));
    assert!(!package_edge_holds([3, 50], [51, 51]));
}
