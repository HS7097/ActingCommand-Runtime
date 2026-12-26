// SPDX-License-Identifier: AGPL-3.0-only

// Ledger revision 19 (contracts/component-interfaces.md, the ledger row of revision 19;
// contracts/task-diagnostic-stream.md, the `target` row): the optional members `color_share` and
// `color_compare` of a target row, shapes and reader only.
// - A row without them is byte for byte the row revision 18 writes, and reads back to itself.
// - A row with either reads back typed and writes the same bytes.
// - A member too many, a member missing, a member of the other measure and an unknown measure are
//   refused, as the row refuses them at its own level.

use super::*;
use serde_json::{Value, json};

/// A page's color row as revision 18 writes it.
const PLAIN: &str = r#"{"index":1,"frame_id":null,"step_action_id":null,"physical_action_id":null,"parent_index":null,"kind":"target","data":{"id":"state/ready","kind":"color","passed":true,"template":null,"color":{"distance":1.5,"max_distance":30.0,"mean":[250,210,60],"expected":[250,210,61],"region":{"x":100,"y":200,"width":40,"height":20}},"source":{"role":"Required","group_index":null,"target_index":0,"target_id":"state/ready","passed":true}}}"#;

const SHARE: &str = r#""color_share":{"region":{"x":100,"y":200,"width":40,"height":20},"pixels":800,"near_pixels":640,"share_milli":800,"min_milli":700,"colors":[[250,210,60],[240,200,50]],"tolerance":16,"median":[251,209,60]}"#;

const LUMA: &str = r#""color_compare":{"measure":"luma","region":{"x":100,"y":200,"width":40,"height":16},"against":{"x":100,"y":180,"width":40,"height":16},"region_median":[200,200,200],"against_median":[161,161,161],"luma_delta":39,"min_delta":20}"#;

const RGB: &str = r#""color_compare":{"measure":"rgb","region":{"x":100,"y":200,"width":40,"height":16},"against":{"x":100,"y":180,"width":40,"height":16},"region_median":[120,90,40],"against_median":[60,45,50],"rgb_delta":[60,45,-10],"expected_delta":[58,45,-12],"tolerance":16}"#;

/// The plain row with `member` written after its last one.
fn with(member: &str) -> String {
    let body = PLAIN
        .strip_suffix("}}")
        .expect("the row closes its data and itself");
    format!("{body},{member}}}}}")
}

fn read(row: &str) -> TaskDiagnosticTargetData {
    let record: TaskDiagnosticRecord = serde_json::from_str(row).expect("the row decodes");
    assert_eq!(
        serde_json::to_string(&record).expect("the row encodes"),
        row
    );
    let TaskDiagnosticPayload::Target(target) = record.payload else {
        panic!("a target row");
    };
    *target
}

fn rect(y: i32, height: i32) -> crate::OcrRegionRect {
    crate::OcrRegionRect {
        x: 100,
        y,
        width: 40,
        height,
    }
}

#[test]
fn color_evidence_c1_a_row_without_the_members_keeps_its_bytes() {
    let target = read(PLAIN);
    assert!(target.color.is_some());
    assert_eq!(target.color_share, None);
    assert_eq!(target.color_compare, None);
}

#[test]
fn color_evidence_c2_a_row_with_either_member_reads_back_typed_and_writes_the_same_bytes() {
    let target = read(&with(SHARE));
    assert_eq!(
        target.color_share.as_deref(),
        Some(&TaskDiagnosticColorShareData {
            region: rect(200, 20),
            pixels: 800,
            near_pixels: 640,
            share_milli: 800,
            min_milli: 700,
            colors: vec![[250, 210, 60], [240, 200, 50]],
            tolerance: 16,
            median: [251, 209, 60],
        })
    );
    assert_eq!(target.color_compare, None);

    let target = read(&with(LUMA));
    assert_eq!(target.color_share, None);
    assert_eq!(
        target.color_compare.as_deref(),
        Some(&TaskDiagnosticColorCompareData::Luma {
            region: rect(200, 16),
            against: rect(180, 16),
            region_median: [200; 3],
            against_median: [161; 3],
            luma_delta: 39,
            min_delta: 20,
        })
    );

    let target = read(&with(RGB));
    assert_eq!(
        target.color_compare.as_deref(),
        Some(&TaskDiagnosticColorCompareData::Rgb {
            region: rect(200, 16),
            against: rect(180, 16),
            region_median: [120, 90, 40],
            against_median: [60, 45, 50],
            rgb_delta: [60, 45, -10],
            expected_delta: [58, 45, -12],
            tolerance: 16,
        })
    );
}

#[test]
fn color_evidence_c3_a_member_too_many_or_too_few_is_refused() {
    let refused = |row: Value, what: &str| {
        assert!(
            serde_json::from_value::<TaskDiagnosticRecord>(row).is_err(),
            "{what} was taken"
        );
    };
    for (member, name, other) in [
        (SHARE, "color_share", ("max_milli", json!(900))),
        (LUMA, "color_compare", ("tolerance", json!(16))),
        (RGB, "color_compare", ("min_delta", json!(20))),
    ] {
        let row: Value = serde_json::from_str(&with(member)).expect("the row is JSON");
        for (added, value) in [("passed", json!(true)), other] {
            let mut row = row.clone();
            row["data"][name][added] = value;
            refused(row, &format!("{name} with {added}"));
        }
        let mut row = row;
        row["data"][name]
            .as_object_mut()
            .expect("the member is an object")
            .remove("region");
        refused(row, &format!("{name} without its region"));
    }
    let mut row: Value = serde_json::from_str(&with(LUMA)).expect("the row is JSON");
    row["data"]["color_compare"]["measure"] = json!("hue");
    refused(row, "an unknown measure");
}
