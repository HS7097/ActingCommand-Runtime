// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4e (`contracts/resource-declarations.md`, "A box's display anchor"; `package` 55;
// the coordinator's rulings of 12-20 on anchored scans, items 1 and 2): in a source pack the
// declaration gate takes `display_anchor`, one of the nine anchor words, on a candidate layout of
// either kind, and the derived layout carries it last, as declared; a layout without it derives byte
// for byte as before. The gate refuses a value that is no word and a word outside the nine on a
// layout, and an anchor a scan would name of its own, since its tracking area and its drags follow
// their layout's: the member on the `track`, the `advance`, the `reposition` or a seek's
// `within_page` of a select step's or a list reading's scan is `UnconsumedField`, and on a slot
// `UnknownField`, each at the member, within a 96 x 72 coordinate space. Every name is made up.

use super::*;

/// A task of schema 0.9 on a 96 x 72 coordinate space whose members are `members`.
fn bundle(members: Value) -> Bundle {
    let mut data = json!({
        "schema_version": "0.9", "task_id": "fixture", "game": "fixture",
        "server_scope": ["test"], "coordinate_space": {"width": 96, "height": 72},
        "entry_page": "list_page", "operations": []
    });
    for (member, value) in members.as_object().expect("the task's members") {
        data[member] = value.clone();
    }
    Bundle {
        task_id: "fixture".to_owned(),
        dir: PathBuf::from("operations/fixture"),
        data,
    }
}

/// The source gate on a task whose members are `members`.
fn gate(members: Value) -> CliOutcome<()> {
    declaration_file_requests(&[bundle(members)]).map(|_| ())
}

/// The pointer and the reason of a refusal.
fn refused(outcome: CliOutcome<()>) -> (Value, Value) {
    let error = outcome.expect_err("the gate refuses it");
    assert_eq!(
        error.code, "resource_declaration_invalid",
        "{}",
        error.message
    );
    let issue = error.details.expect("declaration issue");
    (issue["field_path"].clone(), issue["reason"].clone())
}

fn at(pointer: &str, reason: &str) -> (Value, Value) {
    (Value::from(pointer), Value::from(reason))
}

/// A `fixed_slots` layout of one slot, with `anchor` as its `display_anchor` when given.
fn slotted(anchor: Option<Value>) -> Value {
    let mut layout = json!({
        "id": "layout/slots", "page_id": "list_page", "kind": "fixed_slots",
        "features": [{"name": "open", "value": "passed"}],
        "slots": [{"rect": {"x": 0, "y": 0, "width": 8, "height": 8},
                   "click": {"x": 0, "y": 0, "width": 8, "height": 8},
                   "targets": {"open": "state/row_open"}}]
    });
    if let Some(anchor) = anchor {
        layout["display_anchor"] = anchor;
    }
    layout
}

/// A `repeated_anchor` layout of rows, with `anchor` as its `display_anchor` when given.
fn rows(anchor: Option<Value>) -> Value {
    let mut layout = json!({
        "id": "layout/rows", "page_id": "list_page", "kind": "repeated_anchor",
        "anchor": "ui/row_marker", "max_instances": 4, "order": "top_to_bottom",
        "suppress_iou_milli": 0,
        "instance_rect": {"x": -2, "y": -2, "width": 40, "height": 12},
        "click": {"x": 10, "y": 0, "width": 20, "height": 6},
        "readable_band": {"x": 0, "y": 0, "width": 96, "height": 40},
        "features": [{"name": "open", "value": "passed", "target": "state/row_open",
                      "offset": {"x": 30, "y": 1}}]
    });
    if let Some(anchor) = anchor {
        layout["display_anchor"] = anchor;
    }
    layout
}

/// A layout of one kind, with or without its anchor.
type LayoutOf = fn(Option<Value>) -> Value;

const KINDS: [(&str, LayoutOf); 2] = [("fixed_slots", slotted), ("repeated_anchor", rows)];

