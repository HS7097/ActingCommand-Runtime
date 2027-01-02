// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 M1 (`contracts/ledger-observer.md` §11.10): the usage tally, counted as the records
// are written.
// - (a) counts that cannot be written, whether the failure leaves the batch's transaction or takes
//   it away, leave every batch committed, each record once; they wait and the next write takes them
//   all, and once too many wait their records alone are given up, in two lines, and no segment of
//   theirs is ever complete again;
// - (b) a writer killed between two writes of the tables: after the next open every segment's counts
//   are those of a count of every stored record, its own recovery record included;
// - (c) an older root without the tables: the open reads not one row more than with them and says
//   nothing; what is written from then on is counted, and the segment it starts in has a gap;
// - (d) records an older build wrote in between: a short stretch is counted at the open and the
//   segments are complete; of a longer one the open says which records it is, and its segments are
//   not complete, then or later;
// - (e) a commit that reports a failure after it took effect counts its records once, and one that
//   did not take effect loses none and is a line with the commit's failure; the attempt after either
//   carries no counts;
// - (f) the open of an older root creates the tables `schema.sql` declares, and every statement of
//   the tally passes the plan rule (`plan_check`), the clearing of the tables reading no row;
// - (g) a write of one attempt (an offline writer's, and the Runtime's by a policy of one) whose
//   batch fails with counts in it, before its commit or at it, is committed all the same, once, and
//   every record is counted in the end;
// - (h) what fails without counts is the batch's own failure: an offline writer whose batch fails
//   again without them, and one whose batch carried none, report it after that attempt, and nothing
//   of the batch is there; the next open counts every record.
//
// Real formal SQLite roots; fixed timestamps, no clock, no sleep. In tests a segment is 64 records,
// 16 wait for a write and 48 are counted at an open.

use super::gate_468_s1::{AT_MS, OWNER, connection, doctor, formal_root, reopen, verified_records};
use super::plan_check::check_plan;
use super::usage_tally::{
    self, CATCH_UP_RECORDS, FLUSH_RECORDS, LedgerUsageTallySkipGate, SEGMENT_RECORDS, STATEMENTS,
};
use super::*;
use crate::global::{
    GlobalLedger, LedgerFailurePlan, LedgerMaintenance, LedgerUsageTally, LedgerUsageTallyLine,
    LedgerWritePolicy, Sha256SecretFingerprinter,
};
use crate::{LedgerReadCounter, LedgerReadCounts, LedgerWriteFaultGate};
use actingcommand_contract::{
    AuditInput, CommandPayloadDraft, DiagnosticCode, EffectDisposition, EventAction, EventActor,
    EventDraft, EventLinksDraft, EventOrigin, EventPayloadDraft, EventSeverity, EventSource,
    IdentifierIssuer, MonitorPayloadDraft, OriginModule, SanitizedEventDraft,
};
use actingcommand_runtime_database::{DATABASE_FILE, INTEGRITY_KEY_FILE, MaintenanceLimits};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

// The numbers below are worked out by hand from these.
const _: () = assert!(SEGMENT_RECORDS == 64 && FLUSH_RECORDS == 16 && CATCH_UP_RECORDS == 48);

const DROP_TABLES: &str = "DROP TABLE ledger_usage_tally; DROP TABLE ledger_usage_segments;";

/// The record after `before` others: refused commands (errors), probes and received commands in
/// turn, every tenth with a time before all others.
fn record(ids: &IdentifierIssuer, before: u64) -> SanitizedEventDraft {
    let payload: EventPayloadDraft = if before.is_multiple_of(3) {
        CommandPayloadDraft::rejected(
            EventAction::RuntimeStart,
            DiagnosticCode::CommandRejected,
            EffectDisposition::NotPerformed,
            AuditInput::new(),
        )
        .into()
    } else if before.is_multiple_of(5) {
        MonitorPayloadDraft::requested(AuditInput::new()).into()
    } else {
        CommandPayloadDraft::received(EventAction::RuntimeStart, AuditInput::new()).into()
    };
    EventDraft::new(
        ids.mint_event_id().expect("event"),
        if before % 10 == 7 {
            AT_MS - before
        } else {
            AT_MS + before * 1_000
        },
        EventSeverity::Info,
        EventOrigin::new(
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
        ),
        EventLinksDraft::default(),
        payload,
    )
    .sanitize(&Sha256SecretFingerprinter::new(b"gate-285-m1-fixture").expect("fingerprinter"))
    .expect("a sanitized record")
}

