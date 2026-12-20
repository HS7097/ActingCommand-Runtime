// SPDX-License-Identifier: AGPL-3.0-only

// A drag's pause written as a range (the coordinator's work order of 12-20;
// contracts/component-interfaces.md, the `package` row 52; contracts/resource-verify.md, "The
// `package` revision"; contracts/selection-graph.md, "Declaration", a drag's `pause_ms`): a scan's
// drag that writes `pause_ms` as `{"min_ms": a, "max_ms": b}` is refused by every Runtime before
// it at its kernel's reader of the drag, which takes a whole number alone, so a pack that writes one
// takes the `package` revision 52, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it in a scan's advance, reposition
// or drag within a sought page, in a pack of either mode; a whole number keeps the pack's revision.
// This build declares [3, 53]. The zip entries are built in memory as the table reads them; every
// name is made up.

use actingcommand_contract::package_edge_holds;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.scan.held";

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

/// A drag of a scan from (8, 16) to (8, 4), with `pause_ms` written as `pause` when given.
fn drag(pause: Option<Value>) -> Value {
    let mut drag = json!({"kind": "drag",
                          "from": {"x": 8, "y": 16, "width": 16, "height": 4},
                          "to": {"x": 8, "y": 4, "width": 16, "height": 4},
                          "duration_ms": 300, "max_content_step_px": 12});
    if let Some(pause) = pause {
        drag["pause_ms"] = pause;
    }
    drag
}

/// [`PACK`]'s task file whose one select step `pick` reads its list by a scan advanced by
/// `advance` and repositioned by `reposition`, its end declared.
fn task(advance: Value, reposition: Value) -> Entry {
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &json!({"operations": [{
            "id": "pick", "from": "list", "to": "detail",
            "select": {"layout_id": "layout/cards", "policy": {"path": "policies/cards.json"},
                       "scan": {"identity_feature": "member", "axis": "vertical",
                                "advance": advance, "reposition": reposition,
                                "end": {"check": "check/list_end"}}}
        }]}),
    )
}

/// A page flip whose seek drags `within` inside the sought page.
fn seeking(within: Value) -> Value {
    json!({"kind": "rect",
           "rect": {"x": 50, "y": 40, "width": 10, "height": 10},
           "back_rect": {"x": 2, "y": 40, "width": 10, "height": 10},
           "page_order": {"checks": ["check/page_0"], "page_step_px": 60,
                          "seek": {"variable": "stage", "members": [["member-a"]],
                                   "within_page": within}}})
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// T6: a scan whose advance, reposition or drag within a sought page writes `pause_ms` as a range
// needs 52, in a pack of either mode; the same scan whose pause is a whole number, `null` or absent
// keeps the pack's revision: 3 in a page-graph pack, row 13's select step in a `linear_steps` one,
// and row 42's drag within a sought page beside its seek. This build's range, [3, 53], holds 52,
// and one that ends at 51, every earlier build's, does not.
#[test]
fn hold_range_t6_a_range_needs_revision_52_and_a_whole_number_keeps_its_revision() {
    let range = || Some(json!({"min_ms": 1_200, "max_ms": 1_800}));
    for (mode, kept) in [("navigable_route", 3), ("linear_steps", 13)] {
        for (case, advance, reposition, needs) in [
            ("an advance's range", drag(range()), drag(None), 52),
            ("a reposition's range", drag(None), drag(range()), 52),
            (
                "a drag within a sought page's range",
                seeking(drag(range())),
                drag(None),
                52,
            ),
            (
                "a whole number",
                drag(Some(json!(170))),
                drag(Some(json!(170))),
                kept,
            ),
            ("null", drag(Some(Value::Null)), drag(None), kept),
            ("no pause", drag(None), drag(None), kept),
            (
                "a drag within a sought page's whole number",
                seeking(drag(Some(json!(170)))),
                drag(None),
                42,
            ),
        ] {
            assert_eq!(
                revision_of(&[control(mode), task(advance, reposition)]),
                needs,
                "{mode}: {case}"
            );
        }
    }

    let own = own_package_range();
    assert_eq!(own, [3, 53]);
    assert!(package_edge_holds(own, [52, 52]));
    assert!(!package_edge_holds([3, 51], [52, 52]));
}
