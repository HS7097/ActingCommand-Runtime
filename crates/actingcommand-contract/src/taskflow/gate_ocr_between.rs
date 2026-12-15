// SPDX-License-Identifier: AGPL-3.0-only

// The region evidence of an OCR region between two templates (`contracts/ocr-fields.md`, "A
// region between two templates"; `contracts/component-interfaces.md`, the `ledger` row of
// revision 15): the optional member `between` with both anchors, the reason `region_too_narrow`,
// and a record without them read and written byte for byte as before. And the page projection's
// privacy, which counts a target that shares either of the two anchors as related.

use super::*;
use crate::page_projection::{Privacy, ProjectionCatalog, VerifiedProjectionMetadata};
use serde_json::{Value, json};

// Scores a 32-bit float holds exactly, so that a value written back compares equal.
fn anchor(x: i32, passed: bool) -> Value {
    json!({"rect": {"x": x, "y": 10, "width": 8, "height": 8}, "raw_score": 0.875,
           "score": 0.875, "threshold": 0.75, "passed": passed})
}

// A region read between `icon/left` (8 wide at x 10) and `icon/right` (at x 60): its left bound
// 10 + 8 + 2, its right bound 60 - 3, its top the right anchor's 10 - 1.
fn between_region(unresolved: Value, roi: Value) -> Value {
    json!({
        "frame_width": 100, "frame_height": 40,
        "anchor_target_id": null, "anchor_match": null, "offset": null,
        "width": 37, "height": 12, "roi": roi, "unresolved": unresolved,
        "between": {
            "left": {"anchor_target_id": "icon/left", "anchor_match": anchor(10, true),
                     "inset": 2},
            "right": {"anchor_target_id": "icon/right", "anchor_match": anchor(60, true),
                      "inset": 3},
            "top_from": "right", "top_offset": -1, "min_width": 4
        }
    })
}

#[test]
fn between_evidence_round_trips_and_names_both_anchors() {
    let value = between_region(
        Value::Null,
        json!({"x": 20, "y": 9, "width": 37, "height": 12}),
    );
    let evidence: OcrRegionEvidence = serde_json::from_value(value.clone()).expect("reads");
    let between = evidence.between.as_ref().expect("between");
    assert_eq!(between.left.anchor_target_id, "icon/left");
    assert_eq!(between.right.anchor_match.rect.x, 60);
    assert_eq!(between.top_from, OcrBetweenSide::Right);
    assert_eq!((between.left.inset, between.right.inset), (2, 3));
    assert_eq!((between.top_offset, between.min_width), (-1, 4));
    assert_eq!(evidence.anchor_target_id, None);
    assert_eq!(serde_json::to_value(&evidence).expect("writes"), value);

    let mut unknown = value.clone();
    unknown["between"]["left"]["edge"] = json!("right");
    assert!(serde_json::from_value::<OcrRegionEvidence>(unknown).is_err());
    let mut side = value;
    side["between"]["top_from"] = json!("middle");
    assert!(serde_json::from_value::<OcrRegionEvidence>(side).is_err());
}

#[test]
fn between_the_word_region_too_narrow_reads_and_writes() {
    let value = between_region(json!("region_too_narrow"), Value::Null);
    let evidence: OcrRegionEvidence = serde_json::from_value(value.clone()).expect("reads");
    assert_eq!(
        evidence.unresolved,
        Some(OcrRegionUnresolvedReason::RegionTooNarrow)
    );
    assert_eq!(evidence.roi, None);
    assert_eq!(serde_json::to_value(&evidence).expect("writes"), value);
    let mut not_matched = between_region(json!("anchor_not_matched"), Value::Null);
    not_matched["between"]["left"]["anchor_match"]["passed"] = json!(false);
    let evidence: OcrRegionEvidence = serde_json::from_value(not_matched).expect("reads");
    assert_eq!(
        evidence.unresolved,
        Some(OcrRegionUnresolvedReason::AnchorNotMatched)
    );
}

// A record of revision 14, of a fixed region and of a region beside one anchor, reads and is
// written again byte for byte, with no `between`.
#[test]
fn between_a_record_without_it_keeps_its_bytes() {
    for text in [
        r#"{"frame_width":100,"frame_height":40,"anchor_target_id":null,"anchor_match":null,"offset":null,"width":20,"height":8,"roi":{"x":1,"y":2,"width":20,"height":8},"unresolved":null}"#,
        r#"{"frame_width":100,"frame_height":40,"anchor_target_id":"icon/left","anchor_match":{"rect":{"x":10,"y":10,"width":8,"height":8},"raw_score":0.5,"score":0.5,"threshold":0.75,"passed":false},"offset":{"x":10,"y":0},"width":20,"height":8,"roi":null,"unresolved":"anchor_not_matched"}"#,
    ] {
        let evidence: OcrRegionEvidence = serde_json::from_str(text).expect("reads");
        assert_eq!(evidence.between, None);
        assert_eq!(serde_json::to_string(&evidence).expect("writes"), text);
    }
}

// A personal field read between two anchors makes every OCR target that shares either anchor
// personal, as one that shares a single anchor does; a target of neither anchor stays public.
#[test]
fn between_a_personal_target_makes_the_targets_of_either_anchor_personal() {
    let between = json!({"mode": "between_templates",
        "left": {"anchor_target_id": "icon/left", "inset": 0},
        "right": {"anchor_target_id": "icon/right", "inset": 0},
        "top": {"from": "left", "offset": 0}, "height": 8, "min_width": 1});
    let beside = |anchor: &str| {
        json!({"mode": "template_relative", "anchor_target_id": anchor,
               "offset": {"x": 0, "y": 0}, "width": 8, "height": 8})
    };
    let mut references = ProjectionCatalog::from_resources(
        &json!({"coordinate_space": {"width": 100, "height": 40}, "targets": [
            {"id": "icon/left"}, {"id": "icon/right"}, {"id": "icon/other"},
            {"id": "text/between", "type": "ocr", "region": between},
            {"id": "text/left", "type": "ocr", "region": beside("icon/left")},
            {"id": "text/right", "type": "ocr", "region": beside("icon/right")},
            {"id": "text/other", "type": "ocr", "region": beside("icon/other")}
        ]}),
        &json!({"pages": [{"id": "home"}]}),
        &json!({}),
    )
    .expect("catalog");
    references
        .add_operation_fields(&json!({"task_id": "task", "post_admission_ocr": {
            "mode": "fields_v1",
            "fields": [{"id": "count", "target_id": "text/between", "privacy": "personal"}]}}))
        .expect("fields");
    let metadata = VerifiedProjectionMetadata::unannotated(references);
    for target in [
        "text/between",
        "text/left",
        "text/right",
        "icon/left",
        "icon/right",
    ] {
        assert_eq!(
            metadata.target_privacy(target),
            Some(Privacy::Personal),
            "{target}"
        );
    }
    for target in ["text/other", "icon/other"] {
        assert_eq!(
            metadata.target_privacy(target),
            Some(Privacy::Public),
            "{target}"
        );
    }
}