/// Appends `records` records, each a batch of its own. Each is committed at the next sequence.
pub(super) fn append(ledger: &GlobalLedger, records: u64) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    for _ in 0..records {
        let before = head_of(ledger);
        let event = ledger
            .append(record(&ids, before))
            .expect("the record is committed");
        assert_eq!(event.sequence(), before + 1);
    }
}

fn head_of(ledger: &GlobalLedger) -> u64 {
    ledger.latest_sequence().expect("head")
}

/// The counts of one segment.
#[derive(Debug, PartialEq, Eq)]
struct Counted {
    records: u64,
    through: u64,
    first_ms: u64,
    last_ms: u64,
    /// By event type and whether the severity is warning or above: records and bytes.
    types: BTreeMap<(String, bool), (u64, u64)>,
}

/// The counts of every segment, from every stored record read in full.
fn recounted(database: &RuntimeDatabase) -> BTreeMap<u64, Counted> {
    let connection = connection(database);
    let mut statement = connection
        .prepare(
            "SELECT sequence,timestamp_unix_ms,event_type,severity,canonical_record FROM ledger_events ORDER BY sequence",
        )
        .expect("every record");
    let mut rows = statement.query([]).expect("every record");
    let mut segments = BTreeMap::new();
    while let Some(row) = rows.next().expect("a record") {
        let sequence = decode(row.get(0).expect("its sequence"));
        let at = decode(row.get(1).expect("its time"));
        let event_type: String = row.get(2).expect("its type");
        let severity: String = row.get(3).expect("its severity");
        let stored: Vec<u8> = row.get(4).expect("its bytes");
        let segment = segments
            .entry((sequence - 1) / 64)
            .or_insert_with(|| Counted {
                records: 0,
                through: 0,
                first_ms: at,
                last_ms: at,
                types: BTreeMap::new(),
            });
        segment.records += 1;
        segment.through = sequence;
        segment.first_ms = segment.first_ms.min(at);
        segment.last_ms = segment.last_ms.max(at);
        let warning = ["warning", "error", "fatal"].contains(&severity.as_str());
        let count = segment.types.entry((event_type, warning)).or_default();
        count.0 += 1;
        count.1 += stored.len() as u64;
    }
    segments
}

/// The tally's tables, read as a reader reads them.
fn tally(database: &RuntimeDatabase) -> LedgerUsageTally {
    usage_tally::read(database, 0).expect("the usage tally")
}

fn counted(tally: &LedgerUsageTally) -> BTreeMap<u64, Counted> {
    tally
        .segments
        .iter()
        .map(|segment| {
            let types = segment
                .counts
                .iter()
                .map(|count| {
                    (
                        (count.event_type.clone(), count.warning),
                        (count.records, count.bytes),
                    )
                })
                .collect();
            (
                segment.segment,
                Counted {
                    records: segment.records,
                    through: segment.through_sequence,
                    first_ms: segment.first_timestamp_unix_ms,
                    last_ms: segment.last_timestamp_unix_ms,
                    types,
                },
            )
        })
        .collect()
}

/// Every record is counted, once: each segment's counts are those of the records themselves.
fn assert_whole(database: &RuntimeDatabase) {
    let tally = tally(database);
    assert!(
        tally
            .segments
            .iter()
            .all(|segment| segment.complete && !segment.has_gap),
        "every segment is complete: {tally:?}"
    );
    let recounted = recounted(database);
    assert!(
        [false, true].into_iter().all(|side| {
            recounted
                .values()
                .any(|segment| segment.types.keys().any(|(_, warning)| *warning == side))
        }),
        "records on both sides of the severity: {recounted:?}"
    );
    assert_eq!(counted(&tally), recounted);
}

/// A segment as a reader judges it: its number, the records counted, the last of them, whether it
/// has a gap and whether it is complete.
type Judged = (u64, u64, u64, bool, bool);

