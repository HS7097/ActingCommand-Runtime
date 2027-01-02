// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R2 (`contracts/ledger-observer.md` §11.12): what a whole opening makes of the
// retention records of a ledger without its reclaimed ones, and what its reports say of it. The
// readers themselves are `sqlite/gate_285_r2.rs`.
// - (p) a root with an evicted frame, a frame that stays and one whose eviction has no outcome yet;
//   then the observations between them are reclaimed, those of the evicted frame among them, one of
//   which its eviction names as its success. The frame view and every record's eviction proofs and
//   availabilities are what they were while every record was there and each was checked.
// - (q) `actingledger`'s open report says nothing of a ledger with every record, says why the
//   retention records were not checked once some are reclaimed, and of how many segments nothing is
//   known; its export says the same.
//
// Real formal SQLite roots with their ArtifactStore, built by the fixture of `missing_material.rs`.

use super::missing_material::{admit, capture, formal_root, material_store};
use super::*;
use crate::global::retention::full_frame_view;
use actingcommand_contract::MonitorPayloadDraft;
use actingcommand_ledger_forensics::{ForensicCommand, ForensicOutput, ForensicRequest, run};
use actingcommand_runtime_database::DatabaseLocation;
use std::collections::BTreeSet;

const AT_MS: u64 = 1_752_147_200_000;
const DAY_MS: u64 = 86_400_000;

/// Appends `count` observations that name no frame: what a monitor asked for.
fn observe(ledger: &GlobalLedger, count: usize) {
    for _ in 0..count {
        let draft = EventDraft::new(
            event_id(),
            AT_MS,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            EventLinksDraft::default(),
            MonitorPayloadDraft::requested(AuditInput::new()).into(),
        )
        .sanitize(&Sha256SecretFingerprinter::new(b"gate-285-r2-frames").expect("fingerprinter"))
        .expect("an observation");
        ledger.append(draft).expect("the observation is appended");
    }
}

/// The whole opening of a closed root, which reads no frame.
fn evidence(root: &Path) -> GlobalLedgerEvidence {
    GlobalLedger::open_evidence(
        GlobalLedgerEvidenceConfig::new(root).sqlite_material_not_read(),
        |_| None,
    )
    .expect("the evidence")
}

