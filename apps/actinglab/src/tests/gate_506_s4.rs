// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S4 (0.12.108; register §1.572; contracts/component-interfaces.md, the `package`
// row 36; contracts/resource-verify.md, "The `package` revision"; contracts/linear-steps.md, "The
// maximum"): a press step's `{"maximum": true}` in a `linear_steps` pack is refused by every
// Runtime before this slice at its declaration gate (`UnknownField` at
// `/operations/<i>/presses/maximum`), so such a pack takes the `package` revision 36, which
// `standard-pack build`'s revision table (`apps/actinglab/src/resource_verify/revision.rs`) counts
// for it and for nothing else; a press step of either other form keeps row 25's revision. Row 35 is
// another slice's. The zip entries are built in memory as the table reads them; every name is made
// up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.maximum.press";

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

/// [`PACK`]'s task file: `open` into the dialog and `max` on it, `presses` as `max`'s where it is
/// given, and `beside` as a member of the task file itself named `maximum` where it is given.
fn task(presses: Option<Value>, beside: Option<Value>) -> Entry {
    let mut maximum = json!({"id": "max", "from": "dialog", "to": "dialog",
                             "click": {"kind": "point", "x": 1, "y": 0}});
    if let Some(presses) = presses {
        maximum["presses"] = presses;
    }
    let mut document = json!({"operations": [
        {"id": "open", "from": "shop", "to": "dialog", "click": {"kind": "point", "x": 0, "y": 0}},
        maximum
    ]});
    if let Some(beside) = beside {
        document["maximum"] = beside;
    }
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &document,
    )
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// Ruling 7, the row of revision 36: `maximum` under a press step's `presses` in a pack whose control
// names `linear_steps` needs 36, whatever it holds (`true`, `false`, `null`: every Runtime before
// it refuses the name); the same step with a constant or a fact key keeps row 25's 25; a member
// `maximum` of the task file itself is no press step's and needs nothing; and the maximum in a
// `navigable_route` pack (whose `presses` this build refuses, `presses requires linear_steps`)
// needs nothing.
#[test]
fn s4_a_maximum_press_in_a_linear_steps_pack_needs_revision_36_and_nothing_else_does() {
    let linear = control("linear_steps");
    let maximum = json!({"maximum": true});
    assert_eq!(
        revision_of(&[linear.clone(), task(Some(maximum.clone()), None)]),
        36
    );
    for held in [json!({"maximum": false}), json!({"maximum": null})] {
        assert_eq!(
            revision_of(&[linear.clone(), task(Some(held.clone()), None)]),
            36,
            "whatever the member holds: {held}"
        );
    }
    for other in [
        json!(3),
        json!({"fact_key": "session.dispatch.schedule.run_cap", "minus": 1}),
    ] {
        assert_eq!(
            revision_of(&[linear.clone(), task(Some(other.clone()), None)]),
            25,
            "a press step of another form: {other}"
        );
    }
    assert_eq!(
        revision_of(&[linear, task(None, Some(json!(true)))]),
        3,
        "a member of the task file itself"
    );
    assert_eq!(
        revision_of(&[control("navigable_route"), task(Some(maximum), None)]),
        3,
        "the member in a page-graph pack"
    );
}
