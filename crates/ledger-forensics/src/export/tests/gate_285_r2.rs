// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R2 (`contracts/ledger-observer.md` §11.12), its gate (q); the others are the ledger
// crate's. `actingledger`'s open report says nothing of a ledger with every record, says why the
// retention records were not checked once some are reclaimed, and of how many segments nothing is
// known once their row cannot be trusted; its export says the same.
//
// The gate is here, not beside the others, because the row of the reclaimed records must be written
// by the build of the ledger that reads it, the one this crate links. The ledger's own unit tests are
// another build, with segments of 64 records, whose rows this one rightly cannot read.
//
// A real formal SQLite root; fixed timestamps, no clock.

use crate::{ForensicCommand, ForensicOutput, ForensicRequest, run};
use actingcommand_contract::{
    AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSeverity, EventSource,
    IdentifierIssuer, MonitorPayloadDraft, OriginModule,
};
use actingcommand_ledger::{
    GlobalLedgerError, LedgerMaintenance, ReclaimForTest, Sha256SecretFingerprinter,
    reclaim_for_test,
};
use actingcommand_runtime_database::{DatabaseLocation, MaintenanceLimits, RuntimeDatabase};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

const AT_MS: u64 = 1_752_147_200_000;

/// A formal root as acsetup leaves it, with `count` observations; its writer is closed.
fn formal_root(root: &Path, count: usize) -> Arc<RuntimeDatabase> {
    let database = Arc::new(
        RuntimeDatabase::open_with_initializer::<GlobalLedgerError>(
            root,
            b"neutral-reclaimed-seed",
            |_| Ok(()),
            |_| Ok(()),
        )
        .expect("runtime database"),
    );
    let limits = MaintenanceLimits::default();
    let maintenance =
        LedgerMaintenance::acquire(root, true, limits, limits.deadline().expect("deadline"))
            .expect("maintenance owner");
    maintenance
        .initialize_empty(&database)
        .expect("formal ledger");
    let ledger = maintenance
        .open_writer(Arc::clone(&database), "neutral-reclaimed".into())
        .expect("formal writer");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let fingerprinter =
        Sha256SecretFingerprinter::new(b"neutral-reclaimed-salt").expect("fingerprinter");
    for _ in 0..count {
        let draft = EventDraft::new(
            ids.mint_event_id().expect("event id"),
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
        .sanitize(&fingerprinter)
        .expect("an observation");
        ledger.append(draft).expect("the observation is appended");
    }
    ledger.close().expect("close the writer");
    database
}

/// What the open report says under `key`, `None` when it leaves it out.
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
    let database = formal_root(root.path(), 12);
    let (segments, unchecked) = ("reclaimed_unreadable_segments", "retention_unchecked");
    assert_eq!(opened(root.path(), segments), None);
    assert_eq!(opened(root.path(), unchecked), None);

    // The row says which two are reclaimed, and it can be read.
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
