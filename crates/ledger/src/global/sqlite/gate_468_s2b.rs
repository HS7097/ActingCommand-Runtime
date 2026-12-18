// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #468 S2b (`contracts/ledger-observer.md` §11.9): the scrub checks the run index inside
// its extent, the run index's fill resets it after a finding, and `ledger-maintenance verify
// --full` checks it too.
// - (a) a right index: a whole pass finds nothing, and the fill does not reset it;
// - (b) a row changed (two, in two chunks), deleted or added inside the extent: one non-fatal
//   finding a pass naming the first sequence, its chunk's start and `phase=scrub`; the scrub
//   writes nothing to the index and its pass goes to its end; the fill resets the index after
//   the head at its next step and fills it back from there while the writer appends and its
//   batches extend the extent; the lines are the finding, building, complete;
// - (c) the scrub finds while the fill holds a page's read: the page is dropped, never written
//   into the extent the reset leaves, and the index is filled back from the head;
// - (d) a reset whose statement fails: one finding of the fill, tried again after a wait that
//   doubles and taken back whole each time; once the fault is gone the index is filled back;
// - (e) records outside the extent (the part the fill has not reached) are not compared;
// - (f) `ledger-maintenance verify --full` passes a right index, fails on a changed row with its
//   sequence and writes nothing, and passes a root without the run index's tables;
// - (g) the statement the checks add passes the plan rule, by the table's key with both bounds;
// - (h) an extent the scrub cannot read (its row gone) is one finding a pass, and the fill resets
//   the index;
// - (i) an extent the fill itself cannot trust (past the head) is its own finding, and it resets
//   the index at once instead of stopping until the next open;
// - (j) each chunk reads the extent anew: the scrub held inside its first chunk while the fill
//   resets the index and fills two pages, the rest of the pass finds nothing, and the only finding
//   is the fill's own;
// - (k) a read of the database that fails in the check is one finding with its cause, the fill
//   does not reset, the index stays as it was and the chain's pass goes to its end; the next pass
//   compares again;
// - (l) a direction a record stopped (one whose row cannot be derived, through a test gate, as no
//   record the writer appends can be) is walked again after a reset: the fill fills down to the
//   record again, which stops it and is said again;
// - (m) `verify --full` does not compare a root whose extent table has no row, and passes it.
//
// Real formal SQLite roots; fixed timestamps. The fill and the scrub run on stepping clocks of
// their own that the test drives, so no wait follows the wall clock. `GATE_WAIT` only bounds a
// broken run.

use super::gate_468_s1::{
    AT_MS, Records, derived, doctor, extent, formal_root, rows, verified_records,
};
use super::gate_468_s2a::{
    GATE_WAIT, PAGE, PAGE_MS, PAGE_ROWS, PASS_INTERVAL_MS, ROWS_PER_SECOND, building, complete,
    fill_of, finding, head_of, said, settled, start_with, without_run_index,
};
use super::plan_check::check_plan;
use super::run_facts::{
    CHECK_STATEMENTS, LedgerRunFactsCheckFaultGate, LedgerRunFactsUnderivableGate,
};
use super::*;
use crate::global::{
    GlobalLedger, LedgerMaintenance, LedgerRunFactsReport, LedgerScrubClock, LedgerScrubPolicy,
    LedgerWritePolicy, SteppingScrubClock,
};
use actingcommand_runtime_database::MaintenanceLimits;
use std::path::Path;

/// The scrub's chunks (`scrub_chunk_rows`, a page's rows).
const CHUNK: u64 = PAGE;
/// The whole runs of a root whose index is complete: several chunks of the scrub.
const RUNS: usize = 10;
/// The reset cannot delete the extent row.
const KEEP_EXTENT: &str = "CREATE TRIGGER gate_468_s2b_keep BEFORE DELETE ON ledger_run_facts_extent BEGIN SELECT RAISE(ABORT, 'gate-468-s2b-fixture'); END;";

