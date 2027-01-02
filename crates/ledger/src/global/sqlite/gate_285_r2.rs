// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R2 (`contracts/ledger-observer.md` §11.12): every reader that wants all of a
// ledger's records, on a ledger that is without some. Each reader meets such records reclaimed
// (their rows gone, their sequences recorded), and it goes on; lost (their rows gone, nothing
// recorded), and it refuses with the code and the operation it always had, fatally; and, where it
// looks at each row, recorded as reclaimed with their rows still there, which is
// `ledger_index_mismatch`.
//
// Lost is met in both formats (`FORMATS`), for the two take two paths through `Reclaimed`, and every
// ledger there is today is of format 2. What is expected there is what each reader said before
// Workflow #285 R2. Some gates said it before this one: of the start's and the offline opening's tail
// `gate_ln_off1` (t4), of the read by type `sqlite_selection`, of the scrub and the full verification
// `gate_ln9`, of the bounded verification and the size sample the Runtime host's `gate_ln_verify`. No
// gate did of a range, a prefix, a history page, a record checked in a transaction, the release
// source, a replay, the usage tally and an imported prefix (`sqlite_prefix`).
//
// - (a) a ledger has format 3 and the four tables, or format 2 and none of them; any other pair, and
//   format 4, is `ledger_schema_incomplete`, at the start, for the verification and for the release
//   source;
// - (b) the start, over a tail with reclaimed records at its first record, across whole segments and
//   right before the head, comes up, counts the rows it read, and appends; so does a running writer
//   after the record before its head went; a ledger without its head's record is refused, recorded
//   or not, for that one always stays;
// - (c) a range read, one whose every record is reclaimed and one that begins at the head, and a
//   read of one event type;
// - (d) `ledger-maintenance verify` without flags and the offline opening: the count of the sequences
//   alone finds a lost record older than their tail;
// - (e) `verify --full` and the evidence openings, whole and with a prefix that ends among reclaimed
//   records; their receipts say that the retention records were not checked (the frame view they
//   build is `gate_285_r2_frames`);
// - (f) a page of the running writer's history, whose refusal the writer goes on after;
// - (g) a record checked inside a transaction, and (h) the release source's read, by the head and by
//   a locator, each of a record whose predecessor is gone;
// - (i) a pass of the scrub goes through four chunks without a row to the head, a chunk's time each;
// - (j) a row of `ledger_reclaimed` that cannot be trusted, changed or too short: the start comes up
//   and appends; both verifications and the evidence openings pass, and their receipts say of how many
//   segments nothing is known; each pass of the scrub, started as the Runtime starts it, says it once,
//   as a line and as a record of the ledger, and finds nothing;
// - (k) the usage tally counts the records after the last one it counted;
// - (l) a subscription's replay begins, goes on and ends with reclaimed records, over a page without
//   a record, and goes over into live delivery; a cursor among them resumes after them; the records
//   before a lost one are handed out before the replay is refused there, and another subscription
//   goes on;
// - (m) the size sample leaves reclaimed records out, and an archive's plan refuses them, for it
//   measures whole segments;
// - (n) a ledger of format 2, opened, read by all of these and closed: no page of it is written, not
//   even as it was;
// - (o) the statement that counts a segment's rows passes the plan rule (`plan_check`).
//
// Real formal SQLite roots; fixed timestamps; the scrub runs on a stepping clock the test drives, so
// no wait follows the wall clock. `GATE_WAIT` only bounds a broken run. In tests a segment is 64
// records and a range is read four rows at a time.

use super::gate_285_m1::append;
use super::gate_468_s1::{OWNER, Records, connection, doctor, formal_root};
use super::gate_468_s2a::{
    GATE_WAIT, PAGE, PAGE_ROWS, PASS_INTERVAL_MS, ROWS_PER_SECOND, head_of, start_with,
};
use super::plan_check::check_plan;
use super::reclaimed::COUNT_STORED;
use super::usage_tally::{self, SEGMENT_RECORDS, UsageTally, UsageTallyLines};
use super::*;
use crate::global::{
    GlobalLedger, GlobalLedgerEvidence, GlobalLedgerEvidenceConfig, GlobalLedgerRangeRequest,
    LedgerMaintenance, LedgerRetentionUnchecked, LedgerScrubClock, LedgerScrubPolicy,
    LedgerScrubProgressPolicy, LedgerStorageStatus, LedgerSubscription, LedgerUsageTallyLine,
    LedgerWritePolicy, ReclaimForTest, SteppingScrubClock, SubscriptionOptions, reclaim_for_test,
};
use ReclaimForTest::{Kept, Lost, Reclaimed as Gone};
use actingcommand_contract::{EventSeverity, SubscriptionCursor};
use actingcommand_runtime_database::{DATABASE_FILE, MaintenanceLimits};
use serde_json::json;
use std::path::Path;
use tempfile::TempDir;

// The sequences below are chosen by hand from these.
const _: () = assert!(SEGMENT_RECORDS == 64 && RANGE_CHUNK_ROWS == 4 && PAGE == 8);

/// A refusal: its code and its operation.
type Named = (&'static str, &'static str);

/// What a reader says of a record that is not there.
const LOST: Named = ("sequence_discontinuity", "recover_sequence");
/// And of one recorded as reclaimed whose row is there.
const BOTH: Named = ("ledger_index_mismatch", "recover_sequence");

/// The formats of a formal ledger: the one every ledger has today, and the one with the tables of the
/// reclaimed records.
const FORMATS: [i64; 2] = [FORMAL_FORMAT_VERSION, RECLAIMED_FORMAT_VERSION];

