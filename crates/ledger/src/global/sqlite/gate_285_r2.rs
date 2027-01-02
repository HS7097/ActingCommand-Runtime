// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285 R2 (`contracts/ledger-observer.md` §11.12): every reader that wants all of a
// ledger's records, on a ledger that is without some. Each reader meets such records reclaimed
// (their rows gone, their sequences recorded), and it goes on; lost (their rows gone, nothing
// recorded), and it refuses with the code and the operation it always had; and, where it looks at
// each row, recorded as reclaimed with their rows still there, which is `ledger_index_mismatch`.
// - (a) a ledger has format 3 and the four tables, or format 2 and none of them; any other pair, and
//   format 4, is `ledger_schema_incomplete`, at the start, for the verification and for the release
//   source;
// - (b) the start, over a tail with reclaimed records at its first record, across whole segments and
//   right before the head, comes up, counts the rows it read, and appends; so does a running writer
//   after the record before its head went; a ledger without its head's record is refused, recorded
//   or not, for that one always stays;
// - (c) a range read, one whose every record is reclaimed and one that begins at the head, and a
//   read of one event type;
// - (d) `ledger-maintenance verify` without flags: the count of the sequences alone finds a lost
//   record older than its tail;
// - (e) `verify --full`, the evidence openings, whole and with a prefix that ends among reclaimed
//   records, and the frame view they build, also of a run without its start record;
// - (f) a page of the running writer's history;
// - (g) a record checked inside a transaction, and (h) the release source's read, each of a record
//   whose predecessor is gone;
// - (i) a pass of the scrub goes through four chunks without a row to the head, a chunk's time each;
// - (j) a row of `ledger_reclaimed` that cannot be trusted, changed or too short: the start comes up
//   and appends, both verifications pass, and each pass of the scrub says it once and finds nothing;
// - (k) the usage tally counts the records after the last one it counted;
// - (l) a subscription's replay begins, goes on and ends with reclaimed records, over a page without
//   a record, and goes over into live delivery; a cursor among them resumes after them;
// - (m) the size sample leaves reclaimed records out, and an archive's plan refuses them, for it
//   measures whole segments;
// - (n) a ledger of format 2, opened, read by all of these and closed, is the same file to the byte;
// - (o) the statement that counts a segment's rows passes the plan rule (`plan_check`).
//
// Real formal SQLite roots; fixed timestamps; the scrub runs on a stepping clock the test drives, so
// no wait follows the wall clock. `GATE_WAIT` only bounds a broken run. In tests a segment is 64
// records and a range is read four rows at a time.

use super::gate_285_m1::append;
use super::gate_468_s1::{AT_MS, OWNER, Records, connection, doctor, formal_root};
use super::gate_468_s2a::{
    GATE_WAIT, PAGE, PAGE_ROWS, PASS_INTERVAL_MS, ROWS_PER_SECOND, head_of, start_with,
};
use super::plan_check::check_plan;
use super::reclaimed::COUNT_STORED;
use super::usage_tally::{self, SEGMENT_RECORDS, UsageTally, UsageTallyLines};
use super::*;
use crate::global::retention::full_frame_view;
use crate::global::{
    FrameRetentionSwitches, GlobalLedger, GlobalLedgerEvidence, GlobalLedgerEvidenceConfig,
    GlobalLedgerRangeRequest, LedgerMaintenance, LedgerScrubClock, LedgerScrubPolicy,
    LedgerStorageStatus, LedgerSubscription, LedgerUsageTallyLine, LedgerWritePolicy,
    ReclaimForTest, SteppingScrubClock, SubscriptionOptions, reclaim_for_test,
};
use ReclaimForTest::{Kept, Lost, Reclaimed as Gone};
use actingcommand_contract::SubscriptionCursor;
use actingcommand_runtime_database::{DATABASE_FILE, MaintenanceLimits};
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

