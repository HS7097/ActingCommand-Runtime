// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #531 (since 0.12.205; contracts/performance-timing-signals.md, "The parts of an
// acquisition"): what a capture measures of its own parts raises no revision of the ledger: a
// `capture.completed` stays the record revision 21 reads.
// - ct_c1: a completed capture is written byte for byte as before, and reads back to the same bytes.
// - ct_c2: the record's shape is closed: one that names the parts does not decode, so none may be
//   written without a new revision.
// The numbers are made up.

use super::sh1::{read_back, with, written};
use super::*;
use serde_json::{Value, json};

/// A completed capture as the build before 0.12.205 wrote it.
const COMPLETED: &str = r#"{"family":"capture","payload":{"kind":"completed","data":{"action":"capture.observe","effect_disposition":"performed","frame_width":1280,"frame_height":720,"capture_acquire_us":38000,"audit":{}}}}"#;

fn stored() -> Value {
    serde_json::from_str(COMPLETED).expect("a JSON record")
}

#[test]
fn ct_c1_a_completed_capture_keeps_its_bytes() {
    let record = written(
        CapturePayloadDraft::completed_with_capture_acquire(
            EventAction::CaptureObserve,
            EffectDisposition::Performed,
            1280,
            720,
            Some(38_000),
            AuditInput::new(),
        )
        .into(),
    );
    for record in [record, stored()] {
        assert_eq!(
            serde_json::to_string(&read_back(&record)).expect("the record encodes"),
            COMPLETED
        );
    }
}

#[test]
fn ct_c2_a_completed_capture_that_names_its_parts_does_not_decode() {
    let timed = with(stored(), "capture_timing", json!({ "decode_us": 41_000 }));
    assert!(serde_json::from_value::<EventPayload>(timed).is_err());
}
