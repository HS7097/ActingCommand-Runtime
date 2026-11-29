// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S5 (0.12.108; register §1.571; contracts/component-interfaces.md, the `package`
// row 35; contracts/resource-verify.md, "The `package` revision"): a dictionary's `words`, a
// layout feature's `integer.dictionary` and `when_seen` of a reading mark and of a feature's
// `integer` are refused by every Runtime before 0.12.108 at its declaration gate, so a pack that
// writes any of them takes the `package` revision 35, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it, in a pack of either mode, and
// for nothing else. The zip entries are built in memory as the table reads them; every name is
// made up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.shelf";

/// A zip entry: its name and its bytes.
type Entry = (String, Vec<u8>);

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

/// [`PACK`]'s task file: a reading mark whose `value` is `value`, with `mark` added to the mark,
/// and a layout whose integer feature declares `integer`.
fn task(value: Value, mark: Value, integer: Value) -> Entry {
    let mut reading = json!({"id": "left", "fact_key": "resource.neutral.left",
                             "page_id": "shelf", "target_id": "count/left",
                             "trim": "whitespace_v1", "value": value,
                             "minimum_confidence_milli": 900, "valid_for_ms": 60000});
    for (name, member) in mark.as_object().into_iter().flatten() {
        reading[name] = member.clone();
    }
    let declared = json!({
        "operations": [],
        "resource_readings": [reading],
        "candidate_layouts": [{
            "id": "layout/shelf", "page_id": "shelf", "kind": "fixed_slots",
            "features": [
                {"name": "stamp", "value": "passed"},
                {"name": "left", "value": "ocr_integer", "integer": integer}
            ],
            "slots": []
        }]
    });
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

// The rows of revision 35: a reading mark's dictionary that writes `words` (whatever they hold), a
// feature's `integer.dictionary` (even one without words), and `when_seen` of a reading mark or of
// a feature's `integer` each need 35, in a page-graph pack and a `linear_steps` pack alike; the
// same task with none of them needs what it needed before: 6 for a mark's dictionary without
// words (row 6, Workflow #411 B1), 3 for a task without any.
#[test]
fn s5_a_member_that_stands_for_a_number_needs_revision_35_and_nothing_else_does() {
    let plain_value = json!({"type": "unsigned_integer", "min": 0, "max": 99});
    let integer = json!({"min": 0, "max": 99, "minimum_confidence_milli": 800});
    let with = |base: &Value, name: &str, member: Value| {
        let mut changed = base.clone();
        changed[name] = member;
        changed
    };
    let words = json!({"words": [{"text": "STOCK-NIL", "value": 0}]});
    let digits = json!({"digits": {"min": 1, "max": 2}});
    let seen_mark = json!({"when_seen": [{"target_id": "check/stamp", "value": 0}]});
    let seen_feature = json!([{"feature": "stamp", "value": 0}]);
    for mode in ["navigable_route", "linear_steps"] {
        for (case, value, mark, feature) in [
            (
                "a mark's dictionary that writes words",
                with(&plain_value, "dictionary", words.clone()),
                json!({}),
                integer.clone(),
            ),
            (
                "a dictionary of words that holds nothing",
                with(&plain_value, "dictionary", json!({"words": null})),
                json!({}),
                integer.clone(),
            ),
            (
                "a feature's dictionary",
                plain_value.clone(),
                json!({}),
                with(&integer, "dictionary", digits.clone()),
            ),
            (
                "a mark's when_seen",
                plain_value.clone(),
                seen_mark.clone(),
                integer.clone(),
            ),
            (
                "a feature's when_seen",
                plain_value.clone(),
                json!({}),
                with(&integer, "when_seen", seen_feature.clone()),
            ),
        ] {
            assert_eq!(
                revision_of(&[control(mode), task(value, mark, feature)]),
                35,
                "{mode}: {case}"
            );
        }
        assert_eq!(
            revision_of(&[
                control(mode),
                task(
                    with(&plain_value, "dictionary", digits.clone()),
                    json!({}),
                    integer.clone(),
                ),
            ]),
            6,
            "{mode}: a mark's dictionary without words keeps row 6"
        );
        assert_eq!(
            revision_of(&[
                control(mode),
                task(plain_value.clone(), json!({}), integer.clone())
            ]),
            3,
            "{mode}: none of the members"
        );
    }
}