/// A start of the Runtime's writer of `database` as S2a's, its run index fill on `fill` and its
/// scrub on `scrub`, both clocks the test drives.
fn start(
    database: &Arc<RuntimeDatabase>,
    fill: &Arc<SteppingScrubClock>,
    scrub: &Arc<SteppingScrubClock>,
) -> GlobalLedger {
    let policy = LedgerScrubPolicy::new(ROWS_PER_SECOND, PAGE_ROWS, PASS_INTERVAL_MS)
        .expect("scrub policy")
        .with_clock(Arc::clone(scrub) as Arc<dyn LedgerScrubClock>);
    let (ledger, _) = start_with(
        database,
        fill,
        LedgerWritePolicy::new(1, vec![0], 120_000, 1_000, 1_073_741_824).expect("write policy"),
        move |plan| plan.with_scrub(policy),
    );
    ledger
}

/// A closed formal root with `runs` whole runs on one instance, its index complete; the records
/// of each run (dispatch, admission, start, terminal).
fn complete_root(dir: &Path, runs: usize) -> (Arc<RuntimeDatabase>, Vec<Vec<PersistedEvent>>) {
    let (database, ledger) = formal_root(dir);
    let records = Records::new(&ledger);
    let instance = records.instance();
    let written = (0..runs)
        .map(|index| records.whole_run(instance, &format!("neutral.pack-{index}")))
        .collect();
    ledger.close().expect("close the writer");
    (database, written)
}

/// One whole pass of the scrub: every chunk is due before the next pass is. The pass went to its
/// end (the scrub waits for the next one) and found nothing fatal.
fn scrub_pass(ledger: &GlobalLedger, scrub: &SteppingScrubClock) {
    scrub.run_until(PASS_INTERVAL_MS - 1);
    assert!(scrub.wait_idle(GATE_WAIT), "the pass ends");
    assert!(!scrub.has_ended(), "the scrub goes on");
    assert_eq!(
        scrub.waits().last(),
        Some(&PASS_INTERVAL_MS),
        "the pass went to its end and waits for the next"
    );
    assert!(ledger.scrub_finding().is_none(), "no fatal finding");
}

/// The start (`after_sequence`) of the scrub's chunk that reads `sequence`.
fn chunk_after(sequence: u64) -> u64 {
    (sequence - 1) / CHUNK * CHUNK
}

/// The detail of the scrub's finding about the run index that `report` is: non-fatal,
/// `ledger_index_mismatch` of `verify_ledger_run_facts`.
fn scrub_detail(report: &LedgerRunFactsReport) -> String {
    let found = finding(report);
    assert_eq!(
        (found.code(), found.operation(), found.is_fatal()),
        ("ledger_index_mismatch", "verify_ledger_run_facts", false),
        "{found:?}"
    );
    found.detail().unwrap_or_default().to_owned()
}

/// The admission row of the record at `sequence` names another package.
fn changed_key(sequence: u64) -> String {
    format!(
        "UPDATE ledger_run_facts SET key='neutral.other' WHERE sequence={}",
        encode(sequence)
    )
}

