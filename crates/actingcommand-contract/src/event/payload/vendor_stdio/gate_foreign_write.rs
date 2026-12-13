// SPDX-License-Identifier: AGPL-3.0-only

//! FOREIGN-WRITE (the coordinator's ruling of 2026-12-13, FW6 and FW8): the vendor stdio facts
//! keep their shape and their vocabulary. A record a Runtime before FOREIGN-WRITE wrote (the
//! per-call redirect's steps: the saved and capture descriptors, `_dup2`, the capture files'
//! unlink) still reads and validates, writes back the same, and found no sink moved. A record of
//! FOREIGN-WRITE's shape (a load's steps on the two standard slots, then the close's check of the
//! sink) reads back the same, and its check answers whether the sink moved.

use crate::{
    StdioApi, StdioFact, StdioFileIdentity, StdioNativeError, StdioPhase, StdioReference,
    StdioReferenceFact, StdioStep, StdioUnknown, VendorStdioFacts,
};
use serde_json::json;

/// A record of the per-call redirect, as a Runtime before FOREIGN-WRITE wrote it.
fn per_call_redirect_record() -> serde_json::Value {
    json!({
        "process_id": 4100,
        "process_created_filetime": {"known": 1000},
        "started_filetime": 1001,
        "steps": [
            {
                "phase": "acquire",
                "api": "dup",
                "target": "saved_stdout",
                "source": "stdout",
                "completed_filetime": 1002,
                "returned": 3,
                "error": null,
                "before": null,
                "after": {
                    "reference": "saved_stdout",
                    "observed_filetime": 1002,
                    "fd": 3,
                    "handle": {"known": 300},
                    "metadata_from": "saved_stdout",
                    "flags": {"known": 0},
                    "file_identity": {"unknown": "invalid"}
                },
                "related": null
            },
            {
                "phase": "restore",
                "api": "dup2",
                "target": "stdout",
                "source": "saved_stdout",
                "completed_filetime": 1003,
                "returned": 0,
                "error": null,
                "before": null,
                "after": null,
                "related": null,
                "target_retirement": "closed_before_replacement"
            },
            {
                "phase": "close",
                "api": "unlink",
                "target": "capture_stdout",
                "source": null,
                "completed_filetime": 1004,
                "returned": 0,
                "error": null,
                "before": null,
                "after": null,
                "related": null
            }
        ],
        "dropped_count": 0,
        "paths": [
            {"reference": "capture_stdout", "path_utf16": [67, 58, 92], "removal": "removed"}
        ]
    })
}

fn file(byte: u8) -> StdioFact<StdioFileIdentity> {
    StdioFact::Known(StdioFileIdentity {
        volume_serial: 7,
        file_id: [byte; 16],
    })
}

/// The sink's write handle `handle` on the file `byte`, as an observation through its descriptor.
fn sink(observed: u64, handle: u64, byte: u8) -> StdioReferenceFact {
    StdioReferenceFact {
        reference: StdioReference::CaptureStdout,
        observed_filetime: observed,
        fd: Some(5),
        handle: StdioFact::Known(handle),
        metadata_from: Some(StdioReference::CaptureStdout),
        flags: StdioFact::Known(0),
        file_identity: file(byte),
    }
}

fn step(
    phase: StdioPhase,
    api: StdioApi,
    target: StdioReference,
    source: Option<StdioReference>,
    returned: i64,
) -> StdioStep {
    StdioStep {
        phase,
        api,
        target,
        source,
        completed_filetime: 2001,
        returned,
        error: None,
        before: None,
        after: None,
        related: None,
        target_retirement: None,
    }
}