#[test]
fn r2_p_frames_are_classed_as_before_the_observations_between_them_were_reclaimed() {
    let root = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(root.path());
    let artifacts = material_store(root.path());
    observe(&ledger, 2);
    let evicted = capture(&ledger, &artifacts, b"frame evicted with its proof");
    ledger
        .finish_artifact_eviction(admit(&ledger, &artifacts, &evicted))
        .expect("recorded deletion");
    observe(&ledger, 3);
    let kept = capture(&ledger, &artifacts, b"frame that stays");
    observe(&ledger, 3);
    let pending = capture(&ledger, &artifacts, b"frame of a pending eviction");
    // The intent is the head; its outcome never comes.
    drop(admit(&ledger, &artifacts, &pending));
    ledger.close().expect("close with a pending intent");

    // With every record there, each is checked against those before it.
    let now = kept.reference.created_at_unix_ms + 2 * DAY_MS;
    let switches = FrameRetentionSwitches::default();
    let before = evidence(root.path());
    assert_eq!(before.read_extent().retention_unchecked, None);
    let view = before
        .frame_retention_view(now, switches)
        .expect("the frame view");
    let [frame] = view.frames.as_slice() else {
        panic!("the frames without an eviction: {view:?}");
    };
    assert_eq!(
        (frame.reference.artifact_id, frame.class),
        (kept.reference.artifact_id, FrameRetentionClass::Default)
    );
    let proven = before
        .events()
        .iter()
        .flat_map(PersistedEvent::artifact_evictions)
        .map(|proof| proof.identity.artifact.artifact_id)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        proven,
        BTreeSet::from([evicted.reference.artifact_id, pending.reference.artifact_id])
    );

    // The observations, but for those of a frame whose file is there.
    let there = [kept.reference.frame_id, pending.reference.frame_id];
    let gone = before
        .events()
        .iter()
        .filter(|event| {
            matches!(
                event.event_type(),
                EventType::MonitorProbeRequested
                    | EventType::ArtifactCreated
                    | EventType::CaptureCompleted
            ) && !there.contains(&event.links().frame_id().copied())
        })
        .map(PersistedEvent::sequence)
        .collect::<Vec<_>>();
    assert_eq!(
        gone.len(),
        8 + 2,
        "the monitor's and the evicted frame's: {gone:?}"
    );
    reclaim_for_test(&database, &gone, ReclaimForTest::Reclaimed).expect("reclaim them");

    let after = evidence(root.path());
    assert_eq!(
        after.read_extent().retention_unchecked,
        Some(LedgerRetentionUnchecked::RecordsReclaimed)
    );
    let left = before
        .events()
        .iter()
        .filter(|event| !gone.contains(&event.sequence()))
        .collect::<Vec<_>>();
    assert_eq!(after.events().len(), left.len());
    let availabilities = |event: &PersistedEvent| {
        event
            .artifacts()
            .iter()
            .map(|artifact| artifact.availability().clone())
            .collect::<Vec<_>>()
    };
    for (record, was) in after.events().iter().zip(left) {
        assert_eq!(record.sequence(), was.sequence());
        assert_eq!(
            record.artifact_evictions(),
            was.artifact_evictions(),
            "the proofs of record {}",
            was.sequence()
        );
        assert_eq!(
            availabilities(record),
            availabilities(was),
            "the availabilities of record {}",
            was.sequence()
        );
    }
    assert_eq!(
        after
            .frame_retention_view(now, switches)
            .expect("the frame view"),
        view
    );
    // And the one `verify --frame-query` builds.
    assert_eq!(
        full_frame_view(after.events(), now, switches, &mut |_| Ok(()))
            .expect("the full frame view"),
        view
    );
}

/// What `actingledger`'s open report says under `key`, `None` when it leaves it out.
fn opened(root: &Path, key: &str) -> Option<Value> {
    let ForensicOutput::Machine(report) =
        run(ForensicRequest::new(root, ForensicCommand::Open)).expect("the open report")
    else {
        panic!("a machine report");
    };
    let report = serde_json::to_value(&report).expect("report JSON");
    assert_eq!(report["command"], "open", "{report}");
    report["data"].get(key).cloned()
}

#[test]
fn r2_q_the_forensic_reports_say_what_reclaimed_records_left_untold_and_unchecked() {
    let root = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(root.path());
    observe(&ledger, 12);
    ledger.close().expect("close the writer");
    let (segments, unchecked) = ("reclaimed_unreadable_segments", "retention_unchecked");
    assert_eq!(opened(root.path(), segments), None);
    assert_eq!(opened(root.path(), unchecked), None);

    reclaim_for_test(&database, &[3, 4], ReclaimForTest::Reclaimed).expect("reclaim two");
    let why = Some(Value::from("records_reclaimed"));
    assert_eq!(opened(root.path(), segments), None);
    assert_eq!(opened(root.path(), unchecked), why);

    database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the shared connection")
        .execute_batch("UPDATE ledger_reclaimed SET integrity_tag='changed'")
        .expect("damage the row");
    assert_eq!(opened(root.path(), segments), Some(Value::from(1)));
    assert_eq!(opened(root.path(), unchecked), why);
    let ForensicOutput::Human(export) =
        run(ForensicRequest::new(root.path(), ForensicCommand::Export)).expect("the export")
    else {
        panic!("human export");
    };
    for line in [
        "reclaimed_unreadable_segments: 1",
        "retention_unchecked: records_reclaimed",
    ] {
        assert!(export.lines().any(|said| said == line), "{line}");
    }
}