fn named<T>(read: GlobalLedgerResult<T>) -> Named {
    match read {
        Ok(_) => panic!("the read is refused"),
        Err(error) => (error.code(), error.operation()),
    }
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

    /// `ledger-maintenance verify --full`.
    fn full(&self) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        let maintenance = self.maintenance();
        let verified = maintenance
            .verify_formal(&self.database, &mut LedgerOpenTiming::default())
            .map(|(events, _)| events);
        maintenance.close().expect("close the maintenance owner");
        verified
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

    /// The database file once its log is copied back into it.
    fn file(&self) -> Vec<u8> {
        connection(&self.database)
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .expect("the log is copied back");
        std::fs::read(self.path().join(DATABASE_FILE)).expect("the database file")
    }
}

#[test]
fn r2_a_a_ledger_has_format_3_with_its_four_tables_or_format_2_without_them() {
    // Format 3 with its tables and no record reclaimed yet.
    let root = Root::with(8, &[], Gone);
    assert!(has_schema(&root.database).expect("a ledger"));
    assert_eq!(sequences(&root.full().expect("every record")), left(8, &[]));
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

    for lost in [vec![1], vec![23], (5..=12).collect()] {
        assert_eq!(
            named(Root::with(24, &lost, Lost).open()),
            LOST,
            "{lost:?} lost"
        );
    }
    let root = Root::with(24, &(5..=11).collect::<Vec<_>>(), Gone);
    root.reclaim(&[12], Lost);
    assert_eq!(named(root.open()), LOST, "one lost right after the others");
    assert_eq!(named(Root::with(24, &[5], Kept).open()), BOTH);

    for outcome in [Gone, Lost] {
        assert_eq!(
            named(Root::with(24, &[24], outcome).open()),
            ("ledger_meta_mismatch", "verify_sqlite_head"),
            "the head's record {outcome:?}"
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

    let root = Root::with(24, &[9], Lost);
    for (after, through) in [(0, None), (4, Some(6)), (24, None)] {
        assert_eq!(named(root.range(after, through)), LOST, "after {after}");
    }
    assert_eq!(named(root.probes()), LOST);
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
    // A root that was not migrated says nothing of an imported prefix, as before.
    let text = serde_json::to_value(&status).expect("the status");
    assert!(text.get("prefix_reclaimed").is_none(), "{text}");

    // No row of the tail is concerned: the count alone finds it.
    assert_eq!(named(Root::with(24, &[5], Lost).bounded(8)), LOST);
    root.reclaim(&[10], Lost);
    assert_eq!(named(root.bounded(8)), LOST, "one lost beside the others");
}

#[test]
fn r2_e_the_full_verification_and_the_evidence_openings_read_what_is_left() {
    let gone = reclaimed();
    let root = Root::with(RECORDS, &gone, Gone);
    let every = left(RECORDS, &gone);
    let events = root.full().expect("every record left");
    assert_eq!(sequences(&events), every);
    let whole = root.evidence(None).expect("the evidence");
    assert_eq!(whole.events(), events);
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
    let extent = prefix.read_extent();
    assert_eq!(
        (extent.through_sequence, extent.head_sequence),
        (100, RECORDS)
    );

    let root = Root::with(24, &[12], Lost);
    assert_eq!(named(root.full()), LOST);
    assert_eq!(named(root.evidence(None)), LOST);
    assert_eq!(named(root.evidence(Some(20))), LOST);
    assert_eq!(
        named(root.evidence(Some(12))),
        ("ledger_prefix_incomplete", "verify_sqlite_prefix")
    );
    let root = Root::with(24, &[12], Kept);
    assert_eq!(named(root.full()), BOTH);
    assert_eq!(named(root.evidence(None)), BOTH);

    // Records that name each other: three runs, the second without the record of its start. The
    // retention state is rebuilt from what is left, and the frame view with it.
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
    let switches = FrameRetentionSwitches::default();
    let evidence = root.evidence(None).expect("the evidence");
    let view = evidence
        .frame_retention_view(AT_MS, switches)
        .expect("the evidence's frame view");
    assert!(view.frames.is_empty(), "the fixture has no frame");
    let reference =
        full_frame_view(&events, AT_MS, switches, &mut |_| Ok(())).expect("the full frame view");
    assert!(reference.frames.is_empty(), "the fixture has no frame");
}

#[test]
fn r2_f_a_history_page_of_the_running_writer_steps_over_reclaimed_records() {
    let gone = (5..=12).collect::<Vec<_>>();
    let root = Root::new(24);
    let ledger = root.writer();
    let page = || ledger.query_page(EventQuery::default(), 0, 24, 100);
    root.reclaim(&gone, Gone);
    assert_eq!(sequences(&page().expect("the page")), left(24, &gone));
    root.reclaim(&[20], Lost);
    assert_eq!(named(page()), LOST);
}

#[test]
fn r2_g_a_record_is_checked_in_a_transaction_without_its_reclaimed_predecessor() {
    let missing = ("ledger_record_missing", "verify_transaction_event");
    for outcome in [Gone, Lost] {
        let root = Root::new(24);
        let events = root.full().expect("every record");
        root.reclaim(&[10], outcome);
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
            assert_eq!(named(check(&events[10])), missing);
        }
        check(&events[11]).expect("the one after it has its predecessor");
        assert_eq!(named(check(&events[9])), missing, "the record itself");
    }
}

#[test]
fn r2_h_the_release_source_reads_the_head_after_a_reclaimed_record() {
    let found = Root::with(24, &[23], Gone).baseline();
    assert!(!found.expect("no baseline in the fixture"));
    assert_eq!(
        named(Root::with(24, &[23], Lost).baseline()),
        ("ledger_record_missing", "verify_release_ledger_source")
    );
}

/// A start of the Runtime's writer of `root` whose scrub runs on `scrub`.
fn start(root: &Root, scrub: &Arc<SteppingScrubClock>) -> GlobalLedger {
    let policy = LedgerScrubPolicy::new(ROWS_PER_SECOND, PAGE_ROWS, PASS_INTERVAL_MS)
        .expect("scrub policy")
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
    for (outcome, finding) in [(Gone, None), (Lost, Some(LOST)), (Kept, Some(BOTH))] {
        let root = Root::new(70);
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
        scrub.run_until(PASS_INTERVAL_MS - 1);
        assert!(scrub.wait_idle(GATE_WAIT), "{outcome:?}: the scrub stops");
        let found = ledger.scrub_finding().expect("the scrub's finding");
        assert_eq!((found.code(), found.operation()), finding, "{outcome:?}");
        let detail = found.detail().unwrap_or_default();
        assert!(
            detail.contains("after_sequence=8") && detail.contains("phase=scrub"),
            "{outcome:?}: {detail}"
        );
        ledger.close().expect("close the writer");
    }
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
        root.bounded(8).expect("the bounded verification");
        assert_eq!(
            sequences(&root.full().expect("the full verification")),
            left(RECORDS, &gone)
        );

        let scrub = SteppingScrubClock::new();
        let ledger = start(&root, &scrub);
        append(&ledger, 1);
        for pass in 1..=2 {
            pass_ends(&scrub, pass);
            assert!(ledger.scrub_finding().is_none(), "{check}: nothing found");
            let said = ledger
                .take_storage_reports()
                .into_iter()
                .filter(|report| report.outcome.is(LedgerCode::LedgerReclaimedUnreadable))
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
        }
        append(&ledger, 1);
        ledger.close().expect("close the writer");

        // A record lost in that segment is not told from a reclaimed one; in another it is.
        root.reclaim(&[30], Lost);
        root.bounded(8).expect("nothing is known of its segment");
        root.reclaim(&[131], Lost);
        assert_eq!(named(root.bounded(8)), LOST, "{check}");
    }
}