fn judged(tally: &LedgerUsageTally) -> Vec<Judged> {
    tally
        .segments
        .iter()
        .map(|segment| {
            (
                segment.segment,
                segment.records,
                segment.through_sequence,
                segment.has_gap,
                segment.complete,
            )
        })
        .collect()
}

/// The line of counts the fixture's trigger refused (`SQLITE_CONSTRAINT_TRIGGER`).
fn failed(waiting_records: u64) -> LedgerUsageTallyLine {
    LedgerUsageTallyLine::Failed {
        cause: ("ledger_sqlite_failed", "ledger_usage_tally"),
        detail: Some("SQLite extended code 1811".to_owned()),
        waiting_records,
    }
}

/// The line of counts whose batch met a write fault, a full disk (`SQLITE_FULL`).
fn failed_with_the_batch(waiting_records: u64) -> LedgerUsageTallyLine {
    LedgerUsageTallyLine::Failed {
        cause: ("ledger_sqlite_failed", "commit_sqlite_event"),
        detail: Some("SQLite extended code 13".to_owned()),
        waiting_records,
    }
}

fn uncounted(from: u64, through: u64) -> LedgerUsageTallyLine {
    LedgerUsageTallyLine::Uncounted { from, through }
}

#[test]
fn m1_a_counts_that_cannot_be_written_leave_every_batch_committed_and_only_their_records_uncounted()
{
    // The first takes back its statement alone, the second the whole transaction, as a full disk
    // does. The segment's row is written before the one refused.
    for taken_back in ["ABORT", "ROLLBACK"] {
        let refuse = format!(
            "CREATE TRIGGER gate_285_m1_refuse BEFORE INSERT ON ledger_usage_tally BEGIN SELECT RAISE({taken_back}, 'gate-285-m1-fixture'); END;"
        );
        let allow = "DROP TRIGGER gate_285_m1_refuse";
        let dir = tempfile::tempdir().expect("state root");
        let (database, ledger) = formal_root(dir.path());
        doctor(&database, &refuse);

        // The batch of the sixteenth record is to take the counts along.
        append(&ledger, 16);
        assert_eq!(head_of(&ledger), 16, "{taken_back}: every batch committed");
        assert!(
            tally(&database).segments.is_empty(),
            "{taken_back}: nothing of the counts is left behind"
        );
        assert_eq!(ledger.take_usage_tally_lines(), [failed(16)]);

        // They wait for sixteen more records, and then all of them are written.
        doctor(&database, allow);
        append(&ledger, 16);
        assert_whole(&database);
        assert_eq!(judged(&tally(&database)), [(0, 32, 32, false, true)]);
        assert!(ledger.take_usage_tally_lines().is_empty());

        // Refused for three writes in a row, 48 records wait: too many.
        doctor(&database, &refuse);
        append(&ledger, 48);
        assert_eq!(
            ledger.take_usage_tally_lines(),
            [failed(16), uncounted(33, 80)],
            "{taken_back}: the failure once, then the records given up"
        );
        doctor(&database, allow);
        append(&ledger, 16);
        ledger.close().expect("close the writer");

        let left = [(0, 32, 32, false, false), (1, 16, 96, true, false)];
        assert_eq!(
            judged(&tally(&database)),
            left,
            "{taken_back}: both their segments say so"
        );
        // A later start does not take them for whole either.
        let (ledger, _) = reopen(&database);
        assert!(ledger.take_usage_tally_lines().is_empty());
        ledger.close().expect("close the writer");
        assert_eq!(judged(&tally(&database)), left);
        assert_eq!(
            verified_records(&database).len(),
            96,
            "{taken_back}: the whole chain, each record once"
        );
    }
}

/// The root as a process killed while its writer runs leaves it: the database and its log as they
/// are now, and a writer's owner that did not close. The writer's lock can be read only once the
/// writer has closed; the line its close wrote is left out.
struct Killed {
    database: Arc<RuntimeDatabase>,
    _directory: TempDir,
}