/// `ledger-maintenance verify --full` of the closed root: its records, or its failure.
fn full_verify(database: &RuntimeDatabase) -> GlobalLedgerResult<Vec<PersistedEvent>> {
    let limits = MaintenanceLimits::default();
    let maintenance = LedgerMaintenance::acquire(
        database.root(),
        false,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("maintenance owner");
    let verified = maintenance
        .verify_formal(database, &mut LedgerOpenTiming::default())
        .map(|(events, _)| events);
    maintenance.close().expect("close the maintenance owner");
    verified
}

/// Whether `report` is the fill's non-fatal finding of the record at `sequence`, whose row the
/// underivable gate keeps it from deriving.
fn stopped_at(report: &LedgerRunFactsReport, sequence: u64) -> bool {
    let failed = finding(report);
    (failed.code(), failed.operation(), failed.is_fatal())
        == ("ledger_index_mismatch", "ledger_run_facts_fill", false)
        && failed.detail().is_some_and(|detail| {
            detail.contains(&format!(
                "sequence={sequence} cause=invalid_event_query_value cause_operation=encode_ledger_query"
            ))
        })
}

/// (b): on a complete index, `sql` makes the rows inside the extent differ, first at `sequence`.
fn found_and_filled_back(database: &Arc<RuntimeDatabase>, sql: &str, sequence: u64) {
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(database, &fill, &scrub);
    let opened = head_of(&ledger);
    assert_eq!(extent(database), Some((1, opened)), "a complete index");
    doctor(database, sql);
    let doctored = (rows(database), extent(database));

    // One pass: one non-fatal finding naming the first sequence; the scrub writes nothing to the
    // index, and its pass goes to its end.
    scrub_pass(&ledger, &scrub);
    let mut log = said(&ledger);
    assert_eq!(log.len(), 1, "one finding a pass: {log:?}");
    assert_eq!(
        scrub_detail(&log[0]),
        format!(
            "table=ledger_run_facts sequence={sequence}; after_sequence={}; phase=scrub",
            chunk_after(sequence)
        )
    );
    assert_eq!(
        (rows(database), extent(database)),
        doctored,
        "the scrub writes nothing to the index"
    );

    // The writer appends before the fill's next step; its batches extend the extent.
    let records = Records::new(&ledger);
    let instance = records.instance();
    records.whole_run(instance, "neutral.before-reset");
    let reset_at = head_of(&ledger);
    assert_eq!(extent(database), Some((1, reset_at)));

    // At its next step the fill resets the index after the head; it is held inside its first page
    // after the reset.
    fill.hold_chunks(true);
    fill.run_until(u64::MAX);
    assert!(
        fill.wait_held(GATE_WAIT),
        "the fill reads its first page after the reset"
    );
    assert_eq!(
        extent(database),
        Some((reset_at + 1, reset_at)),
        "reset after the head"
    );
    assert!(rows(database).is_empty(), "every row removed");

    // The writer appends meanwhile: its batches extend the reset extent upwards.
    let during = records.whole_run(instance, "neutral.during-reset");
    let head = head_of(&ledger);
    assert_eq!(
        extent(database),
        Some((reset_at + 1, head)),
        "the batches extend it"
    );
    assert_eq!(
        rows(database),
        derived(&during),
        "each batch wrote its rows"
    );

    // The fill fills it from the reset's head down to 1: the lines are the finding, building,
    // complete.
    fill.hold_chunks(false);
    assert!(settled(&ledger), "the fill is done");
    log.extend(said(&ledger));
    assert_eq!(
        log.split_off(1),
        vec![building(reset_at + 1, reset_at, reset_at), complete(head)]
    );
    ledger
        .check_writer_health()
        .expect("the writer never failed");
    assert!(ledger.scrub_finding().is_none(), "nothing latched");
    ledger.close().expect("close the writer");
    assert_eq!(rows(database), derived(&verified_records(database)));
    assert_eq!(extent(database), Some((1, head)));
}

#[test]
fn s2b_a_a_right_index_gives_no_finding_and_no_reset() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, _) = complete_root(dir.path(), RUNS);
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(&database, &fill, &scrub);
    let head = head_of(&ledger);
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "a complete index: the fill waits");
    assert!(said(&ledger).is_empty(), "a complete index says nothing");
    let takes = fill.shared_connection_takes();
    let before = (rows(&database), extent(&database));
    assert_eq!(before.1, Some((1, head)));

    scrub_pass(&ledger, &scrub);
    assert!(settled(&ledger), "the fill still waits");
    assert!(said(&ledger).is_empty(), "no finding, no line");
    assert_eq!(
        fill.shared_connection_takes(),
        takes,
        "no reset: the fill never took the writer's shared connection"
    );
    assert_eq!((rows(&database), extent(&database)), before);
    ledger.close().expect("close the writer");
}