/// The records of a root with a whole segment of reclaimed ones: 64 in its first segment, 64 in its
/// second and 12 in its third.
const RECORDS: u64 = 140;

/// The reclaimed ones of it: the first three records, the end of the first segment with the whole
/// second and the third's first two, and the one before the head.
fn reclaimed() -> Vec<u64> {
    (1..=3).chain(60..=130).chain([139]).collect()
}

/// The sequences of `records` records without `gone`.
fn left(records: u64, gone: &[u64]) -> Vec<u64> {
    (1..=records)
        .filter(|sequence| !gone.contains(sequence))
        .collect()
}

fn sequences(events: &[PersistedEvent]) -> Vec<u64> {
    events.iter().map(PersistedEvent::sequence).collect()
}

/// How `read` was refused; every refusal here is a fatal one.
fn named<T>(read: GlobalLedgerResult<T>) -> Named {
    match read {
        Ok(_) => panic!("the read is refused"),
        Err(error) => {
            assert!(error.is_fatal(), "{error}");
            (error.code(), error.operation())
        }
    }
}

/// Of how many segments an evidence opening says that nothing is known, and why it did not check the
/// retention records.
fn untold(evidence: &GlobalLedgerEvidence) -> (u64, Option<LedgerRetentionUnchecked>) {
    let extent = evidence.read_extent();
    (
        extent.reclaimed_unreadable_segments,
        extent.retention_unchecked,
    )
}

/// What a receipt's `ledger` says under `key`, `None` when it leaves it out.
fn member(status: &LedgerStorageStatus, key: &str) -> Option<Value> {
    serde_json::to_value(status)
        .expect("the status")
        .get(key)
        .cloned()
}

/// A formal root whose writer is closed.
struct Root {
    database: Arc<RuntimeDatabase>,
    directory: TempDir,
}

impl Root {
    fn new(records: u64) -> Self {
        let directory = tempfile::tempdir().expect("state root");
        let (database, ledger) = formal_root(directory.path());
        append(&ledger, records);
        ledger.close().expect("close the writer");
        Self {
            database,
            directory,
        }
    }

    /// One whose records at `sequences` became what `outcome` says.
    fn with(records: u64, sequences: &[u64], outcome: ReclaimForTest) -> Self {
        let root = Self::new(records);
        root.reclaim(sequences, outcome);
        root
    }

    /// One of `format`, which has every record.
    fn of(format: i64, records: u64) -> Self {
        let root = Self::new(records);
        if format == RECLAIMED_FORMAT_VERSION {
            root.reclaim(&[], Gone);
        }
        assert_eq!(root.format(), format);
        root
    }

    /// One of `format` that lost its records at `sequences`.
    fn without(format: i64, records: u64, sequences: &[u64]) -> Self {
        let root = Self::of(format, records);
        root.reclaim(sequences, Lost);
        assert_eq!(root.format(), format, "a loss changes no format");
        root
    }

    fn format(&self) -> i64 {
        format_version(&connection(&self.database)).expect("the format")
    }

    fn reclaim(&self, sequences: &[u64], outcome: ReclaimForTest) {
        reclaim_for_test(&self.database, sequences, outcome).expect("change the fixture");
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn maintenance(&self) -> LedgerMaintenance {
        let limits = MaintenanceLimits::default();
        LedgerMaintenance::acquire(
            self.path(),
            false,
            limits,
            limits.deadline().expect("deadline"),
        )
        .expect("maintenance owner")
    }

    /// A start's open.
    fn open(&self) -> GlobalLedgerResult<(GlobalLedger, LedgerOpenTiming)> {
        let mut timing = LedgerOpenTiming::default();
        let ledger = self.maintenance().open_writer_timed(
            Arc::clone(&self.database),
            OWNER.into(),
            None,
            &mut timing,
        )?;
        Ok((ledger, timing))
    }

    fn writer(&self) -> GlobalLedger {
        self.open().expect("the writer opens").0
    }

    /// `ledger-maintenance verify`, with a tail of `tail` records.
    fn bounded(&self, tail: usize) -> GlobalLedgerResult<LedgerStorageStatus> {
        let maintenance = self.maintenance();
        let status = maintenance.verify_formal_bounded(
            &self.database,
            tail,
            &mut LedgerOpenTiming::default(),
        );
        maintenance.close().expect("close the maintenance owner");
        status
    }

    /// `ledger-maintenance verify --full`: the records, and what its receipt says of the ledger.
    fn verified(&self) -> GlobalLedgerResult<(Vec<PersistedEvent>, LedgerStorageStatus)> {
        let maintenance = self.maintenance();
        let verified = maintenance.verify_formal(&self.database, &mut LedgerOpenTiming::default());
        maintenance.close().expect("close the maintenance owner");
        verified
    }

    /// Its records alone.
    fn full(&self) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        self.verified().map(|(events, _)| events)
    }

    /// The offline opening that pages and material are read from, with a tail of `tail` records: its
    /// head and how many records it counts.
    fn offline(&self, tail: usize) -> GlobalLedgerResult<(u64, usize)> {
        let config =
            GlobalLedgerEvidenceConfig::new(self.path()).sqlite_open_verify_tail_records(tail);
        GlobalLedger::open_metadata(config)
            .map(|metadata| (metadata.latest_sequence(), metadata.event_count()))
    }

    /// The release source's read of its baseline: whether there is one.
    fn baseline(&self) -> GlobalLedgerResult<bool> {
        let mut connection = connection(&self.database);
        let transaction = connection.transaction().expect("a transaction");
        let source = read_release_baseline_source(
            &self.database,
            &self.database.borrow_transaction(&transaction),
        );
        transaction.rollback().expect("nothing was written");
        source.map(|source| source.is_some())
    }

