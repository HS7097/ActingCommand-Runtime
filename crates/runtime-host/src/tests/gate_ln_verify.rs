// SPDX-License-Identifier: AGPL-3.0-only

//! #422 LN-VERIFY (brief rd-1031/brief-ln-verify.md, tests 2 to 5; `contracts/ledger-maintenance.md`,
//! "`verify` of a formal root"): through `RuntimeHost::maintain_ledger`, on a real closed root whose
//! tail (`ledger_observer.open_verify_tail_records`, from the configuration manifest as actingd
//! gives it) is shorter than its history.
//! - The default refuses a damaged head, a damaged tail record and a gap in the sequences, with the
//!   code, operation, category and note link the complete read gives.
//! - The default passes a damaged old record and a damaged page no statement of it reads; `--full`
//!   refuses both, and `--frame-query` still does the complete read.
//! - The default and `--full` report the same `ledger`; the default leaves every file as it was but
//!   the owner journal.
//! - `--full` with another operation is refused before the root is touched, as `--frame-query` is.

use super::gate_375_r3::{UNREAD_INDEX, damage_index_root_page};
use super::*;
use crate::{
    LedgerMaintenanceFailure, LedgerMaintenanceOperation, LedgerMaintenanceReceipt,
    LedgerMaintenanceRequest,
};
use actingcommand_contract::RuntimeConfigManifest;
use actingcommand_runtime_database::{DatabaseLocation, MaintenanceLimits, RuntimeDatabase};

/// The tail of these roots.
const TAIL: u64 = 3;
/// The instance facts a root holds; the first is older than the tail.
const FACTS: u64 = 8;
/// The owner journal in a state root (`contracts/owner-journal.md`).
pub(super) const OWNER_JOURNAL: &str = "owner.lock";

fn fact(index: u64) -> FactRecord {
    FactRecord {
        scope: FactScope::Server {
            server_id: "fixture-server".to_owned(),
        },
        key: format!("env.ln_verify_fixture_{index}"),
        content: FactContent::Inline {
            value: ContractFactValue::Boolean(true),
        },
        observed_at_unix_ms: 1_000,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: "detector.fixture".to_owned(),
        // One observation per fact: a second record under a snapshot id that names an active
        // record is refused (`fact_observation_version_conflict`).
        source_snapshot_id: format!("snapshot:ln-verify-{index}"),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "a".repeat(64),
        invalidate_on: Vec::new(),
    }
}

/// A closed root that a Runtime started on and wrote `FACTS` instance facts to.
pub(super) fn closed_root() -> TempDir {
    let root = TempDir::new().expect("tempdir");
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    for index in 0..FACTS {
        host.publish_fact(fact(index)).expect("publish a fact");
    }
    host.close().expect("close the runtime host");
    root
}

/// The host's configuration with `TAIL` as `ledger_observer.open_verify_tail_records`.
fn tail_config(root: &TempDir) -> RuntimeHostConfig {
    let (_, defaults) =
        actingcommand_runtime_config::DefaultsFile::shipped().expect("the shipped defaults");
    let file = serde_json::json!({"ledger_observer": {"open_verify_tail_records": TAIL}});
    let mut parameters = actingcommand_runtime_config::render_parameters(
        &actingcommand_runtime_config::mechanism_rows(),
        &[],
        &defaults,
        &file,
        &|_| None,
    )
    .expect("every key resolves");
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    config(root).with_config_manifest(RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    })
}

type Answer = Result<LedgerMaintenanceReceipt, LedgerMaintenanceFailure>;

/// `ledger-maintenance verify` of `root`, with these flags.
fn verify(root: &TempDir, full: bool, frame_query: bool) -> Answer {
    RuntimeHost::maintain_ledger(
        tail_config(root),
        LedgerMaintenanceRequest {
            operation: LedgerMaintenanceOperation::Verify,
            backup: None,
            target: None,
            artifact_root: None,
            limits: MaintenanceLimits::default(),
            frame_query,
            full,
        },
    )
}