#[test]
fn s2b_b_a_changed_row_is_one_finding_and_the_fill_resets_and_fills_the_index_back() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, runs) = complete_root(dir.path(), RUNS);
    // Two admissions' rows in two chunks: the pass names the first only.
    let first = runs[RUNS / 2][1].sequence();
    let later = runs[RUNS - 1][1].sequence();
    assert!(chunk_after(first) < chunk_after(later), "two chunks");
    found_and_filled_back(
        &database,
        &format!("{}; {}", changed_key(first), changed_key(later)),
        first,
    );
}

#[test]
fn s2b_b_a_deleted_row_is_one_finding_and_the_fill_resets_and_fills_the_index_back() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, runs) = complete_root(dir.path(), RUNS);
    // A terminal's row.
    let deleted = runs[RUNS / 2][3].sequence();
    found_and_filled_back(
        &database,
        &format!(
            "DELETE FROM ledger_run_facts WHERE sequence={}",
            encode(deleted)
        ),
        deleted,
    );
}

#[test]
fn s2b_b_an_extra_row_is_one_finding_and_the_fill_resets_and_fills_the_index_back() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, runs) = complete_root(dir.path(), RUNS);
    // A row for a run's start, which gives none.
    let extra = runs[RUNS / 2][2].sequence();
    found_and_filled_back(
        &database,
        &format!(
            "INSERT INTO ledger_run_facts (sequence,run_id,instance_id,kind,key,code,timestamp_unix_ms) VALUES ({},'neutral-run','neutral-instance','completed',NULL,NULL,{})",
            encode(extra),
            encode(AT_MS)
        ),
        extra,
    );
}

#[test]
fn s2b_c_the_page_the_fill_holds_when_the_scrub_finds_is_not_written_into_the_reset_extent() {
    let dir = tempfile::tempdir().expect("state root");
    let database = without_run_index(dir.path());
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(&database, &fill, &scrub);
    let head = head_of(&ledger);

    // Two pages down from the head; then the fill holds the read of its third.
    fill.run_until(PAGE_MS);
    assert!(fill.wait_idle(GATE_WAIT), "parked before its third page");
    assert_eq!(said(&ledger), vec![building(head + 1, head, head)]);
    let (from, through) = extent(&database).expect("the extent");
    assert!(1 < from && through == head, "half way: {from}");
    fill.hold_chunks(true);
    fill.run_until(u64::MAX);
    assert!(fill.wait_held(GATE_WAIT), "the fill holds its third page");

    // A row inside the extent differs: the scrub's pass finds it.
    let wrong = rows(&database)
        .iter()
        .find(|row| row.kind == "admitted")
        .map(|row| row.sequence)
        .expect("an admission's row");
    doctor(&database, &changed_key(wrong));
    scrub_pass(&ledger, &scrub);
    let reports = said(&ledger);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(
        scrub_detail(&reports[0]),
        format!(
            "table=ledger_run_facts sequence={wrong}; after_sequence={}; phase=scrub",
            chunk_after(wrong)
        )
    );

    // The held page is dropped, not written: the fill resets the index and fills it from the
    // head, with no finding of its own (a page written into the reset extent would not find the
    // start it was read at).
    fill.hold_chunks(false);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(
        said(&ledger),
        vec![building(head + 1, head, head), complete(head)]
    );
    let examined = fill_of(&ledger).examined();
    ledger.close().expect("close the writer");
    let expected = derived(&verified_records(&database));
    assert_eq!(rows(&database), expected);
    assert_eq!(extent(&database), Some((1, head)));
    assert_eq!(
        examined,
        2 * PAGE + expected.len() as u64,
        "two pages before the reset, each record once after it, nothing for the dropped page"
    );
}