#[test]
fn r2_k_the_usage_tally_counts_the_records_left_after_the_last_one_counted() {
    let failed = LedgerUsageTallyLine::Failed {
        cause: ("sequence_discontinuity", "ledger_usage_tally"),
        detail: None,
        waiting_records: 0,
    };
    for (outcome, said, records) in [(Gone, vec![], 34), (Lost, vec![failed], 0)] {
        let root = Root::new(40);
        doctor(
            &root.database,
            "DELETE FROM ledger_usage_tally; DELETE FROM ledger_usage_segments;",
        );
        root.reclaim(&(5..=10).collect::<Vec<_>>(), outcome);
        let lines = Arc::new(UsageTallyLines::default());
        let mut tally = UsageTally::open(&root.database, 40, Arc::clone(&lines));
        assert_eq!(lines.take(), said, "{outcome:?}");
        tally.close(&root.database);
        let counted = usage_tally::read(&root.database, 0)
            .expect("the usage tally")
            .segments
            .iter()
            .map(|segment| segment.records)
            .sum::<u64>();
        assert_eq!(counted, records, "{outcome:?}");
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
    for outcome in [Gone, Lost] {
        let root = Root::new(8);
        let ledger = root.writer();
        let mut subscription = subscribe(&ledger, 0);
        append(&ledger, 1);
        root.reclaim(&[5, 6, 7, 8], outcome);
        assert_eq!(received(&mut subscription, 4), [1, 2, 3, 4]);
        if outcome == Gone {
            assert_eq!(received(&mut subscription, 1), [9], "the live record");
            assert_eq!(subscription.resume_cursor().after_sequence, 9);
        } else {
            let invalid = ("subscription_replay_invalid", "validate_replay_page");
            assert_eq!(named(subscription.recv_timeout(GATE_WAIT)), invalid);
            assert_eq!(named(subscription.recv_timeout(GATE_WAIT)), invalid);
        }
    }

    // One lost between two records of a page.
    let root = Root::new(12);
    let ledger = root.writer();
    root.reclaim(&[6], Lost);
    let mut subscription = subscribe(&ledger, 0);
    assert_eq!(received(&mut subscription, 4), [1, 2, 3, 4]);
    assert_eq!(named(subscription.recv_timeout(GATE_WAIT)), LOST);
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
    let archive = |after, through| {
        maintenance
            .archive_segment(root.path(), after, through)
            .map(|segment| segment.records.len())
    };
    assert_eq!(archive(6, 22).expect("a whole stretch"), 16);
    assert_eq!(named(archive(0, 24)), LOST);
    assert_eq!(named(archive(5, 10)), LOST, "the record before its first");
    maintenance.close().expect("close the maintenance owner");

    let root = Root::with(24, &[5], Lost);
    let maintenance = root.maintenance();
    assert_eq!(
        named(maintenance.usage(root.path())),
        ("ledger_record_missing", "read_sqlite_row")
    );
    maintenance.close().expect("close the maintenance owner");
}

#[test]
fn r2_n_a_ledger_of_format_2_is_the_same_file_from_its_open_to_its_close() {
    let root = Root::new(70);
    // What the first writer left to the next open, such as its last counts, is done by this one.
    root.writer().close().expect("close the writer");
    let before = root.file();

    let ledger = root.writer();
    let every = left(70, &[]);
    let page = ledger
        .query_page(EventQuery::default(), 0, 70, 100)
        .expect("the page");
    assert_eq!(sequences(&page), every);
    assert_eq!(received(&mut subscribe(&ledger, 0), 70), every);
    ledger.close().expect("close the writer");
    root.bounded(8).expect("the bounded verification");
    assert_eq!(sequences(&root.full().expect("every record")), every);
    assert_eq!(root.range(0, None).expect("the range"), (every.clone(), 70));
    root.probes().expect("the probes");
    let evidence = root.evidence(Some(30)).expect("the prefix");
    assert_eq!(sequences(evidence.events()), every[..30]);
    assert!(!root.baseline().expect("no baseline in the fixture"));

    let connection = connection(&root.database);
    assert_eq!(
        format_version(&connection).expect("the format"),
        FORMAL_FORMAT_VERSION
    );
    assert_eq!(
        stored_tables(&connection).expect("the tables"),
        (4, 0),
        "none of the four"
    );
    drop(connection);
    assert!(root.file() == before, "the file is not the same");
}

#[test]
fn r2_o_counting_the_rows_of_a_segment_reads_by_the_primary_key() {
    let check = check_plan(COUNT_STORED);
    assert!(check.violations.is_empty(), "{check:?}");
}