fn backup_with_limit(root: &TempDir, destination: &Path, max_bytes: u64) -> Answer {
    RuntimeHost::maintain_ledger(
        config(root),
        LedgerMaintenanceRequest {
            operation: LedgerMaintenanceOperation::Backup,
            backup: Some(destination.to_owned()),
            target: None,
            artifact_root: None,
            limits: MaintenanceLimits {
                max_bytes,
                ..MaintenanceLimits::default()
            },
            frame_query: false,
            full: false,
        },
    )
}

/// What a caller reads of a failure: its code, its operation and its category.
pub(super) fn shape(failure: &LedgerMaintenanceFailure) -> (String, Option<String>, String) {
    let outcome = failure.outcome();
    (
        outcome.code().as_str().to_owned(),
        outcome
            .value("operation")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        outcome.category().as_str().to_owned(),
    )
}

/// The newest record's and the first fact's sequence, as the ledger tables store them.
fn stored_sequences(root: &TempDir) -> (i64, i64) {
    let database = RuntimeDatabase::open_existing(root.path(), true).expect("state database");
    let connection = database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("state database connection");
    let head: i64 = connection
        .query_row("SELECT MAX(sequence) FROM ledger_events", [], |row| {
            row.get(0)
        })
        .expect("the newest record");
    let first_fact: i64 = connection
        .query_row(
            "SELECT sequence FROM ledger_events WHERE instr(canonical_record, 'env.ln_verify_fixture_0') > 0 ORDER BY sequence LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("the first fact's row");
    assert!(
        first_fact + i64::try_from(TAIL).expect("the tail") < head,
        "the first fact is older than the tail"
    );
    (head, first_fact)
}

pub(super) fn damage(root: &TempDir, sql: &str) {
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("state database");
    database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("state database connection")
        .execute_batch(sql)
        .expect("damage the fixture");
}

/// The statements that take the row `stored` out of the ledger tables.
fn delete_row(stored: i64) -> String {
    format!(
        "PRAGMA foreign_keys=OFF; DELETE FROM ledger_links WHERE sequence={stored}; DELETE FROM ledger_artifacts WHERE sequence={stored}; DELETE FROM ledger_events WHERE sequence={stored}"
    )
}

/// Every file under `root` with its bytes, but SQLite's own `-wal` and `-shm` sidecars.
pub(super) fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut directories = vec![root.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(&directory).expect("a directory of the root") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                directories.push(path);
                continue;
            }
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if name.ends_with("-wal") || name.ends_with("-shm") {
                continue;
            }
            let bytes = fs::read(&path).expect("a file of the root");
            files.insert(
                path.strip_prefix(root)
                    .expect("a path under the root")
                    .to_path_buf(),
                bytes,
            );
        }
    }
    files
}

/// One damage the default refuses: its label, its SQL for the root's head and first fact, the code
/// and operation it gives, whether the complete read gives the same, and whether the read was under
/// way (the note link of its phases: the keyed meta row is checked before it, as it always was).
struct Damage {
    label: &'static str,
    sql: fn(i64, i64) -> String,
    usage_error: fn(i64, i64) -> Option<&'static str>,
    code: &'static str,
    operation: &'static str,
    same_as_full: bool,
    measured: bool,
}

