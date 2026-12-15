// SPDX-License-Identifier: AGPL-3.0-only

// The reader of an official OCR region (`validate_ocr_region_evidence`) and a region between two
// templates (ledger revision 15; `contracts/ocr-fields.md`, "A region between two templates"):
// each shape recognition writes is taken (read, an anchor missing, too narrow, overflowing, out of
// the frame) and each evidence that disagrees with itself is refused. A 100 x 40 frame; the left
// anchor's box (10, 10, 8, 8), the right one's (60, 10, 8, 8).

use super::*;

fn anchor(x: i32, passed: bool) -> Value {
    json!({"rect": {"x": x, "y": 10, "width": 8, "height": 8}, "raw_score": 0.95,
           "score": if passed {0.95} else {0.5}, "threshold": 0.9, "passed": passed})
}

/// A region read between the anchors: from 20 to 57, 12 tall from 9.
fn read() -> Value {
    json!({
        "frame_width": 100, "frame_height": 40,
        "anchor_target_id": null, "anchor_match": null, "offset": null,
        "width": 37, "height": 12,
        "roi": {"x": 20, "y": 9, "width": 37, "height": 12}, "unresolved": null,
        "between": {
            "left": {"anchor_target_id": "icon/left", "anchor_match": anchor(10, true),
                     "inset": 2},
            "right": {"anchor_target_id": "icon/right", "anchor_match": anchor(60, true),
                      "inset": 3},
            "top_from": "right", "top_offset": -1, "min_width": 10
        }
    })
}

/// A region not read for `reason`: no rectangle, the declared least width and height.
fn not_read(reason: &str) -> Value {
    let mut region = read();
    region["roi"] = Value::Null;
    region["width"] = json!(10);
    region["unresolved"] = json!(reason);
    region
}

fn holds(region: &Value) -> bool {
    let region: actingcommand_contract::OcrRegionEvidence =
        serde_json::from_value(region.clone()).expect("region evidence");
    validate_ocr_region_evidence(&region).is_ok()
}

#[test]
fn between_each_shape_recognition_writes_is_taken() {
    let mut no_left = not_read("anchor_not_matched");
    no_left["between"]["left"]["anchor_match"] = anchor(10, false);
    let mut no_right = not_read("anchor_not_matched");
    no_right["between"]["right"]["anchor_match"] = anchor(60, false);
    let mut out_of_frame = read();
    out_of_frame["roi"]["y"] = json!(35);
    out_of_frame["unresolved"] = json!("out_of_frame");
    for (case, region) in [
        ("read", read()),
        ("no left anchor", no_left),
        ("no right anchor", no_right),
        ("too narrow", not_read("region_too_narrow")),
        ("overflowing", not_read("coordinate_overflow")),
        ("out of the frame", out_of_frame),
    ] {
        assert!(holds(&region), "{case}: {region}");
    }
}

#[test]
fn between_evidence_that_disagrees_with_itself_is_refused() {
    let changed = |change: &dyn Fn(&mut Value)| {
        let mut region = read();
        change(&mut region);
        region
    };
    let cases: [(&str, Value); 13] = [
        (
            "a single anchor too",
            changed(&|region: &mut Value| region["anchor_target_id"] = json!("icon/left")),
        ),
        (
            "an offset too",
            changed(&|region: &mut Value| region["offset"] = json!({"x": 0, "y": 0})),
        ),
        (
            "left of the left anchor",
            changed(&|region: &mut Value| region["roi"]["x"] = json!(5)),
        ),
        (
            "past the right anchor",
            changed(&|region: &mut Value| {
                region["roi"]["width"] = json!(50);
                region["width"] = json!(50);
            }),
        ),
        (
            "a size other than the evidence's",
            changed(&|region: &mut Value| region["width"] = json!(36)),
        ),
        (
            "in the frame and called out of it",
            changed(&|region: &mut Value| region["unresolved"] = json!("out_of_frame")),
        ),
        (
            "too narrow with a region",
            changed(&|region: &mut Value| region["unresolved"] = json!("region_too_narrow")),
        ),
        (
            "one anchor on both sides",
            changed(&|region: &mut Value| {
                region["between"]["right"]["anchor_target_id"] = json!("icon/left");
            }),
        ),
        (
            "no least width",
            changed(&|region: &mut Value| region["between"]["min_width"] = json!(0)),
        ),
        (
            "a negative inset",
            changed(&|region: &mut Value| region["between"]["left"]["inset"] = json!(-1)),
        ),
        (
            "an anchor passed below its bar",
            changed(&|region: &mut Value| {
                region["between"]["left"]["anchor_match"]["score"] = json!(0.5);
            }),
        ),
        (
            "an anchor out of the frame",
            changed(&|region: &mut Value| {
                region["between"]["right"]["anchor_match"]["rect"]["x"] = json!(95);
            }),
        ),
        (
            "both anchors passed and called missing",
            not_read("anchor_not_matched"),
        ),
    ];
    for (case, region) in cases {
        assert!(!holds(&region), "{case}: {region}");
    }
    let mut missing_and_narrow = not_read("region_too_narrow");
    missing_and_narrow["between"]["left"]["anchor_match"] = anchor(10, false);
    assert!(
        !holds(&missing_and_narrow),
        "an anchor missing, called too narrow"
    );
}