fn killed(from: &Path, ledger: GlobalLedger) -> Killed {
    let directory = tempfile::tempdir().expect("state root");
    let to = directory.path();
    let log = format!("{DATABASE_FILE}-wal");
    for file in [DATABASE_FILE, log.as_str(), INTEGRITY_KEY_FILE] {
        let bytes = fs::read(from.join(file)).expect("a file of the root");
        fs::write(to.join(file), bytes).expect("its copy");
    }
    ledger.close().expect("close the writer");
    let owner = PathBuf::from("ledger").join("writer.lock");
    let lines = fs::read_to_string(from.join(&owner)).expect("the owner's lines");
    let (active, closed) = lines
        .trim_end()
        .rsplit_once('\n')
        .expect("the owner's opens and closes");
    assert!(closed.contains("\"active\":false"), "{closed}");
    fs::create_dir(to.join("ledger")).expect("the ledger's folder");
    fs::write(to.join(&owner), format!("{active}\n")).expect("an owner that did not close");
    let database =
        Arc::new(RuntimeDatabase::open_existing_for_start(to).expect("the start's open"));
    Killed {
        database,
        _directory: directory,
    }
}

#[test]
fn m1_b_a_writer_killed_between_two_writes_leaves_counts_the_next_open_makes_whole() {
    let dir = tempfile::tempdir().expect("state root");
    let (_database, ledger) = formal_root(dir.path());
    append(&ledger, 150);
    // The last write went with record 144; six records wait in the memory that is lost.
    assert_eq!(
        judged(&ledger.usage_tally(0).expect("the usage tally")),
        [
            (0, 64, 64, false, true),
            (1, 64, 128, false, true),
            (2, 16, 144, false, false)
        ]
    );
    let killed = killed(dir.path(), ledger);
    assert_eq!(
        judged(&tally(&killed.database)).last(),
        Some(&(2, 16, 144, false, false)),
        "killed before the six were written"
    );

    let (ledger, _) = reopen(&killed.database);
    assert_eq!(head_of(&ledger), 151, "the start recorded the stale owner");
    assert!(ledger.take_usage_tally_lines().is_empty());
    append(&ledger, 20);
    ledger.close().expect("close the writer");
    assert_eq!(tally(&killed.database).head_sequence, 171);
    assert_whole(&killed.database);
}

/// What an open of the closed root reads on this thread, where it runs; it says nothing about the
/// tally and appends nothing.
fn counted_open(database: &Arc<RuntimeDatabase>) -> LedgerReadCounts {
    let counter = LedgerReadCounter::start();
    let (ledger, _) = reopen(database);
    let counts = counter.counts();
    drop(counter);
    assert!(ledger.take_usage_tally_lines().is_empty());
    ledger.close().expect("close the writer");
    counts
}