#[test]
fn ln_verify_t2_the_default_refuses_a_damaged_head_a_damaged_tail_record_and_a_gap() {
    let cases = [
        Damage {
            label: "the keyed meta row",
            usage_error: |_, _| Some("ledger_meta_mismatch"),
            sql: |_, _| "UPDATE ledger_meta SET integrity_tag='ln-verify-invalid-tag'".to_owned(),
            code: "ledger_meta_mismatch",
            operation: "verify_sqlite_head",
            same_as_full: true,
            measured: false,
        },
        Damage {
            label: "the head's record",
            usage_error: |_, _| None,
            sql: |head, _| {
                format!(
                    "UPDATE ledger_events SET canonical_record=CAST('ln-verify-invalid-json' AS BLOB) WHERE sequence={head}"
                )
            },
            code: "corrupt_ledger_record",
            operation: "parse_sqlite_record",
            same_as_full: true,
            measured: true,
        },
        Damage {
            label: "the head row",
            usage_error: |_, _| Some("ledger_record_missing"),
            sql: |head, _| delete_row(head),
            code: "ledger_meta_mismatch",
            operation: "verify_sqlite_head",
            same_as_full: true,
            measured: true,
        },
        Damage {
            label: "a tail record's tag",
            usage_error: |_, _| None,
            sql: |head, _| {
                format!(
                    "UPDATE ledger_events SET integrity_tag='ln-verify-invalid-tag' WHERE sequence={}",
                    head - 1
                )
            },
            code: "ledger_record_mismatch",
            operation: "verify_sqlite_record",
            same_as_full: true,
            measured: true,
        },
        Damage {
            label: "a gap older than the tail",
            usage_error: |head, first_fact| {
                (head - first_fact < 64).then_some("ledger_record_missing")
            },
            sql: |_, first_fact| delete_row(first_fact),
            code: "sequence_discontinuity",
            operation: "recover_sequence",
            same_as_full: false,
            measured: true,
        },
    ];
    for Damage {
        label,
        sql,
        usage_error,
        code,
        operation,
        same_as_full,
        measured,
    } in cases
    {
        let root = closed_root();
        let (head, first_fact) = stored_sequences(&root);
        damage(&root, &sql(head, first_fact));
        let usage = RuntimeHost::ledger_usage(config(&root));
        if let Some(expected) = usage_error(head, first_fact) {
            assert_eq!(usage.expect_err(label).outcome().code().as_str(), expected);
            if expected == "ledger_meta_mismatch" {
                let destinations = TempDir::new().expect("destinations");
                let target = destinations.path().join("untrusted");
                let refused = backup_with_limit(&root, &target, 1)
                    .expect_err("the early refusal needs an authenticated formal head");
                assert_eq!(refused.outcome().code().as_str(), expected);
                assert!(!target.exists());
            }
        } else {
            usage.expect("lengths do not validate record contents or check older history");
        }
        let refused = verify(&root, false, false).expect_err(label);
        let (actual_code, actual_operation, category) = shape(&refused);
        assert_eq!(
            (actual_code.as_str(), actual_operation.as_deref()),
            (code, Some(operation)),
            "{label}"
        );
        let outcome = refused.outcome();
        assert_eq!(
            outcome.causes().iter().any(|link| {
                link.relation().as_str() == "note"
                    && link.outcome().code().as_str() == "ledger_open_measured"
            }),
            measured,
            "{label}: {outcome}"
        );
        let full = verify(&root, true, false).expect_err(label);
        if same_as_full {
            assert_eq!(
                shape(&full),
                (actual_code, actual_operation, category),
                "{label}"
            );
        }
    }
}

