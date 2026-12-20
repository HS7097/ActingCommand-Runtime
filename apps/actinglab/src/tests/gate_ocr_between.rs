// SPDX-License-Identifier: AGPL-3.0-only

// An OCR region between two templates (contracts/component-interfaces.md, the `package` row 48;
// contracts/resource-verify.md, "The `package` revision"; contracts/ocr-fields.md, "A region
// between two templates"): an OCR target's region whose `mode` is `between_templates` is refused
// by every Runtime before it at its declaration gate (`InvalidValue` at
// `/ocr_targets/<i>/region/mode`), so such a pack takes the `package` revision 48, which
// `standard-pack build`'s revision table (`apps/actinglab/src/resource_verify/revision.rs`)
// counts for it, in a pack of either mode, and for nothing else; this build declares [3, 53]
// (Workflow #522 S4b raised it from [3, 48], Workflow #463 SELECT-STAY to [3, 50], Workflow #522
// S4d to [3, 51], a drag's pause written as a range to [3, 52]). The zip entries are built in
// memory as the table reads them; every name is made up.

use actingcommand_contract::package_edge_holds;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.between";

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

/// [`PACK`]'s task file, its one OCR target over `region`.
fn task(region: Value) -> Entry {
    let task = json!({
        "ocr_targets": [{"id": "text/count", "region": region}],
        "operations": [
            {"id": "open", "from": "home", "to": "list", "click": {"kind": "point", "x": 1, "y": 0}}
        ]
    });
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

// A region between two templates needs 48, in a pack of either mode; a region beside one anchor
// and a fixed one stay at 3. This build's range, [3, 53], holds it, and one that ends at 47, every
// earlier build's, does not.
#[test]
fn between_a_region_between_two_templates_needs_revision_48_and_nothing_else_does() {
    let between = json!({"mode": "between_templates",
        "left": {"anchor_target_id": "page/left", "inset": 2},
        "right": {"anchor_target_id": "icon/right", "inset": 3},
        "top": {"from": "right", "offset": -1}, "height": 14, "min_width": 10});
    for mode in ["linear_steps", "navigable_route"] {
        assert_eq!(
            revision_of(&[control(mode), task(between.clone())]),
            48,
            "{mode}"
        );
    }
    let beside = json!({"mode": "template_relative", "anchor_target_id": "page/left",
                        "offset": {"x": 18, "y": 0}, "width": 40, "height": 14});
    let fixed = json!({"mode": "rect", "rect": {"x": 0, "y": 0, "width": 40, "height": 14}});
    for region in [beside, fixed] {
        assert_eq!(
            revision_of(&[control("linear_steps"), task(region.clone())]),
            3,
            "{region}"
        );
    }
    let own = own_package_range();
    assert_eq!(own, [3, 54]);
    assert!(package_edge_holds(own, [48, 48]));
    assert!(!package_edge_holds([3, 47], [48, 48]));
}