/// Every word on a layout of either kind is taken. The derived layout writes the member last, as
/// declared, after everything a layout without it derives, byte for byte.
#[test]
fn s4e_the_source_gate_takes_a_layouts_anchor_and_the_derived_layout_carries_it_last() {
    let targets = HashMap::from([
        (
            "ui/row_marker".to_owned(),
            json!({"type": "template", "id": "ui/row_marker"}),
        ),
        (
            "state/row_open".to_owned(),
            json!({"type": "color", "id": "state/row_open"}),
        ),
    ]);
    let derived = |layout: Value| {
        let task = bundle(json!({"candidate_layouts": [layout]}));
        let layouts = derive_candidate_layouts(&targets, &[task], "fixture")
            .unwrap_or_else(|error| panic!("the layout derives: {error:?}"));
        serde_json::to_string(&layouts).expect("the derived JSON")
    };
    for (kind, layout) in KINDS {
        for anchor in actingcommand_contract::DisplayAnchor::ALL {
            gate(json!({"candidate_layouts": [layout(Some(json!(anchor.word())))]}))
                .unwrap_or_else(|error| panic!("{kind} {}: {}", anchor.word(), error.message));
        }
        gate(json!({"candidate_layouts": [layout(None)]}))
            .unwrap_or_else(|error| panic!("{kind} without the member: {}", error.message));
        let plain = derived(layout(None));
        assert!(!plain.contains("display_anchor"), "{kind}: {plain}");
        let written = plain
            .strip_suffix("}]")
            .unwrap_or_else(|| panic!("{kind}: one layout, {plain}"));
        assert_eq!(
            derived(layout(Some(json!("right")))),
            format!("{written},\"display_anchor\":\"right\"}}]"),
            "{kind}"
        );
    }
}

/// A scan whose members are all written (empty where the gate reads nothing of them), its advance a
/// page flip whose seek drags within its page, with `display_anchor` on the object at `holder`.
fn scan_anchored_at(holder: &str) -> Value {
    let mut scan = json!({
        "identity_feature": "member", "axis": "vertical",
        "advance": {"kind": "rect",
                    "page_order": {"seek": {"within_page": {"kind": "drag"}}}},
        "reposition": {"kind": "drag"},
        "settle": {}, "track": {"area": {"x": 0, "y": 0, "width": 96, "height": 72}},
        "start": {}, "end": {}, "bounds": {}
    });
    scan.pointer_mut(holder)
        .unwrap_or_else(|| panic!("no {holder} in the scan"))["display_anchor"] = json!("right");
    scan
}

/// A select step over `layout/rows` whose scan is `scan`.
fn select_step(scan: Value) -> Value {
    json!({
        "id": "choose", "from": "list_page", "to": "detail",
        "select": {"layout_id": "layout/rows", "policy": {"path": "policies/rows.json"},
                   "scan": scan},
        "guard": {"page_id": "list_page", "target_id": "check/list_ready",
                  "expected_rect": {"x": 0, "y": 0, "width": 96, "height": 4}},
        "expect_after": {"page_id": "detail", "timeout_ms": 3000, "interval_ms": 200}
    })
}

/// A list reading of `layout/rows` whose scan is `scan`.
fn list_step(scan: Value) -> Value {
    json!({
        "id": "read_rows", "from": "list_page", "to": "list_page",
        "guard": {"page_id": "list_page", "target_id": "guard/list",
                  "expected_rect": {"x": 3, "y": 0, "width": 1, "height": 1},
                  "color_probe": "guard/list"},
        "read_list": {"layout_id": "layout/rows", "key_feature": "member", "key_column": "id",
                      "columns": [], "fact_key": "inventory.list.example_kind_a",
                      "valid_for_ms": 86_400_000, "scan": scan}
    })
}

/// A word outside the nine and a value that is no text on a layout of either kind, at the member; a
/// slot's anchor, which no slot declares of its own, an unknown member there; and a scan's
/// tracking area's, advance's, reposition's and seek's drag's own anchor, of a select step and of a
/// list reading, `UnconsumedField` at the member.
#[test]
fn s4e_the_source_gate_refuses_another_word_and_an_anchor_of_a_scan_or_a_slot() {
    for (word, reason) in [
        (json!("middle"), "invalid_value"),
        (json!("Right"), "invalid_value"),
        (json!(3), "invalid_type"),
        (Value::Null, "invalid_type"),
    ] {
        for (kind, layout) in KINDS {
            assert_eq!(
                refused(gate(
                    json!({"candidate_layouts": [layout(Some(word.clone()))]})
                )),
                at("/candidate_layouts/0/display_anchor", reason),
                "{kind}: {word}"
            );
        }
    }

    let mut slot = slotted(None);
    slot["slots"][0]["display_anchor"] = json!("right");
    assert_eq!(
        refused(gate(json!({"candidate_layouts": [slot]}))),
        at(
            "/candidate_layouts/0/slots/0/display_anchor",
            "unknown_field"
        )
    );

    for holder in [
        "/track",
        "/advance",
        "/reposition",
        "/advance/page_order/seek/within_page",
    ] {
        for (step, scan_pointer) in [
            (
                select_step(scan_anchored_at(holder)),
                "/operations/0/select/scan",
            ),
            (
                list_step(scan_anchored_at(holder)),
                "/operations/0/read_list/scan",
            ),
        ] {
            assert_eq!(
                refused(gate(json!({"operations": [step]}))),
                at(
                    &format!("{scan_pointer}{holder}/display_anchor"),
                    "unconsumed_field"
                ),
                "{scan_pointer}{holder}"
            );
        }
    }
}