#[test]
fn ln_verify_t3_the_default_passes_old_damage_that_full_and_frame_query_refuse() {
    // A damaged old record.
    let root = closed_root();
    let (_, first_fact) = stored_sequences(&root);
    damage(
        &root,
        &format!(
            "UPDATE ledger_events SET integrity_tag='ln-verify-invalid-tag' WHERE sequence={first_fact}"
        ),
    );
    let passed =
        verify(&root, false, false).expect("the default reads no record older than its tail");
    assert_eq!(passed.status, "verified-sqlite-bounded");
    assert!(passed.frame_query.is_none());
    // #285 D2c: the old damage is outside the last record's segment. Its predecessor
    // supplies the anchor; requesting the entire history reaches the damaged record.
    let head = RuntimeHost::ledger_usage(config(&root))
        .expect("the head")
        .ledger
        .head_sequence;
    let tail = RuntimeHost::ledger_archive_plan(config(&root), head - 1, head)
        .expect("an independently checked tail");
    assert_eq!(tail.chain_anchor, "stored-predecessor");
    assert_eq!(tail.record_count, 1);
    assert!(!tail.whole_ledger_verified);
    let refused = RuntimeHost::ledger_archive_plan(config(&root), 0, head)
        .expect_err("the archive plan authenticates the requested rows");
    assert_eq!(refused.outcome().code().as_str(), "ledger_record_mismatch");
    let complete = (
        "ledger_record_mismatch".to_owned(),
        Some("verify_sqlite_record".to_owned()),
    );
    let destinations = TempDir::new().expect("destinations");
    let target = destinations.path().join("backup");
    let refused = backup_with_limit(&root, &target, MaintenanceLimits::default().max_bytes)
        .expect_err("backup within the page limit still checks old records");
    let (code, operation, _) = shape(&refused);
    assert_eq!((code, operation), complete);
    assert!(!target.exists());
    for (flags, full, frame_query) in [("--full", true, false), ("--frame-query", false, true)] {
        let refused = verify(&root, full, frame_query).expect_err(flags);
        let (code, operation, _) = shape(&refused);
        assert_eq!((code, operation), complete, "{flags}");
    }

    // A damaged page no statement of the default reads: the whole-file check is `--full`'s alone.
    let root = closed_root();
    damage_index_root_page(root.path(), UNREAD_INDEX);
    let bytes = RuntimeHost::ledger_usage(config(&root))
        .expect("usage checks neither indexes nor the whole file")
        .database
        .logical_bytes;
    // #285 D2b-II: one byte short refuses before quick_check, but never bypasses the
    // destination rules. At equality the damaged page is still found on the next pass.
    let writer = root.path().join("ledger/writer.lock");
    let before = fs::read(&writer).expect("writer lock");
    for (destination, code) in [
        (root.path().join("overlap"), "maintenance_paths_overlap"),
        (destinations.path().to_owned(), "backup_destination_exists"),
    ] {
        let refused = backup_with_limit(&root, &destination, bytes - 1)
            .expect_err("a bad destination is still refused");
        assert_eq!(refused.outcome().code().as_str(), code);
    }
    let refused = backup_with_limit(&root, &target, bytes - 1).expect_err("over the page budget");
    let (code, operation, _) = shape(&refused);
    assert_eq!(
        (code.as_str(), operation.as_deref()),
        ("maintenance_budget_exceeded", Some("bound_maintenance"))
    );
    assert!(!target.exists());
    assert_eq!(fs::read(&writer).expect("released writer lock"), before);
    let exact =
        backup_with_limit(&root, &target, bytes).expect_err("the whole-file check still runs");
    assert!(!target.exists());
    let passed = verify(&root, false, false).expect("the default runs no whole-file check");
    assert_eq!(passed.status, "verified-sqlite-bounded");
    let refused = verify(&root, true, false).expect_err("--full runs the whole-file check");
    assert_eq!(shape(&exact), shape(&refused));
    let (code, operation, _) = shape(&refused);
    assert_eq!(
        (code.as_str(), operation.as_deref()),
        ("state_database_corrupt", Some("open_existing_database"))
    );
}

