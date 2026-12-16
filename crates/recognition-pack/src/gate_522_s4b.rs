// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4b (`contracts/resource-declarations.md`, "A box's display anchor";
// `contracts/display-adapter.md` section 3): the recognition pack's reader takes `display_anchor`,
// one of the nine anchor words, on a target whose region is four numbers (a template, a colour
// probe, a colour digest, an OCR target, an NN target) and on a template's colour check given as a
// rectangle, in schema 0.6 and 0.7 alike, and carries it to the target; a pack without the member
// reads as before, every target's anchor none. It refuses a value that is no word and a word
// outside the nine, the member beside a region that is no box of the holder's own (`full_frame`, a
// region relative to a match or between two templates, a colour check relative to its template),
// and the name on a target that has no such box or on a `click`, each at the member.

use crate::*;
use actingcommand_contract::{DISPLAY_ANCHOR_MEMBER, DisplayAnchor, ResourceDeclarationReason};
use serde_json::{Value, json};

const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn region(x: i32, y: i32, width: i32, height: i32) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

fn template(id: &str, area: Value) -> Value {
    json!({"type": "template", "id": id, "template_path": "mark.png", "region": area})
}

fn colour(id: &str) -> Value {
    json!({"type": "color", "id": id, "region": region(100, 300, 20, 20), "expected": [1, 2, 3]})
}

fn text(id: &str, area: Value) -> Value {
    json!({"type": "ocr", "id": id, "region": area, "languages": ["en"], "timeout_ms": 1000,
           "match_mode": "exact", "expected": ["7"], "case_sensitive": false,
           "minimum_confidence": 0.5, "model_ref": "PP-OCRv6_medium",
           "model_sha256": MODEL_SHA256})
}

/// `target` declaring the anchor `word`.
fn anchored(mut target: Value, word: Value) -> Value {
    target[DISPLAY_ANCHOR_MEMBER] = word;
    target
}

fn pack(schema: &str, targets: Vec<Value>) -> Value {
    json!({
        "schema_version": schema,
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 1280, "height": 720},
        "targets": targets
    })
}

fn load(pack: &Value) -> RecognitionPackResult<RecognitionPack> {
    load_pack_from_json_str(&pack.to_string())
}

/// The pointer and the reason the reader refuses `pack` with.
fn refusal(pack: &Value) -> (String, ResourceDeclarationReason) {
    let error = load(pack).expect_err("the reader refuses the pack");
    let issue = error
        .declaration_issue()
        .unwrap_or_else(|| panic!("a declaration issue: {error}"));
    (issue.field_path.clone(), issue.reason)
}

/// Every target with a box of its own, each with an anchor, and the template's colour check with
/// its own: the words reach the targets as declared; the same pack without the member gives every
/// target none.
fn every_target(anchors: bool) -> Vec<Value> {
    let word = |target: Value, anchor: &str| {
        if anchors {
            anchored(target, json!(anchor))
        } else {
            target
        }
    };
    let mut checked = word(template("mark/top", region(560, 300, 160, 120)), "top");
    checked["color_check"] = json!({"region": region(600, 340, 20, 20), "expected": [1, 2, 3]});
    if anchors {
        checked["color_check"][DISPLAY_ANCHOR_MEMBER] = json!("bottom_right");
    }
    let mut located = word(
        text("text/located", region(100, 560, 300, 100)),
        "bottom_left",
    );
    located["locate"] = json!({"normalize": "identity_v1", "blocks": "detect",
                               "line_merge": {"gap_factor": 0}});
    vec![
        checked,
        word(colour("probe/left"), "left"),
        word(
            json!({"type": "color_digest", "id": "shade/right", "region": region(1100, 300, 40, 40),
                   "algorithm": "color_digest.v1", "columns": 2, "rows": 2,
                   "cells": "000000000000000000000000", "max_mean_milli": 100}),
            "right",
        ),
        word(text("text/bottom", region(600, 600, 80, 30)), "bottom"),
        located,
        word(
            json!({"type": "nn", "id": "kind/centre", "region": region(600, 300, 80, 80),
                   "model_ref": "fixture-page-model", "model_sha256": MODEL_SHA256,
                   "candidate_labels": ["kind"], "minimum_score": 0.5, "selection": "label",
                   "expected_label": "kind", "timeout_ms": 1000}),
            "center",
        ),
    ]
}

/// Each target's anchor and, for the template, its colour check's, as the reader parsed them.
fn anchors_of(pack: &RecognitionPack) -> Vec<(String, Option<DisplayAnchor>)> {
    let mut anchors = Vec::new();
    for target in &pack.targets {
        match target {
            RecognitionTarget::Template(target) => {
                anchors.push((target.id.clone(), target.display_anchor));
                let check = target
                    .color_check
                    .as_ref()
                    .and_then(|check| check.display_anchor);
                anchors.push((format!("{}.color_check", target.id), check));
            }
            RecognitionTarget::Color(target) => {
                anchors.push((target.id.clone(), target.display_anchor));
            }
            RecognitionTarget::ColorDigest(target) => {
                anchors.push((target.id.clone(), target.display_anchor));
            }
            RecognitionTarget::Ocr(target) => {
                anchors.push((target.id.clone(), target.display_anchor));
            }
            RecognitionTarget::Nn(target) => {
                anchors.push((target.id.clone(), target.display_anchor));
            }
            other => panic!("no such target in the fixture: {other:?}"),
        }
    }
    anchors
}

