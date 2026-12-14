// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 LOOP-EMPTY (0.12.112; contracts/component-interfaces.md, the `package` row 40;
// contracts/resource-verify.md, "The `package` revision"; contracts/linear-steps.md, "A bounded
// loop", "A round"): the select step that opens each round of a `linear_steps` loop may declare
// `on_empty`, which every Runtime before this slice refuses at admission (`loop_select_on_empty`),
// so such a pack takes the `package` revision 40, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it in a `linear_steps` pack, and
// for nothing else. The zip entries are built in memory as the table reads them; every name is made
// up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.loop_empty.shop";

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

/// [`PACK`]'s task file: `open`, the select step `pick` (its `on_empty` holding `on_empty` where
/// it is given), `ok` and `close`, with a loop from `first` to `ok` where `first` is given.
fn task(on_empty: Option<Value>, first: Option<&str>) -> Entry {
    let mut select =
        json!({"layout_id": "layout/cards", "policy": {"path": "policies/cards.json"}});
    if let Some(held) = on_empty {
        select["on_empty"] = held;
    }
    let mut declared = json!({"operations": [
        {"id": "open", "from": "home", "to": "list"},
        {"id": "pick", "from": "list", "to": "detail", "select": select},
        {"id": "ok", "from": "detail", "to": "list"},
        {"id": "close", "from": "list", "to": "done"}
    ]});
    if let Some(first) = first {
        declared["loop"] = json!({"first": first, "last": "ok",
                                  "rounds": {"at_most": 3}, "round_ms": 1000});
    }
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &declared,
    )
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// The revision 40: a `linear_steps` pack whose loop's `first`, the select step `pick`, declares
// `on_empty` needs 40. Nothing else does: the same loop whose `first` declares none (absent or
// `null`) keeps row 33's `loop`; the step's `on_empty` without a loop keeps row 13's select step,
// and beside a loop whose `first` is another step keeps row 33's; the same task in a page-graph
// pack, where this build refuses a loop, needs nothing above 3.
#[test]
fn loop_empty_a_loop_whose_select_first_declares_on_empty_needs_revision_40_and_nothing_else_does()
{
    let on_empty = || Some(json!({"outcome_key": "shop_sold_out"}));
    assert_eq!(
        revision_of(&[control("linear_steps"), task(on_empty(), Some("pick"))]),
        40,
        "the loop's select first declares on_empty"
    );
    for (case, declared, first, revision) in [
        ("no on_empty", None, Some("pick"), 33),
        ("a null on_empty", Some(Value::Null), Some("pick"), 33),
        ("no loop", on_empty(), None, 13),
        ("a loop opened by another step", on_empty(), Some("ok"), 33),
    ] {
        assert_eq!(
            revision_of(&[control("linear_steps"), task(declared, first)]),
            revision,
            "{case}"
        );
    }
    assert_eq!(
        revision_of(&[control("navigable_route"), task(on_empty(), Some("pick"))]),
        3,
        "a page-graph pack"
    );
}
