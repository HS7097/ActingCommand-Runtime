// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #463 SELECT-STAY (contracts/component-interfaces.md, the `package` row 50;
// contracts/resource-verify.md, "The `package` revision"; contracts/linear-steps.md, "Select steps",
// "Choosing on one page"): a select step of a `linear_steps` package may stay on its page, its `to`
// and its `expect_after.page_id` its `from`, which every Runtime before this slice refuses at
// admission (`reason=to_equals_from`), so such a pack takes the `package` revision 50, which
// `standard-pack build`'s revision table (`apps/actinglab/src/resource_verify/revision.rs`) counts
// for it in a `linear_steps` pack, and for nothing else. This build declares [3, 53] (Workflow #522
// S4d raised it from [3, 50] to [3, 51], a drag's pause written as a range to [3, 52]). The zip
// entries are built in memory as the table reads them; every name is made up.

use actingcommand_contract::package_edge_holds;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.linear.stay";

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

/// [`PACK`]'s task file of the game `neutral`: `open`, the select step `pick` and `confirm`, `pick`
/// leading from the list to `to` and expecting `page_id`, each written only where it is given.
fn task(to: Option<Value>, page_id: Option<Value>) -> Entry {
    let mut pick = json!({"id": "pick", "from": "list",
                          "expect_after": {"timeout_ms": 1000},
                          "select": {"layout_id": "layout/cards",
                                     "policy": {"path": "policies/cards.json"}}});
    if let Some(to) = to {
        pick["to"] = to;
    }
    if let Some(page_id) = page_id {
        pick["expect_after"]["page_id"] = page_id;
    }
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &json!({"game": "neutral", "operations": [
            {"id": "open", "from": "home", "to": "list", "expect_after": {"page_id": "list"}},
            pick,
            {"id": "confirm", "from": "list", "to": "done", "expect_after": {"page_id": "done"}}
        ]}),
    )
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// A `linear_steps` pack whose select step `pick` stays on the list needs 50, whichever of `to` and
// `expect_after.page_id` it writes, a page or a list of one page, with or without the game's prefix
// (fix round 1: on both destinations beside a `from` written without it, as a Runtime admits only
// two destinations written alike). Nothing else does: the same pack whose `pick` leads to the
// detail page keeps row 13's select step, and so does one whose two destinations disagree, which
// admission refuses before it compares a page with `from`; the same task in a page-graph pack
// needs nothing above 3. This build's range, [3, 53], holds 50, and one that ends at 49, every
// earlier build's, does not.
#[test]
fn stay_a_select_step_that_stays_on_its_page_needs_revision_50_in_a_linear_pack_only() {
    let page = |name: &str| Some(json!(name));
    for (case, to, page_id) in [
        ("to and page_id", page("list"), page("list")),
        ("to alone", page("list"), None),
        ("page_id alone", None, page("list")),
        ("a list of one page", Some(json!(["list"])), page("list")),
        (
            "the game's prefix on both destinations",
            page("neutral/list"),
            page("neutral/list"),
        ),
    ] {
        assert_eq!(
            revision_of(&[control("linear_steps"), task(to, page_id)]),
            50,
            "{case}"
        );
    }
    for (case, to, page_id) in [
        ("to another page", page("detail"), page("detail")),
        ("page_id another page", page("list"), page("detail")),
        ("no destination", None, None),
    ] {
        assert_eq!(
            revision_of(&[control("linear_steps"), task(to, page_id)]),
            13,
            "{case}"
        );
    }
    assert_eq!(
        revision_of(&[control("navigable_route"), task(page("list"), page("list"))]),
        3,
        "a page-graph pack"
    );
    let own = own_package_range();
    assert_eq!(own, [3, 58]);
    assert!(package_edge_holds(own, [50, 50]));
    assert!(!package_edge_holds([3, 49], [50, 50]));
}
