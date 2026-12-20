// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4e (`contracts/resource-declarations.md`, "A box's display anchor"; `package` 55;
// the coordinator's rulings of 12-20 on anchored scans, item 1): the recognition pack's reader takes
// `display_anchor`, one of the nine anchor words, on a candidate layout of either kind and carries it
// to the layout; a pack without the member reads as before, every layout's anchor none. It refuses a
// value that is no word and a word outside the nine at the member, and the name on a slot, which
// takes none of its own, as an unknown member there.

use crate::*;
use actingcommand_contract::{DISPLAY_ANCHOR_MEMBER, DisplayAnchor, ResourceDeclarationReason};
use serde_json::{Value, json};

/// A `fixed_slots` layout of one slot, its anchor `anchor` when given.
fn slotted(anchor: Option<Value>) -> Value {
    let mut layout = json!({
        "id": "layout/slots", "page_id": "neutral/list", "kind": "fixed_slots",
        "features": [{"name": "open", "value": "passed"}],
        "slots": [{"rect": {"x": 100, "y": 100, "width": 60, "height": 40},
                   "click": {"x": 100, "y": 100, "width": 60, "height": 40},
                   "targets": {"open": "state/open"}}]
    });
    if let Some(anchor) = anchor {
        layout[DISPLAY_ANCHOR_MEMBER] = anchor;
    }
    layout
}

/// A `repeated_anchor` layout of rows, its anchor `anchor` when given.
fn rows(anchor: Option<Value>) -> Value {
    let mut layout = json!({
        "id": "layout/rows", "page_id": "neutral/list", "kind": "repeated_anchor",
        "anchor": "ui/row", "max_instances": 4, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 40, "height": 12},
        "click": {"x": 0, "y": 0, "width": 20, "height": 6},
        "readable_band": {"x": 0, "y": 0, "width": 640, "height": 720},
        "features": [{"name": "score", "value": "anchor_milli"}]
    });
    if let Some(anchor) = anchor {
        layout[DISPLAY_ANCHOR_MEMBER] = anchor;
    }
    layout
}

fn pack(layouts: Vec<Value>) -> Value {
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 1280, "height": 720},
        "targets": [
            {"type": "template", "id": "ui/row", "template_path": "row.png",
             "region": {"x": 0, "y": 0, "width": 640, "height": 720}},
            {"type": "color", "id": "state/open",
             "region": {"x": 10, "y": 10, "width": 8, "height": 8}, "expected": [1, 2, 3]}
        ],
        "candidate_layouts": layouts
    })
}

fn load(pack: &Value) -> RecognitionPackResult<RecognitionPack> {
    load_pack_from_json_str(&pack.to_string())
}

/// Each layout's id and anchor, as the reader parsed them.
fn anchors_of(pack: &RecognitionPack) -> Vec<(String, Option<DisplayAnchor>)> {
    pack.candidate_layouts
        .iter()
        .map(|layout| (layout.id.clone(), layout.display_anchor))
        .collect()
}

#[test]
fn s4e_the_pack_reader_takes_a_layouts_anchor_of_either_kind() {
    for anchor in DisplayAnchor::ALL {
        let read = load(&pack(vec![
            slotted(Some(json!(anchor.word()))),
            rows(Some(json!(anchor.word()))),
        ]))
        .unwrap_or_else(|error| panic!("{}: {error}", anchor.word()));
        assert_eq!(
            anchors_of(&read),
            [
                ("layout/slots".to_owned(), Some(anchor)),
                ("layout/rows".to_owned(), Some(anchor)),
            ],
            "{}",
            anchor.word()
        );
    }
    let plain = load(&pack(vec![slotted(None), rows(None)])).expect("a pack without the member");
    assert_eq!(
        anchors_of(&plain),
        [
            ("layout/slots".to_owned(), None),
            ("layout/rows".to_owned(), None),
        ]
    );
}

#[test]
fn s4e_the_pack_reader_refuses_another_word_and_a_slots_anchor() {
    let refusal = |pack: &Value| {
        let error = load(pack).expect_err("the reader refuses the pack");
        let issue = error
            .declaration_issue()
            .unwrap_or_else(|| panic!("a declaration issue: {error}"));
        (issue.field_path.clone(), issue.reason)
    };
    for (word, reason) in [
        (json!("middle"), ResourceDeclarationReason::InvalidValue),
        (json!("Right"), ResourceDeclarationReason::InvalidValue),
        (json!(7), ResourceDeclarationReason::InvalidType),
        (Value::Null, ResourceDeclarationReason::InvalidType),
    ] {
        for layout in [slotted(Some(word.clone())), rows(Some(word.clone()))] {
            assert_eq!(
                refusal(&pack(vec![layout])),
                ("/candidate_layouts/0/display_anchor".to_owned(), reason),
                "{word}"
            );
        }
    }
    let mut slot = slotted(None);
    slot["slots"][0][DISPLAY_ANCHOR_MEMBER] = json!("right");
    assert_eq!(
        refusal(&pack(vec![slot])),
        (
            "/candidate_layouts/0/slots/0/display_anchor".to_owned(),
            ResourceDeclarationReason::UnknownField
        )
    );
}
