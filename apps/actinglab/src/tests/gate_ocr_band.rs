// SPDX-License-Identifier: AGPL-3.0-only

// OCR-BAND (contracts/component-interfaces.md, the `package` row 42; contracts/resource-verify.md,
// "The `package` revision"; contracts/selection-graph.md, "A band of one line"): a shared read's
// `lines` that write `band_height` are refused by every Runtime before this slice at its
// declaration gate, whose `lines` object denies unknown members, so such a pack takes the
// `package` revision 42, which `standard-pack build`'s revision table
// (`apps/actinglab/src/resource_verify/revision.rs`) counts for it, in a pack of either mode and
// a layout of either kind; the same lines without it keep row 21's revision. The zip entries are
// built in memory as the table reads them; every name is made up.

use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The pack that holds the fixtures' control declaration and task.
const PACK: &str = "neutral.band.names";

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

/// [`PACK`]'s task file: one layout of `kind` whose shared read declares `lines`.
fn task(kind: &str, lines: Value) -> Entry {
    entry(
        format!("packs/{PACK}/resources/operations/task/task.json"),
        &json!({"candidate_layouts": [{
            "id": "layout/cards",
            "kind": kind,
            "shared_ocr": {"blocks": "detect", "line_merge": {"gap_factor": 0}, "lines": lines}
        }]}),
    )
}

/// The revision `content_revision` gives the zip of `entries`.
fn revision_of(entries: &[Entry]) -> u64 {
    let zip = entries.iter().cloned().collect::<BTreeMap<_, _>>();
    crate::resource_verify::revision::content_revision(&zip)
}

// The row of revision 42: lines that write `band_height` need 42 in a pack of either mode and a
// layout of either kind, whatever the member holds (`null` too: every Runtime before it refuses the
// name); the same lines without it keep row 21's revision, as before.
#[test]
fn band_lines_that_write_a_band_need_revision_42_and_lines_without_keep_21() {
    for mode in ["linear_steps", "navigable_route"] {
        for kind in ["fixed_slots", "repeated_anchor"] {
            for band in [json!(17), Value::Null] {
                assert_eq!(
                    revision_of(&[
                        control(mode),
                        task(
                            kind,
                            json!({"max": 2, "line_height": 21, "band_height": band})
                        )
                    ]),
                    42,
                    "{mode}, {kind}, {band}"
                );
            }
            assert_eq!(
                revision_of(&[
                    control(mode),
                    task(kind, json!({"max": 2, "line_height": 21}))
                ]),
                21,
                "{mode}, {kind}: without the member"
            );
        }
    }
}