#[test]
fn s2b_d_a_reset_that_fails_is_one_finding_and_is_tried_again_until_it_goes_through() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, runs) = complete_root(dir.path(), RUNS);
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(&database, &fill, &scrub);
    let head = head_of(&ledger);
    let wrong = runs[RUNS / 2][1].sequence();
    doctor(&database, &changed_key(wrong));
    scrub_pass(&ledger, &scrub);
    let reports = said(&ledger);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(
        scrub_detail(&reports[0]).starts_with(&format!("table=ledger_run_facts sequence={wrong};")),
        "{reports:?}"
    );

    // The reset cannot delete the extent row: its transaction is taken back whole, one finding
    // of the fill, and it is tried again one page's pace later.
    doctor(&database, KEEP_EXTENT);
    let doctored = (rows(&database), extent(&database));
    fill.run_until(0);
    assert!(fill.wait_idle(GATE_WAIT), "the fill waits to try again");
    let reports = said(&ledger);
    assert_eq!(reports.len(), 1, "{reports:?}");
    let failed = finding(&reports[0]);
    assert_eq!(
        (failed.code(), failed.operation(), failed.is_fatal()),
        ("ledger_index_mismatch", "ledger_run_facts_fill", false)
    );
    assert!(
        failed.detail().is_some_and(|detail| detail
            .contains("cause=ledger_sqlite_failed cause_operation=ledger_run_facts_fill")),
        "{failed:?}"
    );
    assert_eq!(fill.waits(), vec![0, PAGE_MS]);
    assert_eq!(
        (rows(&database), extent(&database)),
        doctored,
        "the failed reset is taken back whole"
    );

    // Tried again, it fails the same way: no second finding, and the next wait is twice as long.
    fill.run_until(PAGE_MS);
    assert!(fill.wait_idle(GATE_WAIT), "the fill waits to try again");
    assert_eq!(fill.waits(), vec![0, PAGE_MS, 3 * PAGE_MS]);
    assert!(said(&ledger).is_empty(), "each cause once");
    assert_eq!((rows(&database), extent(&database)), doctored);

    // The fault goes: the reset goes through and the fill fills the index back.
    doctor(&database, "DROP TRIGGER gate_468_s2b_keep");
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(
        said(&ledger),
        vec![building(head + 1, head, head), complete(head)]
    );
    ledger
        .check_writer_health()
        .expect("the writer never failed");
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&verified_records(&database)));
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2b_e_records_outside_the_extent_are_not_compared() {
    let dir = tempfile::tempdir().expect("state root");
    let database = without_run_index(dir.path());
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(&database, &fill, &scrub);
    let head = head_of(&ledger);

    // Two pages down from the head: the records below the extent have no rows yet.
    fill.run_until(PAGE_MS);
    assert!(fill.wait_idle(GATE_WAIT), "parked before its third page");
    assert_eq!(said(&ledger), vec![building(head + 1, head, head)]);
    let before = (rows(&database), extent(&database));
    let (from, _) = before.1.expect("the extent");
    assert!(from > 1, "half way: {from}");
    assert_eq!(
        before.0.len(),
        2 * PAGE_ROWS,
        "two pages of rows, none below them"
    );

    // A whole pass: the part the fill has not reached is no difference.
    scrub_pass(&ledger, &scrub);
    assert!(said(&ledger).is_empty(), "no finding");
    assert_eq!((rows(&database), extent(&database)), before);

    // The fill goes on to the first record.
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(said(&ledger), vec![complete(head)]);
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&verified_records(&database)));
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2b_f_verify_full_compares_the_rows_inside_the_extent_and_writes_nothing() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, runs) = complete_root(dir.path(), 3);

    // A right index passes.
    let events = full_verify(&database).expect("a right index passes");
    assert_eq!(rows(&database), derived(&events));

    // One row changed: the tool run fails with its sequence, and resets nothing.
    let wrong = runs[1][1].sequence();
    doctor(&database, &changed_key(wrong));
    let doctored = (rows(&database), extent(&database));
    let failed = full_verify(&database).expect_err("a changed row fails the tool run");
    assert_eq!(
        (failed.code(), failed.operation()),
        ("ledger_index_mismatch", "verify_ledger_run_facts")
    );
    assert_eq!(
        failed.detail(),
        Some(format!("table=ledger_run_facts sequence={wrong}").as_str())
    );
    assert_eq!(
        (rows(&database), extent(&database)),
        doctored,
        "the tool writes nothing"
    );

    // A root without the run index's tables passes.
    doctor(
        &database,
        "DROP TABLE ledger_run_facts; DROP TABLE ledger_run_facts_extent;",
    );
    full_verify(&database).expect("a root without the run index passes");
}