    /// The release source's check of a locator of `event`, whose stored row is there.
    fn located(&self, event: &PersistedEvent) -> GlobalLedgerResult<VerifiedReleaseLedgerSource> {
        let mut connection = connection(&self.database);
        let hash = stored_record_hash(&connection, event.sequence(), None, &mut 0)
            .expect("the record's hash");
        let reference = serde_json::from_value(json!({
            "schema_version": "actingcommand.release-ledger-source.v1",
            "event_id": event.event_id(),
            "sequence": event.sequence(),
            "record_sha256": hash,
        }))
        .expect("a locator");
        let transaction = connection.transaction().expect("a transaction");
        let source = verify_release_source_reference(
            &self.database,
            &self.database.borrow_transaction(&transaction),
            &reference,
        );
        transaction.rollback().expect("nothing was written");
        source
    }

    /// The sequences of a range read, and the head it read under.
    fn range(&self, after: u64, through: Option<u64>) -> GlobalLedgerResult<(Vec<u64>, u64)> {
        let read = GlobalLedger::open_range(
            self.path(),
            &GlobalLedgerRangeRequest {
                query: EventQuery::default(),
                after_sequence: after,
                through_sequence: through,
                matches: usize::MAX,
                eviction_proofs: true,
            },
        )?
        .expect("an SQLite root");
        Ok((sequences(read.events()), read.head_sequence()))
    }

    /// The sequences of the fixture's probes, read by their type.
    fn probes(&self) -> GlobalLedgerResult<Vec<u64>> {
        let event_type = EventType::MonitorProbeRequested;
        let deadline = MaintenanceLimits::default().deadline().expect("deadline");
        let read = GlobalLedger::open_selected(self.path(), &[event_type], deadline)?;
        let query = EventQuery {
            event_type: Some(event_type),
            ..EventQuery::default()
        };
        Ok(sequences(&read.query(&query)?))
    }

    /// The evidence opening that reads every record, or those of a prefix.
    fn evidence(&self, prefix: Option<u64>) -> GlobalLedgerResult<GlobalLedgerEvidence> {
        let config = GlobalLedgerEvidenceConfig::new(self.path()).sqlite_material_not_read();
        let config = match prefix {
            Some(through) => config.sqlite_prefix(through),
            None => config,
        };
        GlobalLedger::open_evidence(config, |_| None)
    }

    /// The length of the write-ahead log. A page that is written goes there, also one written as it
    /// was, and the log's file is cut back only by a checkpoint that asks for it (`cut_log`).
    fn log_bytes(&self) -> u64 {
        std::fs::metadata(self.path().join(format!("{DATABASE_FILE}-wal")))
            .expect("the log of an open database")
            .len()
    }

    /// Copies the log back into the database file and cuts it to nothing.
    fn cut_log(&self) {
        let busy: i64 = connection(&self.database)
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .expect("the log is copied back");
        assert_eq!((busy, self.log_bytes()), (0, 0), "the log is empty");
    }

    /// The database file, without what its log holds.
    fn file(&self) -> Vec<u8> {
        std::fs::read(self.path().join(DATABASE_FILE)).expect("the database file")
    }
}

#[test]
fn r2_a_a_ledger_has_format_3_with_its_four_tables_or_format_2_without_them() {
    // Format 3 with its tables and no record reclaimed yet: nothing is left unchecked.
    let root = Root::of(RECLAIMED_FORMAT_VERSION, 8);
    assert!(has_schema(&root.database).expect("a ledger"));
    let (events, status) = root.verified().expect("every record");
    assert_eq!(sequences(&events), left(8, &[]));
    for key in ["reclaimed_unreadable_segments", "retention_unchecked"] {
        assert_eq!(member(&status, key), None, "{key}");
    }
    assert!(!root.baseline().expect("no baseline in the fixture"));
    root.writer().close().expect("close the writer");

    let reader = ("ledger_schema_incomplete", "inspect_runtime_ledger");
    let source = ("ledger_schema_incomplete", "verify_release_ledger_source");
    let refused = |root: &Root, case: &str| {
        assert_eq!(named(has_schema(&root.database)), reader, "{case}");
        assert_eq!(named(root.open()), reader, "{case}");
        assert_eq!(named(root.bounded(8)), reader, "{case}");
        assert_eq!(named(root.baseline()), source, "{case}");
    };
    for change in [
        "PRAGMA user_version=4",
        "PRAGMA user_version=2",
        "DROP TABLE ledger_reclaimed",
        "DROP TABLE ledger_reclaimed_counts",
        "DROP TABLE ledger_reclaimed_runs",
        "DROP TABLE ledger_reclaim_state",
    ] {
        let root = Root::with(4, &[2], Gone);
        doctor(&root.database, change);
        refused(&root, change);
    }
    let root = Root::new(4);
    for format in [3, 4] {
        doctor(&root.database, &format!("PRAGMA user_version={format}"));
        refused(&root, &format!("format {format} without the tables"));
    }
}

