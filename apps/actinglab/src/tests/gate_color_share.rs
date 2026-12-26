// SPDX-License-Identifier: AGPL-3.0-only

// The share of an area's pixels near a few colors (contracts/component-interfaces.md, the `package`
// row 58; contracts/resource-verify.md, "The `package` revision"): a task file whose color probe
// writes `share` takes the `package` revision 58, which `standard-pack build`'s revision table
// counts for the member of a `color_probes[]` entry, whatever it holds, in a pack of either mode; a
// probe without it, and the same name anywhere else, keep their revision. This build declares
// [3, 58]. The zip entries are built in memory as the table reads them; every name is made up.

use super::*;
use actingcommand_contract::package_edge_holds;
use std::collections::BTreeMap;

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

/// The revision `content_revision` gives a zip of one pack of the execution mode `mode` whose task
/// file is `task`.
fn revision_of(mode: &str, task: Value) -> u64 {
    let zip = [
        (
            "packs/neutral.share/control.json",
            json!({"execution_mode": mode}),
        ),
        (
            "packs/neutral.share/resources/operations/task/task.json",
            task,
        ),
    ]
    .into_iter()
    .map(|(name, document)| {
        (
            name.to_owned(),
            serde_json::to_vec(&document).expect("fixture JSON"),
        )
    })
    .collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

/// A task file whose one color probe holds `member` as `value`.
fn probing(member: &str, value: Value) -> Value {
    let mut probe = json!({"id": "tab/on",
                           "region": {"mode": "rect",
                                      "rect": {"x": 8, "y": 4, "width": 40, "height": 16}}});
    probe[member] = value;
    json!({"schema_version": "0.9", "color_probes": [probe]})
}

#[test]
fn color_share_r1_the_member_needs_package_58_and_a_pack_without_it_keeps_its_revision() {
    let share = json!({"colors": [[250, 210, 60]], "tolerance": 16, "min_milli": 700});
    for mode in ["linear_steps", "navigable_route"] {
        for held in [share.clone(), Value::Null, json!("prose")] {
            assert_eq!(
                revision_of(mode, probing("share", held.clone())),
                58,
                "{mode}: {held}"
            );
        }
        assert_eq!(
            revision_of(mode, probing("expected", json!([250, 210, 60]))),
            3,
            "{mode}"
        );
        assert_eq!(
            revision_of(
                mode,
                json!({"schema_version": "0.9", "share": share, "operations": [{"share": share}]})
            ),
            3,
            "{mode}: the name elsewhere"
        );
    }

    let own = own_package_range();
    assert_eq!(own, [3, 58]);
    assert!(package_edge_holds(own, [58, 58]));
    assert!(!package_edge_holds([3, 57], [58, 58]));
}