#[test]
fn s2b_g_the_statement_the_checks_add_passes_the_plan_rule() {
    for sql in CHECK_STATEMENTS {
        let check = check_plan(sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        // By the table's key, with both bounds; no step scans.
        assert!(
            check.plan.iter().any(|step| step.contains(
                "SEARCH ledger_run_facts USING INTEGER PRIMARY KEY (rowid>? AND rowid<?)"
            )),
            "{sql}: {check:?}"
        );
        assert!(
            !check
                .plan
                .iter()
                .any(|step| step.trim_start().starts_with("SCAN ")),
            "{sql}: {check:?}"
        );
    }
}

#[test]
fn s2b_h_an_extent_the_scrub_cannot_read_is_one_finding_and_the_fill_resets_the_index() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, _) = complete_root(dir.path(), RUNS);
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(&database, &fill, &scrub);
    let head = head_of(&ledger);

    // The extent row is gone: every chunk would find it, the pass says it once.
    doctor(&database, "DELETE FROM ledger_run_facts_extent");
    scrub_pass(&ledger, &scrub);
    let reports = said(&ledger);
    assert_eq!(reports.len(), 1, "one finding a pass: {reports:?}");
    assert_eq!(
        scrub_detail(&reports[0]),
        format!(
            "table=ledger_run_facts_extent extent=none head_sequence={head}; after_sequence=0; phase=scrub"
        )
    );

    // The fill resets the index and fills it back.
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(
        said(&ledger),
        vec![building(head + 1, head, head), complete(head)]
    );
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&verified_records(&database)));
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2b_i_an_extent_the_fill_cannot_trust_is_its_finding_and_it_resets_the_index_at_once() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, _) = complete_root(dir.path(), RUNS);
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(&database, &fill, &scrub);
    let head = head_of(&ledger);

    // An extent past the head, after the open: the fill's own snapshot finds it.
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET through_sequence={}",
            encode(head + 5)
        ),
    );
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill is done");
    let mut reports = said(&ledger);
    assert_eq!(reports.len(), 3, "{reports:?}");
    let failed = finding(&reports[0]);
    assert_eq!(
        (failed.code(), failed.operation(), failed.is_fatal()),
        ("ledger_index_mismatch", "ledger_run_facts_fill", false)
    );
    let detail = failed.detail().unwrap_or_default();
    assert!(
        detail.contains("cause=ledger_index_mismatch cause_operation=verify_ledger_run_facts")
            && detail.contains(&format!(
                "through_sequence={} head_sequence={head}",
                head + 5
            )),
        "{detail}"
    );
    // Not stopped until the next open: reset at once and filled back.
    assert_eq!(
        reports.split_off(1),
        vec![building(head + 1, head, head), complete(head)]
    );
    ledger
        .check_writer_health()
        .expect("the writer never failed");
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&verified_records(&database)));
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2b_j_each_chunk_reads_the_extent_anew_so_a_reset_inside_the_pass_is_no_finding() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, runs) = complete_root(dir.path(), RUNS);
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(&database, &fill, &scrub);
    let head = head_of(&ledger);
    assert_eq!(extent(&database), Some((1, head)), "a complete index");

    // The scrub compares its first chunk with the complete index and is held inside it.
    scrub.hold_chunks(true);
    scrub.run_until(PASS_INTERVAL_MS - 1);
    assert!(
        scrub.wait_held(GATE_WAIT),
        "the scrub is inside its first chunk"
    );

    // The extent goes past the head: the fill's own snapshot finds it, and the fill resets the
    // index and fills two pages down from the head.
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET through_sequence={}",
            encode(head + 5)
        ),
    );
    fill.run_until(PAGE_MS);
    assert!(fill.wait_idle(GATE_WAIT), "parked before its third page");
    let reports = said(&ledger);
    assert_eq!(reports.len(), 2, "{reports:?}");
    let failed = finding(&reports[0]);
    assert_eq!(
        (failed.code(), failed.operation(), failed.is_fatal()),
        ("ledger_index_mismatch", "ledger_run_facts_fill", false)
    );
    assert!(
        failed.detail().is_some_and(|detail| detail
            .contains("cause=ledger_index_mismatch cause_operation=verify_ledger_run_facts")),
        "{failed:?}"
    );
    assert_eq!(reports[1], building(head + 1, head, head));
    let (from, through) = extent(&database).expect("the extent");
    assert_eq!(through, head);
    // Rows the reset removed lie in chunks after the first, below the new extent: compared by the
    // extent the pass read at its start (`1..=head`) they would be missing.
    assert!(
        derived(runs.iter().flatten())
            .iter()
            .any(|row| CHUNK < row.sequence && row.sequence < from),
        "removed rows below the extent after the first chunk: {from}"
    );

    // The rest of the pass reads the extent the fill left, chunk by chunk: no finding of the scrub.
    scrub.hold_chunks(false);
    scrub_pass(&ledger, &scrub);
    assert!(said(&ledger).is_empty(), "no finding of the scrub");

    // The fill goes on to the first record.
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(said(&ledger), vec![complete(head)]);
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&verified_records(&database)));
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2b_k_a_read_that_fails_in_the_check_asks_no_reset_and_the_next_pass_compares() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, runs) = complete_root(dir.path(), RUNS);
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(&database, &fill, &scrub);
    let head = head_of(&ledger);
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "a complete index: the fill waits");
    assert!(said(&ledger).is_empty(), "a complete index says nothing");
    let takes = fill.shared_connection_takes();
    let before = (rows(&database), extent(&database));
    assert_eq!(before.1, Some((1, head)));

    // The check of the pass's first chunk meets a failed read of the database: one finding with
    // its cause, and the chain's pass goes to its end.
    let fault = LedgerRunFactsCheckFaultGate::arm(dir.path(), 1).expect("the check's read fault");
    scrub_pass(&ledger, &scrub);
    drop(fault);
    let reports = said(&ledger);
    assert_eq!(reports.len(), 1, "one finding: {reports:?}");
    let detail = scrub_detail(&reports[0]);
    assert!(
        detail.starts_with(
            "table=ledger_run_facts cause=ledger_sqlite_failed cause_operation=read_sqlite_row"
        ) && detail.ends_with("; after_sequence=0; phase=scrub"),
        "{detail}"
    );

    // No reset: the fill was not asked, never took the writer's shared connection, and the index
    // is as it was.
    assert!(settled(&ledger), "the fill still waits");
    assert_eq!(
        fill.shared_connection_takes(),
        takes,
        "no reset: the fill never took the writer's shared connection"
    );
    assert!(said(&ledger).is_empty(), "no line of the fill");
    assert_eq!((rows(&database), extent(&database)), before);

    // The next pass compares again: a row changed since is its finding, and the fill resets the
    // index and fills it back.
    let wrong = runs[RUNS / 2][1].sequence();
    doctor(&database, &changed_key(wrong));
    scrub.run_until(2 * PASS_INTERVAL_MS - 1);
    assert!(scrub.wait_idle(GATE_WAIT), "the next pass ends");
    assert_eq!(
        scrub.waits().last(),
        Some(&(2 * PASS_INTERVAL_MS)),
        "the next pass went to its end and waits for the one after it"
    );
    assert!(ledger.scrub_finding().is_none(), "no fatal finding");
    assert!(settled(&ledger), "the fill is done");
    let mut reports = said(&ledger);
    assert_eq!(reports.len(), 3, "{reports:?}");
    assert_eq!(
        scrub_detail(&reports[0]),
        format!(
            "table=ledger_run_facts sequence={wrong}; after_sequence={}; phase=scrub",
            chunk_after(wrong)
        )
    );
    assert_eq!(
        reports.split_off(1),
        vec![building(head + 1, head, head), complete(head)]
    );
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&verified_records(&database)));
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2b_l_a_reset_fills_down_again_to_the_record_that_stopped_that_direction_and_says_it_again() {
    let dir = tempfile::tempdir().expect("state root");
    let database = without_run_index(dir.path());
    // A record in the middle whose row the fill cannot derive, though it passes its
    // authentication, so the scrub's chain goes over it.
    let given = derived(&verified_records(&database));
    let stopping = given[given.len() / 2].sequence;
    let gate = LedgerRunFactsUnderivableGate::arm(dir.path(), stopping)
        .expect("the record without its row");
    let fill = SteppingScrubClock::new();
    let scrub = SteppingScrubClock::new();
    let ledger = start(&database, &fill, &scrub);
    let head = head_of(&ledger);

    // Down from the head, the record stops the fill right above it.
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill has nothing more it can do");
    let reports = said(&ledger);
    assert_eq!(reports.len(), 2, "{reports:?}");
    assert_eq!(reports[0], building(head + 1, head, head));
    assert!(stopped_at(&reports[1], stopping), "{reports:?}");
    assert_eq!(extent(&database), Some((stopping + 1, head)));

    // A row inside the extent differs: the scrub's pass finds it.
    let wrong = given
        .iter()
        .rev()
        .find(|row| row.kind == "admitted")
        .map(|row| row.sequence)
        .expect("an admission's row");
    assert!(stopping < wrong, "inside the extent");
    doctor(&database, &changed_key(wrong));
    scrub_pass(&ledger, &scrub);

    // The fill resets the index and fills it down from the head again, to the record, which
    // stops it again and is said again.
    assert!(settled(&ledger), "the fill has nothing more it can do");
    let reports = said(&ledger);
    assert_eq!(reports.len(), 3, "{reports:?}");
    assert_eq!(
        scrub_detail(&reports[0]),
        format!(
            "table=ledger_run_facts sequence={wrong}; after_sequence={}; phase=scrub",
            chunk_after(wrong)
        )
    );
    assert_eq!(reports[1], building(head + 1, head, head));
    assert!(stopped_at(&reports[2], stopping), "{reports:?}");
    assert_eq!(
        extent(&database),
        Some((stopping + 1, head)),
        "filled down to the record again"
    );
    ledger
        .check_writer_health()
        .expect("the writer never failed");
    assert!(ledger.scrub_finding().is_none(), "nothing latched");
    ledger.close().expect("close the writer");
    drop(gate);
    let records = verified_records(&database);
    assert_eq!(
        rows(&database),
        derived(records.iter().filter(|event| event.sequence() > stopping)),
        "every row above the record, none at or below it"
    );
}

#[test]
fn s2b_m_verify_full_does_not_compare_a_root_whose_extent_table_has_no_row() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, runs) = complete_root(dir.path(), 3);
    // The extent row is gone, and a row differs: nothing is compared.
    doctor(
        &database,
        &format!(
            "DELETE FROM ledger_run_facts_extent; {}",
            changed_key(runs[1][1].sequence())
        ),
    );
    let doctored = rows(&database);
    full_verify(&database).expect("a root whose extent table has no row passes");
    assert_eq!(
        (rows(&database), extent(&database)),
        (doctored, None),
        "the tool writes nothing"
    );
}