#[test]
fn r2_b_a_start_comes_up_over_reclaimed_records_and_appends_after_them() {
    let mut gone = reclaimed();
    let root = Root::with(RECORDS, &gone, Gone);
    let (ledger, timing) = root.open().expect("the start comes up");
    assert_eq!(
        timing.events,
        left(RECORDS, &gone).len() as u64,
        "the rows its tail read"
    );
    append(&ledger, 1);

    // The record before a running writer's head goes, and the writer appends after the head.
    root.reclaim(&[140], Gone);
    gone.push(140);
    append(&ledger, 1);
    ledger.close().expect("close the writer");
    root.writer().close().expect("the next start comes up");
    assert_eq!(
        sequences(&root.full().expect("every record left")),
        left(142, &gone)
    );

    for format in FORMATS {
        for lost in [vec![1], vec![23], (5..=12).collect()] {
            assert_eq!(
                named(Root::without(format, 24, &lost).open()),
                LOST,
                "{lost:?} lost in format {format}"
            );
        }
    }
    let root = Root::with(24, &(5..=11).collect::<Vec<_>>(), Gone);
    root.reclaim(&[12], Lost);
    assert_eq!(named(root.open()), LOST, "one lost right after the others");
    assert_eq!(named(Root::with(24, &[5], Kept).open()), BOTH);

    for root in [
        Root::without(FORMAL_FORMAT_VERSION, 24, &[24]),
        Root::without(RECLAIMED_FORMAT_VERSION, 24, &[24]),
        Root::with(24, &[24], Gone),
    ] {
        assert_eq!(
            named(root.open()),
            ("ledger_meta_mismatch", "verify_sqlite_head"),
            "the head's record always stays"
        );
    }
}

#[test]
fn r2_c_a_range_and_a_read_by_type_go_through_reclaimed_records() {
    let gone = reclaimed();
    let root = Root::with(RECORDS, &gone, Gone);
    let read = |after, through| root.range(after, through).expect("the range");
    assert_eq!(read(0, None), (left(RECORDS, &gone), RECORDS));
    assert_eq!(read(0, Some(4)), (vec![4], RECORDS));
    assert_eq!(read(59, Some(130)), (vec![], RECORDS), "no record is left");
    assert_eq!(read(100, Some(132)), (vec![131, 132], RECORDS));
    assert_eq!(read(RECORDS, None), (vec![], RECORDS), "after the head");
    // A probe follows each multiple of 5 that is none of 3.
    let probes = left(RECORDS, &gone)
        .into_iter()
        .filter(|sequence| {
            let before = sequence - 1;
            before.is_multiple_of(5) && !before.is_multiple_of(3)
        })
        .collect::<Vec<_>>();
    assert_eq!(root.probes().expect("the probes"), probes);

    for format in FORMATS {
        let root = Root::without(format, 24, &[9]);
        for (after, through) in [(0, None), (4, Some(6)), (24, None)] {
            assert_eq!(
                named(root.range(after, through)),
                LOST,
                "after {after} in format {format}"
            );
        }
        assert_eq!(named(root.probes()), LOST, "format {format}");
    }
    assert_eq!(named(Root::with(24, &[9], Kept).range(0, None)), BOTH);
}

#[test]
fn r2_d_the_bounded_verification_counts_the_reclaimed_records_before_its_tail() {
    let root = Root::with(RECORDS, &reclaimed(), Gone);
    let status = root.bounded(8).expect("the ledger is whole");
    let LedgerStorageStatus::Ready {
        head_sequence,
        prefix_reclaimed,
        ..
    } = &status
    else {
        panic!("a formal ledger: {status:?}");
    };
    assert_eq!((*head_sequence, *prefix_reclaimed), (RECORDS, false));
    // A root that was not migrated says nothing of an imported prefix, as before; every row could be
    // read, and this verification builds no retention state.
    for key in [
        "prefix_reclaimed",
        "reclaimed_unreadable_segments",
        "retention_unchecked",
    ] {
        assert_eq!(member(&status, key), None, "{key}");
    }
    assert_eq!(
        root.offline(8).expect("the offline opening"),
        (RECORDS, RECORDS as usize),
        "the reclaimed records are counted with the others"
    );

    // No row of the tail is concerned: the count alone finds it.
    for format in FORMATS {
        let root = Root::without(format, 24, &[5]);
        assert_eq!(named(root.bounded(8)), LOST, "format {format}");
        assert_eq!(named(root.offline(8)), LOST, "offline in format {format}");
    }
    root.reclaim(&[10], Lost);
    assert_eq!(named(root.bounded(8)), LOST, "one lost beside the others");
}