/// The tally's tables as the database declares them, whatever the line ends of the text they came
/// from.
fn declared(database: &RuntimeDatabase) -> Vec<String> {
    let connection = connection(database);
    let mut statement = connection
        .prepare("SELECT sql FROM sqlite_schema WHERE name GLOB 'ledger_usage_*' ORDER BY name")
        .expect("the schema");
    let declared = statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("the tables")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("the tables");
    declared
        .iter()
        .map(|sql| sql.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn m1_c_an_older_root_without_the_tables_opens_without_reading_one_row_more() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    append(&ledger, 100);
    ledger.close().expect("close the writer");
    let of_a_new_root = declared(&database);
    assert_eq!(of_a_new_root.len(), 2, "{of_a_new_root:?}");

    let with_tables = counted_open(&database);
    assert!(with_tables.events.rows >= 100, "{with_tables:?}");
    doctor(&database, DROP_TABLES);
    let without_tables = counted_open(&database);
    assert_eq!(without_tables, with_tables);
    assert_eq!(declared(&database), of_a_new_root);
    assert!(tally(&database).segments.is_empty(), "nothing is known");

    // From here on it counts. The history stays unknown, and says so.
    let (ledger, _) = reopen(&database);
    assert!(ledger.take_usage_tally_lines().is_empty());
    append(&ledger, 30);
    ledger.close().expect("close the writer");
    assert_eq!(
        judged(&tally(&database)),
        [(1, 28, 128, true, false), (2, 2, 130, false, true)],
        "the segment it began in is not whole, and the first is not listed"
    );
}

/// An older build's writer appends `records` records to the closed root.
fn older_build_appends(root: &Path, database: &Arc<RuntimeDatabase>, records: u64) {
    let gate = LedgerUsageTallySkipGate::arm(root).expect("the skip gate");
    let (older, _) = reopen(database);
    append(&older, records);
    older.close().expect("close the older writer");
    drop(gate);
}

#[test]
fn m1_d_records_an_older_build_wrote_are_counted_at_the_open_or_leave_their_segments_incomplete() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    append(&ledger, 20);
    ledger.close().expect("close the writer");

    // As many as the open still counts.
    older_build_appends(dir.path(), &database, 48);
    assert_eq!(
        judged(&tally(&database)),
        [(0, 20, 20, false, false)],
        "before this build counted them"
    );
    let (ledger, _) = reopen(&database);
    assert!(ledger.take_usage_tally_lines().is_empty());
    ledger.close().expect("close the writer");
    assert_eq!(tally(&database).head_sequence, 68);
    assert_whole(&database);

    // One more than that.
    older_build_appends(dir.path(), &database, 49);
    let (ledger, _) = reopen(&database);
    assert_eq!(ledger.take_usage_tally_lines(), [uncounted(69, 117)]);
    assert_eq!(
        judged(&ledger.usage_tally(0).expect("the usage tally")),
        [(0, 64, 64, false, true), (1, 4, 68, false, false)]
    );
    append(&ledger, 20);
    ledger.close().expect("close the writer");
    assert_eq!(
        judged(&tally(&database)),
        [
            (0, 64, 64, false, true),
            (1, 15, 128, true, false),
            (2, 9, 137, false, true)
        ],
        "only the segment the older build wrote in is not whole"
    );
}

/// The Runtime's writer of the closed root, which makes `attempts` attempts of a write.
fn start(database: &Arc<RuntimeDatabase>, attempts: u32) -> GlobalLedger {
    let epoch = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    let plan = LedgerFailurePlan::new(
        LedgerWritePolicy::new(
            attempts,
            vec![0; attempts as usize],
            120_000,
            1_000,
            1_073_741_824,
        )
        .expect("write policy"),
        database.root(),
        None,
        epoch,
        AT_MS,
    );
    let limits = MaintenanceLimits::default();
    LedgerMaintenance::acquire(
        database.root(),
        false,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("maintenance owner")
    .open_writer_timed(
        Arc::clone(database),
        OWNER.into(),
        Some(plan),
        &mut LedgerOpenTiming::default(),
    )
    .expect("the Runtime's writer")
}

#[test]
fn m1_e_a_commit_that_reports_a_failure_counts_its_records_once_whether_it_took_effect_or_not() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    ledger.close().expect("close the formal writer");
    let ledger = start(&database, 2);
    assert_eq!(head_of(&ledger), 0);
    let faults = LedgerWriteFaultGate::arm(dir.path()).expect("the write faults");

    // The sixteenth record's batch takes the counts along, commits and reports a failure.
    append(&ledger, 15);
    faults.commit_then_fail(1);
    append(&ledger, 1);
    assert_eq!(faults.met(), 1);
    assert_eq!(judged(&tally(&database)), [(0, 16, 16, false, true)]);
    assert!(
        ledger.take_usage_tally_lines().is_empty(),
        "the tables took the counts"
    );

    // So does the thirty-second's, but it did not commit: its second attempt does, without them.
    append(&ledger, 15);
    faults.commit_fails_uncommitted(1);
    append(&ledger, 1);
    assert_eq!(faults.met(), 2);
    assert_eq!(head_of(&ledger), 32);
    assert_eq!(judged(&tally(&database)), [(0, 16, 16, false, false)]);
    let lines = ledger.take_usage_tally_lines();
    assert_eq!(lines, [failed_with_the_batch(15)]);
    assert_eq!(
        lines[0].line(),
        "usage_tally=failed cause=ledger_sqlite_failed cause_operation=commit_sqlite_event waiting_records=15 detail=\"SQLite extended code 13\""
    );

    append(&ledger, 40);
    assert!(
        ledger.take_usage_tally_lines().is_empty(),
        "the tables refused nothing"
    );
    ledger.close().expect("close the writer");
    assert_eq!(tally(&database).head_sequence, 72);
    assert_whole(&database);
}

