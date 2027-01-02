// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #531 (since 0.12.205; `ledger` 22; contracts/performance-timing-signals.md, "The parts of
// an acquisition"; contracts/component-interfaces.md, the ledger row of revision 22): the optional
// member `capture_timing` of a `capture.completed`.
// - ct_c1: a completion whose backend measured no part is byte for byte what revision 21 wrote.
// - ct_c2: one with parts is written as the contract spells it and reads back to the same bytes, each
//   part alone too; 0 is a measured 0.
// - ct_c3: a part of a later revision does not decode, and a timing that names no part, or stands on
//   another record than a completed capture, is refused.
// - ct_c4: the public projection says nothing of it.
// The numbers are made up.

use super::sh1::{read_back, refused, with, written};
use super::*;
use crate::CaptureTiming;
use crate::codes::SanitizationCode;
use serde_json::{Value, json};

/// A completed capture as revision 21 wrote it.
const PLAIN: &str = r#"{"family":"capture","payload":{"kind":"completed","data":{"action":"capture.observe","effect_disposition":"performed","frame_width":1280,"frame_height":720,"capture_acquire_us":38000,"audit":{}}}}"#;

const TIMED: &str = r#"{"family":"capture","payload":{"kind":"completed","data":{"action":"capture.observe","effect_disposition":"performed","frame_width":1280,"frame_height":720,"capture_acquire_us":38000,"capture_timing":{"frame_age_us":950120,"stream_first_frame_us":950000,"decode_us":0,"acib_request_ms":401,"acib_command_ms":977,"child_cpu_us":46000},"audit":{}}}}"#;

const EVERY_PART: CaptureTiming = CaptureTiming {
    frame_age_us: Some(950_120),
    stream_first_frame_us: Some(950_000),
    decode_us: Some(0),
    acib_request_ms: Some(401),
    acib_command_ms: Some(977),
    child_cpu_us: Some(46_000),
};

fn parsed(record: &str) -> Value {
    serde_json::from_str(record).expect("a JSON record")
}

/// `record` decodes, validates and encodes to the same bytes.
fn same_bytes(record: &str) -> EventPayload {
    let payload: EventPayload = serde_json::from_str(record).expect("the record decodes");
    payload.validate().expect("the record validates");
    assert_eq!(
        serde_json::to_string(&payload).expect("the record encodes"),
        record
    );
    payload
}

fn timing_of(payload: &EventPayload) -> Option<CaptureTiming> {
    let EventPayload::Capture(CapturePayload::Completed(completed)) = payload else {
        panic!("a completed capture: {payload:?}");
    };
    completed.capture_timing().copied()
}

fn completed(timing: Option<CaptureTiming>) -> Value {
    written(
        CapturePayloadDraft::completed_with_timing(
            EventAction::CaptureObserve,
            EffectDisposition::Performed,
            1280,
            720,
            Some(38_000),
            timing,
            AuditInput::new(),
        )
        .into(),
    )
}

#[test]
fn ct_c1_a_completion_that_measured_no_part_keeps_its_bytes() {
    assert_eq!(timing_of(&same_bytes(PLAIN)), None);
    for timing in [None, Some(CaptureTiming::default())] {
        assert_eq!(completed(timing), parsed(PLAIN));
    }
}

#[test]
fn ct_c2_a_completion_with_its_parts_reads_back_to_the_same_bytes() {
    assert_eq!(completed(Some(EVERY_PART)), parsed(TIMED));
    assert_eq!(timing_of(&same_bytes(TIMED)), Some(EVERY_PART));
    for part in [
        "frame_age_us",
        "stream_first_frame_us",
        "decode_us",
        "acib_request_ms",
        "acib_command_ms",
        "child_cpu_us",
    ] {
        let alone = with(parsed(PLAIN), "capture_timing", json!({ part: 0 }));
        let timing = timing_of(&read_back(&alone)).expect("its one part");
        assert_eq!(completed(Some(timing)), alone, "{part}");
    }
}

#[test]
fn ct_c3_an_unknown_part_an_empty_timing_and_another_records_timing_are_refused() {
    let unknown = TIMED.replace(r#""decode_us":0"#, r#""decode_us":0,"queue_us":1"#);
    assert!(
        serde_json::from_str::<EventPayload>(&unknown).is_err(),
        "a part of a later revision was taken"
    );

    let mut recognized = parsed(TIMED);
    recognized["family"] = json!("recognition");
    recognized["payload"]["data"]["action"] = json!("recognition.observe");
    recognized["payload"]["data"]
        .as_object_mut()
        .expect("its data")
        .remove("capture_acquire_us");
    for (what, stored) in [
        (
            "a timing that names no part",
            with(parsed(PLAIN), "capture_timing", json!({})),
        ),
        ("a recognition's timing", recognized),
    ] {
        let error = refused(stored);
        assert_eq!(
            (error.code(), error.field()),
            (
                SanitizationCode::InvalidSanitizedPayload.code(),
                "capture_timing"
            ),
            "{what}"
        );
    }
}

#[test]
fn ct_c4_a_public_page_says_nothing_of_the_parts() {
    let public = |record: &str| {
        serde_json::to_value(same_bytes(record).public_projection())
            .expect("the projection encodes")
    };
    assert_eq!(public(TIMED), public(PLAIN));
}