#[test]
fn r2_e_the_full_verification_and_the_evidence_openings_read_what_is_left() {
    let gone = reclaimed();
    let root = Root::with(RECORDS, &gone, Gone);
    let every = left(RECORDS, &gone);
    let (events, status) = root.verified().expect("every record left");
    assert_eq!(sequences(&events), every);
    // The receipt says what was not checked, and that every row could be read.
    assert_eq!(
        member(&status, "retention_unchecked"),
        Some(json!("records_reclaimed"))
    );
    assert_eq!(member(&status, "reclaimed_unreadable_segments"), None);
    let unchecked = (0, Some(LedgerRetentionUnchecked::RecordsReclaimed));
    let whole = root.evidence(None).expect("the evidence");
    assert_eq!(whole.events(), events);
    assert_eq!(untold(&whole), unchecked);
    let extent = whole.read_extent();
    assert_eq!(
        (
            extent.through_sequence,
            extent.head_sequence,
            extent.event_count
        ),
        (RECORDS, RECORDS, every.len())
    );
    // A prefix that ends among the reclaimed records goes to its declared end.
    let prefix = root.evidence(Some(100)).expect("the prefix");
    assert_eq!(sequences(prefix.events()), (4..=59).collect::<Vec<_>>());
    assert_eq!(untold(&prefix), unchecked);
    let extent = prefix.read_extent();
    assert_eq!(
        (extent.through_sequence, extent.head_sequence),
        (100, RECORDS)
    );

    // A prefix before the first reclaimed record has every one of its own.
    let root = Root::with(24, &[12], Gone);
    let prefix = root.evidence(Some(11)).expect("the prefix");
    assert_eq!(untold(&prefix), (0, None));

    for format in FORMATS {
        let root = Root::without(format, 24, &[12]);
        assert_eq!(named(root.full()), LOST, "format {format}");
        assert_eq!(named(root.evidence(None)), LOST, "format {format}");
        assert_eq!(named(root.evidence(Some(20))), LOST, "format {format}");
        assert_eq!(
            named(root.evidence(Some(12))),
            ("ledger_prefix_incomplete", "verify_sqlite_prefix"),
            "format {format}"
        );
    }
    let root = Root::with(24, &[12], Kept);
    assert_eq!(named(root.full()), BOTH);
    assert_eq!(named(root.evidence(None)), BOTH);

    // Records that name each other: three runs, the second without the record of its start.
    let directory = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(directory.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    let runs = (0..3)
        .map(|index| records.whole_run(instance, &format!("neutral.pack-{index}")))
        .collect::<Vec<_>>();
    let started = runs[1][2].sequence();
    ledger.close().expect("close the writer");
    let root = Root {
        database,
        directory,
    };
    root.reclaim(&[started], Gone);
    let events = root.full().expect("every record left");
    assert_eq!(sequences(&events), left(12, &[started]));
}

#[test]
fn r2_f_a_history_page_of_the_running_writer_steps_over_reclaimed_records() {
    let gone = (5..=12).collect::<Vec<_>>();
    for format in FORMATS {
        let root = Root::of(format, 24);
        let ledger = root.writer();
        let page = || ledger.query_page(EventQuery::default(), 0, 24, 100);
        if format == RECLAIMED_FORMAT_VERSION {
            root.reclaim(&gone, Gone);
            assert_eq!(sequences(&page().expect("the page")), left(24, &gone));
        }
        root.reclaim(&[20], Lost);
        assert_eq!(named(page()), LOST, "format {format}");
        // The page alone is refused: the writer goes on.
        append(&ledger, 1);
        ledger.close().expect("close the writer");
    }
}

#[test]
fn r2_g_a_record_is_checked_in_a_transaction_without_its_reclaimed_predecessor() {
    let missing = ("ledger_record_missing", "verify_transaction_event");
    for (format, outcome) in [
        (RECLAIMED_FORMAT_VERSION, Gone),
        (RECLAIMED_FORMAT_VERSION, Lost),
        (FORMAL_FORMAT_VERSION, Lost),
    ] {
        let root = Root::of(format, 24);
        let events = root.full().expect("every record");
        root.reclaim(&[10], outcome);
        assert_eq!(root.format(), format);
        let check = |event: &PersistedEvent| {
            let mut connection = connection(&root.database);
            let transaction = connection.transaction().expect("a transaction");
            let checked = verify_transaction_event(
                &root.database,
                &root.database.borrow_transaction(&transaction),
                event,
            );
            transaction.rollback().expect("nothing was written");
            checked
        };
        assert_eq!(events[10].sequence(), 11);
        if outcome == Gone {
            check(&events[10]).expect("its own row covers the hash it was chained with");
        } else {
            assert_eq!(named(check(&events[10])), missing, "format {format}");
        }
        check(&events[11]).expect("the one after it has its predecessor");
        assert_eq!(named(check(&events[9])), missing, "the record itself");
    }
}

#[test]
fn r2_h_the_release_source_reads_the_head_after_a_reclaimed_record() {
    let missing = ("ledger_record_missing", "verify_release_ledger_source");
    let found = Root::with(24, &[23], Gone).baseline();
    assert!(!found.expect("no baseline in the fixture"));
    for format in FORMATS {
        let root = Root::without(format, 24, &[23]);
        assert_eq!(named(root.baseline()), missing, "format {format}");
    }

    // By a locator. The fixture has no Release record: what it refuses of a record it read whole is
    // that record's type.
    let whole = (
        "release_ledger_source_type_unsupported",
        "verify_release_ledger_source",
    );
    for (format, outcome, after_it) in [
        (RECLAIMED_FORMAT_VERSION, Gone, whole),
        (RECLAIMED_FORMAT_VERSION, Lost, missing),
        (FORMAL_FORMAT_VERSION, Lost, missing),
    ] {
        let root = Root::of(format, 24);
        let events = root.full().expect("every record");
        root.reclaim(&[10], outcome);
        let case = format!("{outcome:?} in format {format}");
        assert_eq!(named(root.located(&events[10])), after_it, "{case}");
        assert_eq!(named(root.located(&events[11])), whole, "{case}");
    }
}

/// A start of the Runtime's writer of `root` whose scrub runs on `scrub` and, as the Runtime's does,
/// records in the ledger how far it is: no such record is due in the passes of these tests.
fn start(root: &Root, scrub: &Arc<SteppingScrubClock>) -> GlobalLedger {
    let progress =
        LedgerScrubProgressPolicy::new(10 * PASS_INTERVAL_MS, 7).expect("progress policy");
    let policy = LedgerScrubPolicy::new(ROWS_PER_SECOND, PAGE_ROWS, PASS_INTERVAL_MS)
        .expect("scrub policy")
        .with_progress(progress)
        .with_clock(Arc::clone(scrub) as Arc<dyn LedgerScrubClock>);
    let (ledger, _) = start_with(
        &root.database,
        &SteppingScrubClock::new(),
        LedgerWritePolicy::new(1, vec![0], 120_000, 1_000, 1_073_741_824).expect("write policy"),
        move |plan| plan.with_scrub(policy),
    );
    ledger
}

/// Pass `number` of the scrub, from 1, goes to its end: it waits for the next one.
fn pass_ends(scrub: &SteppingScrubClock, number: u64) {
    scrub.run_until(number * PASS_INTERVAL_MS - 1);
    assert!(scrub.wait_idle(GATE_WAIT), "the pass ends");
    assert!(!scrub.has_ended(), "the scrub goes on");
    assert_eq!(scrub.waits().last(), Some(&(number * PASS_INTERVAL_MS)));
}

#[test]
fn r2_i_a_pass_of_the_scrub_goes_through_reclaimed_records_to_the_head() {
    let gone = (9..=40).collect::<Vec<_>>();
    for (format, outcome, finding) in [
        (RECLAIMED_FORMAT_VERSION, Gone, None),
        (RECLAIMED_FORMAT_VERSION, Lost, Some(LOST)),
        (FORMAL_FORMAT_VERSION, Lost, Some(LOST)),
        (RECLAIMED_FORMAT_VERSION, Kept, Some(BOTH)),
    ] {
        let root = Root::of(format, 70);
        let scrub = SteppingScrubClock::new();
        let ledger = start(&root, &scrub);
        let head = head_of(&ledger);
        assert!(scrub.wait_idle(GATE_WAIT), "the first pass is due");
        root.reclaim(&gone, outcome);
        let Some(finding) = finding else {
            pass_ends(&scrub, 1);
            assert!(ledger.scrub_finding().is_none(), "nothing found");
            // The pass's own wait, one for each chunk and the next pass's: the four chunks without a
            // row took their time as the others did.
            assert_eq!(scrub.waits().len() as u64, head.div_ceil(PAGE) + 2);
            ledger.close().expect("close the writer");
            continue;
        };
        let case = format!("{outcome:?} in format {format}");
        scrub.run_until(PASS_INTERVAL_MS - 1);
        assert!(scrub.wait_idle(GATE_WAIT), "{case}: the scrub stops");
        assert!(scrub.has_ended(), "{case}: at its finding");
        let found = ledger.scrub_finding().expect("the scrub's finding");
        assert!(found.is_fatal(), "{case}: which stops the Runtime");
        assert_eq!((found.code(), found.operation()), finding, "{case}");
        let detail = found.detail().unwrap_or_default();
        assert!(
            detail.contains("after_sequence=8") && detail.contains("phase=scrub"),
            "{case}: {detail}"
        );
        ledger.close().expect("close the writer");
    }
}

/// The records of the ledger that say that a row of the reclaimed records cannot be trusted.
fn recorded(ledger: &GlobalLedger) -> Vec<PersistedEvent> {
    let health = EventQuery {
        event_type: Some(EventType::LedgerHealthObserved),
        ..EventQuery::default()
    };
    let mut records = ledger.query(health).expect("the health records");
    records.retain(|record| {
        record
            .payload()
            .outcome()
            .is_some_and(|outcome| outcome.is(LedgerCode::LedgerReclaimedSegmentUnreadable))
    });
    records
}

#[test]
fn r2_j_an_unreadable_row_of_the_reclaimed_records_is_said_and_stops_nothing() {
    let gone = reclaimed();
    for (change, check) in [
        ("integrity_tag='changed'", "integrity_tag"),
        ("bits=zeroblob(3)", "length"),
    ] {
        let root = Root::with(RECORDS, &gone, Gone);
        doctor(
            &root.database,
            &format!("UPDATE ledger_reclaimed SET {change} WHERE segment=0"),
        );
        // Every offline read that passes says that nothing is known of one segment.
        let unreadable = |status: &LedgerStorageStatus| {
            member(status, "reclaimed_unreadable_segments").and_then(|segments| segments.as_u64())
        };
        let status = root.bounded(8).expect("the bounded verification");
        assert_eq!(unreadable(&status), Some(1), "{check}");
        let (events, status) = root.verified().expect("the full verification");
        assert_eq!(sequences(&events), left(RECORDS, &gone));
        assert_eq!(unreadable(&status), Some(1), "{check}");
        let segments = |prefix| untold(&root.evidence(prefix).expect("the evidence")).0;
        assert_eq!((segments(None), segments(Some(20))), (1, 1), "{check}");

        let scrub = SteppingScrubClock::new();
        let ledger = start(&root, &scrub);
        append(&ledger, 1);
        for pass in 1..=2 {
            pass_ends(&scrub, pass);
            assert!(ledger.scrub_finding().is_none(), "{check}: nothing found");
            let said = ledger
                .take_storage_reports()
                .into_iter()
                .filter(|report| {
                    report
                        .outcome
                        .is(LedgerCode::LedgerReclaimedSegmentUnreadable)
                })
                .collect::<Vec<_>>();
            let [report] = said.as_slice() else {
                panic!("{check}: once in pass {pass}: {said:?}");
            };
            let value = |key| report.outcome.value(key).and_then(Value::as_u64);
            assert_eq!(
                (value("ledger_sequence"), value("count")),
                (Some(1), Some(64))
            );
            assert_eq!(
                report.developer,
                format!(
                    "table=ledger_reclaimed segment=0 check={check} first_sequence=1 last_sequence=64"
                )
            );
            // And a warning of the ledger itself, one more with each pass.
            let records = recorded(&ledger);
            assert_eq!(records.len() as u64, pass, "{check}: {records:?}");
            for record in &records {
                assert_eq!(record.severity(), EventSeverity::Warning, "{check}");
                let outcome = record.payload().outcome().expect("its outcome");
                let value = |key| outcome.value(key).and_then(Value::as_u64);
                assert_eq!(
                    (value("ledger_sequence"), value("count")),
                    (Some(1), Some(64))
                );
            }
        }
        append(&ledger, 1);
        ledger.close().expect("close the writer");

        // A record lost in that segment is not told from a reclaimed one, and the receipt goes on to
        // say so; in another segment it is told.
        root.reclaim(&[30], Lost);
        let status = root.bounded(8).expect("nothing is known of its segment");
        assert_eq!(unreadable(&status), Some(1), "{check}");
        root.reclaim(&[131], Lost);
        assert_eq!(named(root.bounded(8)), LOST, "{check}");
    }

    // A prefix says nothing of a segment after it.
    let root = Root::with(RECORDS, &gone, Gone);
    doctor(
        &root.database,
        "UPDATE ledger_reclaimed SET records=records+1 WHERE segment=2",
    );
    let segments = |prefix| untold(&root.evidence(prefix).expect("the evidence")).0;
    assert_eq!((segments(Some(100)), segments(None)), (0, 1));
}

#[test]
fn r2_k_the_usage_tally_counts_the_records_left_after_the_last_one_counted() {
    let failed = LedgerUsageTallyLine::Failed {
        cause: ("sequence_discontinuity", "ledger_usage_tally"),
        detail: None,
        waiting_records: 0,
    };
    for (format, outcome, said, records) in [
        (RECLAIMED_FORMAT_VERSION, Gone, vec![], 34),
        (RECLAIMED_FORMAT_VERSION, Lost, vec![failed.clone()], 0),
        (FORMAL_FORMAT_VERSION, Lost, vec![failed], 0),
    ] {
        let root = Root::of(format, 40);
        doctor(
            &root.database,
            "DELETE FROM ledger_usage_tally; DELETE FROM ledger_usage_segments;",
        );
        root.reclaim(&(5..=10).collect::<Vec<_>>(), outcome);
        let lines = Arc::new(UsageTallyLines::default());
        let mut tally = UsageTally::open(&root.database, 40, Arc::clone(&lines));
        let case = format!("{outcome:?} in format {format}");
        assert_eq!(lines.take(), said, "{case}");
        tally.close(&root.database);
        let counted = usage_tally::read(&root.database, 0)
            .expect("the usage tally")
            .segments
            .iter()
            .map(|segment| segment.records)
            .sum::<u64>();
        assert_eq!(counted, records, "{case}");
    }
}

/// A subscription of `ledger` after `after`, replayed in pages of four records.
fn subscribe(ledger: &GlobalLedger, after: u64) -> LedgerSubscription {
    ledger
        .subscribe_with_options(
            SubscriptionCursor {
                after_sequence: after,
            },
            SubscriptionOptions::new(4).expect("subscription options"),
        )
        .expect("the subscription")
}

/// The sequences of the next `events` records `subscription` delivers.
fn received(subscription: &mut LedgerSubscription, events: usize) -> Vec<u64> {
    (0..events)
        .map(|_| {
            subscription
                .recv_timeout(GATE_WAIT)
                .expect("the next record")
                .sequence()
        })
        .collect()
}

#[test]
fn r2_l_a_subscription_replays_over_reclaimed_records_into_live_delivery() {
    let gone = (1..=2).chain(5..=16).chain([29]).collect::<Vec<_>>();
    let root = Root::with(30, &gone, Gone);
    let ledger = root.writer();
    let mut subscription = subscribe(&ledger, 0);
    let replayed = left(30, &gone);
    assert_eq!(received(&mut subscription, replayed.len()), replayed);
    append(&ledger, 2);
    assert_eq!(received(&mut subscription, 2), [31, 32]);
    assert_eq!(
        received(&mut subscribe(&ledger, 7), 3),
        [17, 18, 19],
        "a cursor among them"
    );
    ledger.close().expect("close the writer");

    // What a replay is to end with goes after the subscription began: its last page has no record.
    let root = Root::new(8);
    let ledger = root.writer();
    let mut subscription = subscribe(&ledger, 0);
    append(&ledger, 1);
    root.reclaim(&[5, 6, 7, 8], Gone);
    assert_eq!(received(&mut subscription, 4), [1, 2, 3, 4]);
    assert_eq!(received(&mut subscription, 1), [9], "the live record");
    assert_eq!(subscription.resume_cursor().after_sequence, 9);
    ledger.close().expect("close the writer");

    // Lost there, after a full page or within one, alone or beside reclaimed records: what comes
    // before the lost one is handed out, and the replay is refused at it, for good.
    let invalid = ("subscription_replay_invalid", "validate_replay_page");
    for (format, gone, lost, before) in [
        (FORMAL_FORMAT_VERSION, vec![], vec![5, 6, 7, 8], 4),
        (FORMAL_FORMAT_VERSION, vec![], vec![3, 4, 5, 6, 7, 8], 2),
        (FORMAL_FORMAT_VERSION, vec![], vec![8], 7),
        (RECLAIMED_FORMAT_VERSION, vec![], vec![5, 6, 7, 8], 4),
        (RECLAIMED_FORMAT_VERSION, vec![], vec![3, 4, 5, 6, 7, 8], 2),
        (RECLAIMED_FORMAT_VERSION, vec![3, 4], vec![5, 6, 7, 8], 2),
        (RECLAIMED_FORMAT_VERSION, vec![4, 5, 6, 7, 8], vec![3], 2),
    ] {
        let case = format!("{lost:?} lost and {gone:?} reclaimed in format {format}");
        let root = Root::of(format, 8);
        let ledger = root.writer();
        let mut subscription = subscribe(&ledger, 0);
        append(&ledger, 1);
        let mut other = subscribe(&ledger, 9);
        if !gone.is_empty() {
            root.reclaim(&gone, Gone);
        }
        root.reclaim(&lost, Lost);
        assert_eq!(root.format(), format, "{case}");
        let handed_out = (1..=before).collect::<Vec<u64>>();
        assert_eq!(
            received(&mut subscription, handed_out.len()),
            handed_out,
            "{case}"
        );
        for _ in 0..2 {
            assert_eq!(
                named(subscription.recv_timeout(GATE_WAIT)),
                invalid,
                "{case}"
            );
        }
        // That subscription alone: the writer and the others go on.
        append(&ledger, 1);
        assert_eq!(received(&mut other, 1), [10], "{case}");
        ledger.close().expect("close the writer");
    }

    // One lost between two records of a page.
    for format in FORMATS {
        let root = Root::of(format, 12);
        let ledger = root.writer();
        root.reclaim(&[6], Lost);
        let mut subscription = subscribe(&ledger, 0);
        assert_eq!(received(&mut subscription, 4), [1, 2, 3, 4]);
        assert_eq!(
            named(subscription.recv_timeout(GATE_WAIT)),
            LOST,
            "format {format}"
        );
        ledger.close().expect("close the writer");
    }
}

#[test]
fn r2_m_the_size_sample_leaves_reclaimed_records_out_and_an_archive_plan_refuses_them() {
    let root = Root::with(24, &[5, 23], Gone);
    let maintenance = root.maintenance();
    let (_, usage) = maintenance.usage(root.path()).expect("the size sample");
    let sample = usage.canonical_record_sample;
    assert_eq!(
        (
            sample.first_sequence,
            sample.last_sequence,
            sample.sample_count
        ),
        (Some(1), Some(24), 22)
    );
    let archive = |maintenance: &LedgerMaintenance, root: &Root, after, through| {
        maintenance
            .archive_segment(root.path(), after, through)
            .map(|segment| segment.records.len())
    };
    let records = archive(&maintenance, &root, 6, 22).expect("a whole stretch");
    assert_eq!(records, 16);
    for (after, through) in [(0, 24), (5, 10)] {
        // The second wants the record before its first one.
        let refused = archive(&maintenance, &root, after, through);
        assert_eq!(named(refused), LOST, "after {after}");
    }
    maintenance.close().expect("close the maintenance owner");

    for format in FORMATS {
        let root = Root::without(format, 24, &[5]);
        let maintenance = root.maintenance();
        assert_eq!(
            named(maintenance.usage(root.path())),
            ("ledger_record_missing", "read_sqlite_row"),
            "format {format}"
        );
        for (after, through) in [(0, 24), (5, 10)] {
            let refused = archive(&maintenance, &root, after, through);
            assert_eq!(named(refused), LOST, "after {after} in format {format}");
        }
        maintenance.close().expect("close the maintenance owner");
    }
}

#[test]
fn r2_n_a_ledger_of_format_2_is_the_same_file_from_its_open_to_its_close() {
    let root = Root::new(70);
    // The writer of the records counted the last of them at its close, so the open after it, the first
    // one here, has none to take up and nothing of the usage tally to write.
    let counted = usage_tally::read(&root.database, 0).expect("the usage tally");
    let counted = counted.segments.iter().map(|segment| segment.records);
    assert_eq!(counted.sum::<u64>(), 70);

    root.cut_log();
    let before = root.file();
    let unwritten = |read: &str| assert_eq!(root.log_bytes(), 0, "{read} wrote a page");

    let every = left(70, &[]);
    for open in ["the first open", "the next one"] {
        let ledger = root.writer();
        unwritten(open);
        let page = ledger
            .query_page(EventQuery::default(), 0, 70, 100)
            .expect("the page");
        assert_eq!(sequences(&page), every);
        unwritten("a history page");
        assert_eq!(received(&mut subscribe(&ledger, 0), 70), every);
        unwritten("a replay");
        ledger.close().expect("close the writer");
        unwritten("a close");
    }

    let events = root.full().expect("every record");
    assert_eq!(sequences(&events), every);
    unwritten("the full verification");
    root.bounded(8).expect("the bounded verification");
    unwritten("the bounded verification");
    root.offline(8).expect("the offline opening");
    unwritten("the offline opening");
    assert_eq!(root.range(0, None).expect("the range"), (every.clone(), 70));
    unwritten("a range");
    root.probes().expect("the probes");
    unwritten("a read by type");
    let evidence = root.evidence(Some(30)).expect("the prefix");
    assert_eq!(sequences(evidence.events()), every[..30]);
    unwritten("an evidence opening");
    assert!(!root.baseline().expect("no baseline in the fixture"));
    assert!(root.located(&events[10]).is_err(), "no Release record");
    unwritten("the release source");
    let maintenance = root.maintenance();
    maintenance.usage(root.path()).expect("the size sample");
    unwritten("the size sample");
    maintenance
        .archive_segment(root.path(), 0, 70)
        .expect("an archive's plan");
    unwritten("an archive's plan");
    maintenance.close().expect("close the maintenance owner");

    assert_eq!(root.format(), FORMAL_FORMAT_VERSION);
    assert_eq!(
        stored_tables(&connection(&root.database)).expect("the tables"),
        (4, 0),
        "none of the four"
    );
    assert!(root.file() == before, "the file is not the same");
}

#[test]
fn r2_o_counting_the_rows_of_a_segment_reads_by_the_primary_key() {
    let check = check_plan(COUNT_STORED);
    assert!(check.violations.is_empty(), "{check:?}");
}
