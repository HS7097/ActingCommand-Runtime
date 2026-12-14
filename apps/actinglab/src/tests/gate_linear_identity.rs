// SPDX-License-Identifier: AGPL-3.0-only

// LINEAR-IDENTITY (contracts/component-interfaces.md, the `package` row 43;
// contracts/resource-verify.md, "The `package` revision"; contracts/linear-steps.md, "Select
// steps"): a select step of a `linear_steps` package may declare its own `expect_identity`, whose
// `choice_of` names the step itself, which every Runtime before this slice refuses at admission
// (`reason=expect_identity`), so such a pack takes the `package` revision 43, which
// `standard-pack build`'s revision table (`apps/actinglab/src/resource_verify/revision.rs`) counts
// for it in a `linear_steps` pack, and for nothing else. The zip entries are built in memory as the
// table reads them; every name is made up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.linear.identity";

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

/// [`PACK`]'s task file: `open`, the select step `pick` into the confirmation dialog and `confirm`,
/// the operation `on` holding `identity` as its `expect_after.expect_identity` where it is given.
fn task(on: &str, identity: Option<Value>) -> Entry {
    let mut declared = json!({"operations": [
        {"id": "open", "from": "home", "to": "list", "expect_after": {"page_id": "list"}},
        {"id": "pick", "from": "list", "to": "dialog", "expect_after": {"page_id": "dialog"},
         "select": {"layout_id": "layout/cards", "policy": {"path": "policies/cards.json"}}},
        {"id": "confirm", "from": "dialog", "to": "done", "expect_after": {"page_id": "done"}}
    ]});
    if let Some(identity) = identity {
        let operations = declared["operations"]
            .as_array_mut()
            .expect("the operations");
        for operation in operations
            .iter_mut()
            .filter(|operation| operation["id"] == on)
        {
            operation["expect_after"]["expect_identity"] = identity.clone();
        }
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

// The revision 43 (the ruling's test 10): a `linear_steps` pack whose select step `pick` declares
// its own `expect_identity`, by the text path or by the template path, needs 43. Nothing else does:
// the same pack without it (absent or `null`) keeps row 13's select step, and so does one whose
// later step `confirm` names `pick`, which every build refuses; the same task in a page-graph pack,
// where every build reads an `expect_identity`, needs nothing above 3.
#[test]
fn identity_a_select_step_s_own_expect_identity_needs_revision_43_in_a_linear_pack_only() {
    let text = || Some(json!({"target_id": "dialog/name", "choice_of": "pick"}));
    let templates = json!({"choice_of": "pick",
                           "templates": [{"id": "member-a", "target_id": "dialog/icon_a"}]});
    assert_eq!(
        revision_of(&[control("linear_steps"), task("pick", text())]),
        43,
        "the select step's own, by its text"
    );
    assert_eq!(
        revision_of(&[control("linear_steps"), task("pick", Some(templates))]),
        43,
        "the select step's own, by a template pool"
    );
    for (case, on, identity, revision) in [
        ("no expect_identity", "pick", None, 13),
        ("a null expect_identity", "pick", Some(Value::Null), 13),
        (
            "a later step's that names the select step",
            "confirm",
            text(),
            13,
        ),
    ] {
        assert_eq!(
            revision_of(&[control("linear_steps"), task(on, identity)]),
            revision,
            "{case}"
        );
    }
    assert_eq!(
        revision_of(&[control("navigable_route"), task("pick", text())]),
        3,
        "a page-graph pack"
    );
}