#[test]
fn m1_g_a_write_of_one_attempt_that_fails_with_counts_in_it_is_committed_without_them() {
    for runtime in [false, true] {
        let dir = tempfile::tempdir().expect("state root");
        let (database, formal) = formal_root(dir.path());
        let ledger = if runtime {
            formal.close().expect("close the formal writer");
            start(&database, 1)
        } else {
            formal
        };
        let faults = LedgerWriteFaultGate::arm(dir.path()).expect("the write faults");

        // The sixteenth record's batch takes the counts along, and its commit takes no effect.
        append(&ledger, 15);
        faults.commit_fails_uncommitted(1);
        append(&ledger, 1);
        assert_eq!((faults.met(), head_of(&ledger)), (1, 16));
        assert!(
            tally(&database).segments.is_empty(),
            "the batch committed without the counts"
        );
        assert_eq!(ledger.take_usage_tally_lines(), [failed_with_the_batch(15)]);

        // The thirty-first's takes them along again, commits and reports a failure.
        append(&ledger, 14);
        faults.commit_then_fail(1);
        append(&ledger, 1);
        assert_eq!((faults.met(), head_of(&ledger)), (2, 31));
        assert_eq!(judged(&tally(&database)), [(0, 31, 31, false, true)]);
        assert!(ledger.take_usage_tally_lines().is_empty());

        // The forty-seventh's fails before its commit.
        append(&ledger, 15);
        faults.fail_writes(1);
        append(&ledger, 1);
        assert_eq!((faults.met(), head_of(&ledger)), (3, 47));
        assert_eq!(judged(&tally(&database)), [(0, 31, 31, false, false)]);
        assert_eq!(ledger.take_usage_tally_lines(), [failed_with_the_batch(15)]);

        ledger.close().expect("close the writer");
        assert_whole(&database);
        assert_eq!(
            verified_records(&database).len(),
            47,
            "the whole chain, each record once"
        );
    }
}

#[test]
fn m1_h_a_batch_that_fails_without_counts_is_reported_and_leaves_nothing() {
    // The records before it, the attempts that fail, and the lines: with counts and then without
    // them; and without any from the start, which is not tried again.
    for (before, failing, lines) in [(15, 2, vec![failed_with_the_batch(15)]), (3, 1, Vec::new())] {
        let dir = tempfile::tempdir().expect("state root");
        let (database, ledger) = formal_root(dir.path());
        append(&ledger, before);
        let faults = LedgerWriteFaultGate::arm(dir.path()).expect("the write faults");
        faults.commit_fails_uncommitted(failing);
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let error = ledger
            .append(record(&ids, before))
            .expect_err("the batch is not committed");
        assert_eq!(
            (error.code(), error.operation()),
            ("ledger_sqlite_failed", "commit_sqlite_event")
        );
        assert_eq!(faults.met(), failing);
        assert_eq!(ledger.take_usage_tally_lines(), lines);
        ledger.close().expect_err("the writer ended with it");

        assert_eq!(tally(&database).head_sequence, before);
        assert!(tally(&database).segments.is_empty(), "none of the counts");
        let stored = recounted(&database);
        assert_eq!(
            stored.values().map(|segment| segment.records).sum::<u64>(),
            before,
            "nothing of the batch"
        );

        // The next open counts what the writer left in its memory.
        let (ledger, _) = reopen(&database);
        assert!(ledger.take_usage_tally_lines().is_empty());
        ledger.close().expect("close the writer");
        assert_whole(&database);
    }
}

#[test]
fn m1_f_every_statement_of_the_usage_tally_passes_the_plan_rule() {
    for sql in STATEMENTS {
        let check = check_plan(sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        if sql.starts_with("DELETE") {
            assert!(check.plan.is_empty(), "{sql}: {check:?}");
        } else if sql.contains("FROM ledger_events") || sql.contains("FROM ledger_usage_") {
            // A read finds its rows by the table's key.
            assert!(
                check.plan.iter().any(|step| step.starts_with("SEARCH ")),
                "{sql}: {check:?}"
            );
        }
    }
}