#[test]
fn s4b_the_pack_reader_takes_the_word_on_a_box_of_its_own() {
    let declared = load(&pack("0.7", every_target(true))).expect("a pack with every anchor");
    let named = |id: &str, anchor: DisplayAnchor| (id.to_owned(), Some(anchor));
    assert_eq!(
        anchors_of(&declared),
        [
            named("mark/top", DisplayAnchor::Top),
            named("mark/top.color_check", DisplayAnchor::BottomRight),
            named("probe/left", DisplayAnchor::Left),
            named("shade/right", DisplayAnchor::Right),
            named("text/bottom", DisplayAnchor::Bottom),
            named("text/located", DisplayAnchor::BottomLeft),
            named("kind/centre", DisplayAnchor::Center),
        ]
    );
    let plain = load(&pack("0.7", every_target(false))).expect("a pack without the member");
    assert!(
        anchors_of(&plain)
            .iter()
            .all(|(_, anchor)| anchor.is_none()),
        "{:?}",
        anchors_of(&plain)
    );

    for anchor in DisplayAnchor::ALL {
        let read = load(&pack(
            "0.7",
            vec![anchored(colour("probe/left"), json!(anchor.word()))],
        ))
        .unwrap_or_else(|error| panic!("{}: {error}", anchor.word()));
        assert_eq!(
            anchors_of(&read),
            [("probe/left".to_owned(), Some(anchor))],
            "{}",
            anchor.word()
        );
        assert_eq!(DisplayAnchor::from_word(anchor.word()), Some(anchor));
    }

    let mut checked = anchored(
        template("mark/top", region(560, 300, 160, 120)),
        json!("top"),
    );
    checked["color_check"] = json!({"region": region(600, 340, 20, 20), "expected": [1, 2, 3],
                                    "display_anchor": "center"});
    let older = load(&pack(
        "0.6",
        vec![checked, anchored(colour("probe/left"), json!("left"))],
    ))
    .expect("a pack of schema 0.6 with anchors");
    assert_eq!(
        anchors_of(&older),
        [
            named("mark/top", DisplayAnchor::Top),
            named("mark/top.color_check", DisplayAnchor::Center),
            named("probe/left", DisplayAnchor::Left),
        ]
    );
}

#[test]
fn s4b_the_pack_reader_refuses_any_other_word_and_the_member_beside_no_box_of_its_own() {
    let at = |pointer: &str, reason| (pointer.to_owned(), reason);
    for (word, reason) in [
        (json!("middle"), ResourceDeclarationReason::InvalidValue),
        (json!("Top"), ResourceDeclarationReason::InvalidValue),
        (json!(7), ResourceDeclarationReason::InvalidType),
        (Value::Null, ResourceDeclarationReason::InvalidType),
    ] {
        assert_eq!(
            refusal(&pack(
                "0.7",
                vec![anchored(colour("probe/left"), word.clone())]
            )),
            at("/targets/0/display_anchor", reason),
            "{word}"
        );
    }

    let relative = json!({"mode": "template_relative", "anchor_target_id": "mark/top",
                          "offset": {"x": 0, "y": 0}, "width": 20, "height": 20});
    let between = json!({"mode": "between_templates",
                         "left": {"anchor_target_id": "mark/left", "inset": 2},
                         "right": {"anchor_target_id": "mark/right", "inset": 2},
                         "top": {"from": "left", "offset": 0}, "height": 20, "min_width": 10});
    let mut relative_check = template("mark/top", region(560, 300, 160, 120));
    relative_check["color_check"] = json!({"region": relative.clone(), "expected": [1, 2, 3],
                                           "display_anchor": "top"});
    let mut clicked = template("mark/top", region(560, 300, 160, 120));
    clicked["click"] = json!({"x": 560, "y": 300, "width": 20, "height": 20,
                              "display_anchor": "top"});
    for (case, target, pointer, reason) in [
        (
            "a template over the whole frame",
            anchored(template("mark/top", json!("full_frame")), json!("top")),
            "/targets/0/display_anchor",
            ResourceDeclarationReason::UnconsumedField,
        ),
        (
            "a text area relative to a match",
            anchored(text("text/beside", relative), json!("top")),
            "/targets/0/display_anchor",
            ResourceDeclarationReason::UnconsumedField,
        ),
        (
            "a text area between two templates",
            anchored(text("text/between", between), json!("top")),
            "/targets/0/display_anchor",
            ResourceDeclarationReason::UnconsumedField,
        ),
        (
            "a colour check relative to its template",
            relative_check,
            "/targets/0/color_check/display_anchor",
            ResourceDeclarationReason::UnconsumedField,
        ),
        (
            "a click-only target",
            json!({"type": "click_only", "id": "tap", "click": region(0, 0, 20, 20),
                   "display_anchor": "top"}),
            "/targets/0/display_anchor",
            ResourceDeclarationReason::UnknownField,
        ),
        (
            "a check",
            json!({"type": "composite", "id": "check/both", "mode": "all_of",
                   "members": ["a", "b"], "display_anchor": "top"}),
            "/targets/0/display_anchor",
            ResourceDeclarationReason::UnknownField,
        ),
        (
            "a target's click",
            clicked,
            "/targets/0/click/display_anchor",
            ResourceDeclarationReason::UnknownField,
        ),
    ] {
        assert_eq!(
            refusal(&pack("0.7", vec![target])),
            at(pointer, reason),
            "{case}"
        );
    }
}
