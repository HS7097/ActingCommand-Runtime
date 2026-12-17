// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor";
// `contracts/display-adapter.md` sections 10 and 11; `package` 51): the recognition pack's reader
// takes `click_display_anchor`, one of the nine anchor words, beside the `click` of a colour, an OCR
// and an NN target, in schema 0.6 and 0.7 alike, and carries it to the target apart from the
// target's own `display_anchor`; a pack without the member reads as before, every click anchor
// none. It refuses a value that is no word and a word outside the nine, the member beside no
// `click`, and the name on a target whose click follows its match or that has no click of its own
// (a template, a click-only target, a colour digest), each at the member.

use crate::*;
use actingcommand_contract::{
    CLICK_DISPLAY_ANCHOR_MEMBER, DisplayAnchor, ResourceDeclarationReason,
};
use serde_json::{Value, json};

const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn region(x: i32, y: i32, width: i32, height: i32) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

fn colour(id: &str) -> Value {
    json!({"type": "color", "id": id, "region": region(100, 300, 20, 20), "expected": [1, 2, 3],
           "click": region(600, 300, 40, 40)})
}

fn text(id: &str) -> Value {
    json!({"type": "ocr", "id": id, "region": region(600, 600, 80, 30), "languages": ["en"],
           "timeout_ms": 1000, "match_mode": "exact", "expected": ["7"], "case_sensitive": false,
           "minimum_confidence": 0.5, "model_ref": "PP-OCRv6_medium",
           "model_sha256": MODEL_SHA256, "click": region(600, 640, 80, 30)})
}

fn kind(id: &str) -> Value {
    json!({"type": "nn", "id": id, "region": region(600, 300, 80, 80),
           "model_ref": "fixture-page-model", "model_sha256": MODEL_SHA256,
           "candidate_labels": ["kind"], "minimum_score": 0.5, "selection": "label",
           "expected_label": "kind", "timeout_ms": 1000, "click": region(600, 400, 40, 40)})
}

/// `target` whose click declares the anchor `word`.
fn clicked(mut target: Value, word: Value) -> Value {
    target[CLICK_DISPLAY_ANCHOR_MEMBER] = word;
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

/// A target's id, its own anchor and its click's.
type Anchors = (String, Option<DisplayAnchor>, Option<DisplayAnchor>);

/// Each target's own anchor and its click's, as the reader parsed them.
fn anchors_of(pack: &RecognitionPack) -> Vec<Anchors> {
    pack.targets
        .iter()
        .map(|target| match target {
            RecognitionTarget::Color(target) => (
                target.id.clone(),
                target.display_anchor,
                target.click_display_anchor,
            ),
            RecognitionTarget::Ocr(target) => (
                target.id.clone(),
                target.display_anchor,
                target.click_display_anchor,
            ),
            RecognitionTarget::Nn(target) => (
                target.id.clone(),
                target.display_anchor,
                target.click_display_anchor,
            ),
            other => panic!("no such target in the fixture: {other:?}"),
        })
        .collect()
}

#[test]
fn s4d_the_pack_reader_takes_a_clicks_own_anchor_beside_it() {
    let mut panel = clicked(colour("panel"), json!("bottom"));
    panel["display_anchor"] = json!("top");
    let targets = vec![
        panel,
        clicked(text("text/count"), json!("right")),
        clicked(kind("kind/centre"), json!("bottom_left")),
    ];
    for schema in ["0.6", "0.7"] {
        let targets = if schema == "0.6" {
            targets[..1].to_vec()
        } else {
            targets.clone()
        };
        let read = load(&pack(schema, targets)).unwrap_or_else(|error| panic!("{schema}: {error}"));
        let expected = [
            (
                "panel".to_owned(),
                Some(DisplayAnchor::Top),
                Some(DisplayAnchor::Bottom),
            ),
            ("text/count".to_owned(), None, Some(DisplayAnchor::Right)),
            (
                "kind/centre".to_owned(),
                None,
                Some(DisplayAnchor::BottomLeft),
            ),
        ];
        let expected = if schema == "0.6" {
            &expected[..1]
        } else {
            &expected[..]
        };
        assert_eq!(anchors_of(&read), expected, "{schema}");
    }
    let plain = load(&pack(
        "0.7",
        vec![colour("panel"), text("text/count"), kind("kind/centre")],
    ))
    .expect("a pack without the member");
    assert!(
        anchors_of(&plain)
            .iter()
            .all(|(_, own, click)| own.is_none() && click.is_none()),
        "{:?}",
        anchors_of(&plain)
    );
    for anchor in DisplayAnchor::ALL {
        let read = load(&pack(
            "0.7",
            vec![clicked(colour("panel"), json!(anchor.word()))],
        ))
        .unwrap_or_else(|error| panic!("{}: {error}", anchor.word()));
        assert_eq!(
            anchors_of(&read),
            [("panel".to_owned(), None, Some(anchor))],
            "{}",
            anchor.word()
        );
    }
}

#[test]
fn s4d_the_pack_reader_refuses_a_clicks_anchor_of_any_other_word_or_beside_no_click() {
    let at = |pointer: &str, reason| (pointer.to_owned(), reason);
    for (word, reason) in [
        (json!("middle"), ResourceDeclarationReason::InvalidValue),
        (json!(7), ResourceDeclarationReason::InvalidType),
        (Value::Null, ResourceDeclarationReason::InvalidType),
    ] {
        assert_eq!(
            refusal(&pack("0.7", vec![clicked(colour("panel"), word.clone())])),
            at("/targets/0/click_display_anchor", reason),
            "{word}"
        );
    }
    let mut unclicked = clicked(colour("panel"), json!("top"));
    unclicked["click"] = Value::Null;
    let template = json!({"type": "template", "id": "mark/top", "template_path": "mark.png",
                          "region": region(560, 300, 160, 120),
                          "click": region(560, 300, 20, 20)});
    let digest = json!({"type": "color_digest", "id": "shade/right",
                        "region": region(1100, 300, 40, 40), "algorithm": "color_digest.v1",
                        "columns": 2, "rows": 2, "cells": "000000000000000000000000",
                        "max_mean_milli": 100});
    for (case, target, reason) in [
        (
            "a null click",
            unclicked,
            ResourceDeclarationReason::UnconsumedField,
        ),
        (
            "a template, whose click follows its match",
            clicked(template, json!("top")),
            ResourceDeclarationReason::UnknownField,
        ),
        (
            "a click-only target",
            clicked(
                json!({"type": "click_only", "id": "tap", "click": region(0, 0, 20, 20)}),
                json!("top"),
            ),
            ResourceDeclarationReason::UnknownField,
        ),
        (
            "a colour digest",
            clicked(digest, json!("top")),
            ResourceDeclarationReason::UnknownField,
        ),
    ] {
        assert_eq!(
            refusal(&pack("0.7", vec![target])),
            at("/targets/0/click_display_anchor", reason),
            "{case}"
        );
    }
}
