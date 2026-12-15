// SPDX-License-Identifier: AGPL-3.0-only

// An OCR region between two templates in a page's `forbidden` (`contracts/ocr-fields.md`, "A
// region between two templates"; `contracts/resource-declarations.md`, the page rules): such a
// region that cannot be placed does not pass, whatever the page requires, so a page that forbade
// it would match unseen. It is refused there, directly or as a member of a check, even with both
// anchors required; in `required` and `optional` it is admitted.

use super::*;
use actingcommand_contract::ResourceDeclarationReason;
use actingcommand_recognition_pack::{
    AssetResolver, RecognitionPackResult, load_pack_from_json_str,
};
use serde_json::{Value, json};
use std::sync::Arc;

const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// Holds the two templates; validation never reads their pixels.
#[derive(Debug)]
struct Templates;

impl AssetResolver for Templates {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        match path {
            "left.png" | "right.png" => Ok(Vec::new()),
            _ => Err(RecognitionPackError::fatal("no such fixture asset")),
        }
    }
}

fn evaluator() -> RecognitionEvaluator {
    let anchor = |id: &str, path: &str| {
        json!({"type": "template", "id": id, "template_path": path, "region": "full_frame",
               "threshold": 0.9, "unique": {"margin_milli": 1}})
    };
    let pack = json!({
        "schema_version": "0.7",
        "coordinate_space": {"width": 320, "height": 120},
        "targets": [
            anchor("icon/left", "left.png"),
            anchor("icon/right", "right.png"),
            {"type": "ocr", "id": "text/between",
             "region": {"mode": "between_templates",
                        "left": {"anchor_target_id": "icon/left", "inset": 2},
                        "right": {"anchor_target_id": "icon/right", "inset": 3},
                        "top": {"from": "right", "offset": -1}, "height": 14, "min_width": 10},
             "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
             "expected": ["ALPHA"], "case_sensitive": false, "minimum_confidence": 0.8,
             "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256},
            {"type": "composite", "id": "check/any", "mode": "any_of",
             "members": ["icon/left", "text/between"]}
        ]
    });
    let pack = load_pack_from_json_str(&pack.to_string()).expect("recognition pack");
    RecognitionEvaluator::with_asset_resolver(pack, Arc::new(Templates))
        .expect("recognition evaluator")
}

fn detector(pages: Value) -> PageDetector {
    PageDetector::new(
        serde_json::from_value(json!({"schema_version": "0.6", "pages": pages})).expect("page set"),
    )
    .expect("page detector")
}

#[test]
fn between_in_forbidden_is_refused_directly_or_as_a_check_member() {
    let evaluator = evaluator();
    for forbidden in ["text/between", "check/any"] {
        let error = detector(json!([
            {"id": "neutral/detail", "required": ["icon/left", "icon/right"],
             "forbidden": [forbidden]}
        ]))
        .validate(&evaluator)
        .expect_err("a region between two templates is never forbidden");
        let issue = error.declaration_issue().expect("the refused declaration");
        assert_eq!(issue.field_path, "/pages/0/forbidden/0", "{forbidden}");
        assert_eq!(issue.reason, ResourceDeclarationReason::InvalidValue);
    }

    detector(json!([
        {"id": "neutral/detail", "required": ["icon/left", "icon/right", "text/between"],
         "optional": ["check/any"]}
    ]))
    .validate(&evaluator)
    .expect("a region between two templates is admitted in required and optional");
}