/// A record of FOREIGN-WRITE's shape: the load read both slots, pointed both at the sink (its
/// handle 0x2c0 on file 1) and gave both back; the close's check found the sink's handle `now`.
fn sink_record(now: StdioReferenceFact) -> VendorStdioFacts {
    let slots = [StdioReference::Win32Stdout, StdioReference::Win32Stderr];
    let loaded = sink(2000, 0x2c0, 1);
    let mut steps = Vec::new();
    for slot in slots {
        steps.push(step(
            StdioPhase::Acquire,
            StdioApi::GetStdHandle,
            slot,
            None,
            0x40,
        ));
    }
    for slot in slots {
        let mut handle = step(
            StdioPhase::Install,
            StdioApi::GetOsfhandle,
            StdioReference::CaptureStdout,
            None,
            0x2c0,
        );
        handle.after = Some(loaded.clone());
        steps.push(handle);
        let mut pointed = step(
            StdioPhase::Install,
            StdioApi::SetStdHandle,
            slot,
            Some(StdioReference::CaptureStdout),
            1,
        );
        pointed.after = Some(StdioReferenceFact {
            reference: slot,
            fd: None,
            ..loaded.clone()
        });
        steps.push(pointed);
    }
    for slot in slots {
        steps.push(step(
            StdioPhase::Restore,
            StdioApi::SetStdHandle,
            slot,
            Some(slot),
            1,
        ));
    }
    let mut check = step(
        StdioPhase::Close,
        StdioApi::GetOsfhandle,
        StdioReference::CaptureStdout,
        None,
        0x2c0,
    );
    check.after = Some(now);
    check.related = Some(loaded);
    steps.push(check);
    VendorStdioFacts {
        process_id: 4100,
        process_created_filetime: StdioFact::Known(1000),
        started_filetime: 1001,
        steps,
        dropped_count: 0,
        paths: Vec::new(),
        restart_manager: None,
    }
}

/// FW8: a record the per-call redirect wrote reads, validates and writes back as it was, and
/// found no sink moved.
#[test]
fn foreign_write_fw8_a_record_of_the_per_call_redirect_reads_as_before_and_found_no_sink_moved() {
    let record = per_call_redirect_record();
    let facts: VendorStdioFacts =
        serde_json::from_value(record.clone()).expect("an old record reads");
    facts.validate().expect("an old record is valid");
    assert!(!facts.sink_moved(), "an old record holds no close check");
    assert_eq!(
        serde_json::to_value(&facts).expect("an old record writes"),
        record,
        "an old record writes back as it was"
    );
}

/// FW6, FW8: a record of FOREIGN-WRITE's shape reads back the same and is valid; its close check
/// found the sink in place when the handle answers with the load's number and file, and moved
/// when the handle names another file or number, no longer answers, or the check failed.
#[test]
fn foreign_write_fw6_the_close_check_answers_whether_the_sink_moved() {
    let in_place = sink_record(sink(3000, 0x2c0, 1));
    in_place
        .validate()
        .expect("a record of the new shape is valid");
    let wire = serde_json::to_value(&in_place).expect("the new shape writes");
    let read: VendorStdioFacts = serde_json::from_value(wire).expect("the new shape reads");
    assert_eq!(read, in_place, "the new shape reads back the same");
    assert!(
        !in_place.sink_moved(),
        "the load's handle is still the sink"
    );

    assert!(
        sink_record(sink(3000, 0x2c0, 2)).sink_moved(),
        "the load's handle number now names another file"
    );
    assert!(
        sink_record(sink(3000, 0x2c4, 1)).sink_moved(),
        "the sink's descriptor owns another handle"
    );
    let closed = StdioNativeError::Win32 { code: 6 };
    assert!(
        sink_record(StdioReferenceFact {
            flags: StdioFact::Unknown(StdioUnknown::QueryFailed(closed.clone())),
            file_identity: StdioFact::Unknown(StdioUnknown::HandleUnavailable(closed)),
            ..sink(3000, 0x2c0, 1)
        })
        .sink_moved(),
        "the handle no longer answers"
    );
    let mut failed = sink_record(sink(3000, 0x2c0, 1));
    let check = failed.steps.last_mut().expect("the close check");
    check.error = Some(StdioNativeError::Crt {
        errno: Ok(9),
        dos_errno: Ok(6),
    });
    assert!(failed.sink_moved(), "the check failed");
}