#[test]
fn ln_verify_t4_the_default_changes_nothing_and_reports_the_ledger_of_the_complete_read() {
    crate::ledger_maintenance::assert_round_trip_contract();
    let root = closed_root();
    let mut before = files(root.path());
    let usage = RuntimeHost::ledger_usage(config(&root)).expect("usage of a stopped root");
    assert_eq!(usage.status, "usage-sqlite");
    assert!(!usage.activated);
    let pages = usage.database;
    assert_eq!(
        pages.main_file_bytes,
        fs::metadata(root.path().join("runtime-state.sqlite"))
            .expect("database file")
            .len()
    );
    assert_eq!(
        pages.logical_bytes,
        pages.page_count * pages.page_size_bytes
    );
    assert_eq!(
        pages.reusable_page_bytes,
        pages.freelist_count * pages.page_size_bytes
    );
    assert_eq!(
        pages.logical_bytes,
        pages.non_freelist_bytes + pages.reusable_page_bytes
    );
    assert_eq!(pages.backup_default_max_bytes, 512 * 1024 * 1024);
    assert_eq!(pages.backup_max_allowed_bytes, 4 * 1024 * 1024 * 1024);
    assert!(!pages.exceeds_default_backup_page_limit);
    assert!(!pages.exceeds_max_backup_page_limit);
    let sample = &usage.ledger.canonical_record_sample;
    assert_eq!(sample.sample_count, usage.ledger.head_sequence.min(64));
    assert!(sample.sample_count >= FACTS && sample.sample_bytes > 0);
    assert_eq!(sample.last_sequence, Some(usage.ledger.head_sequence));
    assert_eq!(
        sample.first_sequence,
        Some(usage.ledger.head_sequence - sample.sample_count + 1)
    );
    let head = usage.ledger.head_sequence;
    let after = head - sample.sample_count;
    let refused = RuntimeHost::ledger_archive_plan(config(&root), head, head + 1)
        .expect_err("a request beyond the head is never shortened");
    assert_eq!(
        refused.outcome().code().as_str(),
        "ledger_prefix_beyond_head"
    );
    let plan = RuntimeHost::ledger_archive_plan(config(&root), after, head)
        .expect("the locks are released and the measured segment can be verified");
    assert_eq!(
        (plan.after, plan.through, plan.head_sequence),
        (after, head, head)
    );
    assert_eq!(plan.record_count, sample.sample_count);
    assert_eq!(plan.raw_bytes, sample.sample_bytes);
    assert_eq!(
        plan.framed_bytes,
        plan.raw_bytes + 12 + 12 * plan.record_count
    );
    assert!(plan.archive_bytes > 0 && plan.round_trip_verified);
    assert!(!plan.whole_ledger_verified && !plan.backup_created && !plan.activated);
    let bounded = verify(&root, false, false).expect("the default passes a sound root");
    assert_eq!(bounded.status, "verified-sqlite-bounded");
    assert!(!bounded.activated);
    assert_eq!(
        serde_json::to_value(&bounded.ledger).expect("the ledger status")["head_sequence"],
        usage.ledger.head_sequence
    );

    let mut after = files(root.path());
    let journal = Path::new(OWNER_JOURNAL);
    let (journal_before, journal_after) = (
        before.remove(journal).expect("the owner journal"),
        after.remove(journal).expect("the owner journal"),
    );
    assert!(
        journal_after.starts_with(&journal_before),
        "the owner journal is only appended to"
    );
    assert_eq!(after, before, "no other file changes or appears");

    let complete = verify(&root, true, false).expect("--full passes a sound root");
    assert_eq!(complete.status, "verified-sqlite");
    assert_eq!(
        serde_json::to_value(&bounded.ledger).expect("the ledger status"),
        serde_json::to_value(&complete.ledger).expect("the ledger status"),
        "the same head, head hash and migration"
    );
    // The database fits exactly, but its key and writer metadata do not. The real copy and
    // cumulative material check still run, leaving the failed destination for disposition.
    let destinations = TempDir::new().expect("destinations");
    let target = destinations.path().join("exact");
    let refused = backup_with_limit(&root, &target, pages.logical_bytes)
        .expect_err("a page charge is only a lower bound");
    assert_eq!(
        refused.outcome().code().as_str(),
        "maintenance_budget_exceeded"
    );
    assert!(
        target
            .join(actingcommand_runtime_database::DATABASE_FILE)
            .is_file()
    );
    assert!(!target.join("backup.json").exists());
}

#[test]
fn ln_verify_t5_full_with_another_operation_is_refused_before_the_root_is_touched() {
    let root = closed_root();
    let destinations = TempDir::new().expect("maintenance destinations");
    let backup = destinations.path().join("backup");
    let before = files(root.path());
    for (after, through) in [(0, 0), (5, 4), (0, 4097), (u64::MAX, 0)] {
        let invalid = RuntimeHost::ledger_archive_plan(config(&root), after, through)
            .expect_err("the segment must be nonempty and at most 4096 records");
        assert_eq!(
            invalid.outcome().code().as_str(),
            "maintenance_arguments_invalid"
        );
    }
    let refused = RuntimeHost::maintain_ledger(
        tail_config(&root),
        LedgerMaintenanceRequest {
            operation: LedgerMaintenanceOperation::Backup,
            backup: Some(backup.clone()),
            target: None,
            artifact_root: None,
            limits: MaintenanceLimits::default(),
            frame_query: false,
            full: true,
        },
    )
    .expect_err("--full is an option of verify");
    let (code, operation, _) = shape(&refused);
    assert_eq!(
        (code.as_str(), operation.as_deref()),
        (
            "maintenance_arguments_invalid",
            Some("validate_ledger_maintenance")
        )
    );
    assert_eq!(files(root.path()), before, "nothing changes");
    assert!(!backup.exists());
}
