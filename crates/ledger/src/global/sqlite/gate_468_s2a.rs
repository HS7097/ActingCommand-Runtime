// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #468 S2a (`contracts/ledger-observer.md` §11.9): the run index's background fill on the
// Runtime's writer, which fills the gap above the extent and then the records below it.
// - (a) an older root with many records and no run index (its records appended through the skip
//   gate, its tables gone): the open creates the tables after the head, reading no record and
//   saying nothing, and the fill fills `1..=head` with exactly the rows each record gives, with a
//   building and a complete line;
// - (b) the writer appends while the fill backfills (held inside a page's read): every batch
//   commits and writes its rows, the extent ends at the head, and at the end the rows are
//   complete and the extent is `1..=head`;
// - (c) a fill closed half way: the next start keeps the extent and its rows without a line and
//   goes on from the extent, with no row twice;
// - (d) a gap an older build left: the open keeps the extent and its rows without a line, and the
//   fill fills the gap up to the head;
// - (e) a batch whose index statement fails commits; one stalled line with the failure's code and
//   operation, for the stop and not for each batch after it; the fill reads the gap at once, its
//   page's write fails too (one finding, tried again after a wait that doubles); once the fault
//   is gone it fills the gap and the batches extend the extent again;
// - (f) an untrusted extent: the open resets it after the head with its line, and the fill fills
//   it back from the head down to 1;
// - (g) a record that fails its authentication: the fill stops right before it with one
//   non-fatal finding, and the writer and the ledger go on;
// - (h) the close stops the fill inside its page, which is not written;
// - (i) at a given rate the fill looks at no more records than the rate allows plus one page, and
//   a new rate takes effect at its next page;
// - (j) every statement the fill adds passes the plan rule.
//
// Real formal SQLite roots; fixed timestamps. The fill runs on a stepping clock the test drives,
// its own (`LedgerRunFactsClockGate`), and the scrub on one the test never lets run, so no wait
// follows the wall clock; `GATE_WAIT` only bounds a broken run.

use super::gate_468_s1::{
    AT_MS, OWNER, PACKAGE, Records, connection, derived, doctor, extent, formal_root, reopen,
    reset_line, rows, verified_records,
};
use super::plan_check::check_plan;
use super::run_facts::{
    LedgerRunFactsClockGate, LedgerRunFactsSkipGate, RunFactsThread, fill_statements,
};
use super::*;
use crate::global::{
    GlobalLedger, LedgerFailurePlan, LedgerMaintenance, LedgerRunFactsLine, LedgerRunFactsReport,
    LedgerScrubClock, LedgerScrubPolicy, LedgerWritePolicy, SteppingScrubClock,
};
use actingcommand_contract::{IdentifierIssuer, OwnerEpoch};
use actingcommand_runtime_database::MaintenanceLimits;
use std::path::Path;
use std::time::Duration;

const GATE_WAIT: Duration = Duration::from_secs(60);
/// The fill's pages (`history_page_rows`) and rate (`scrub_rows_per_second`): a full page every
/// `PAGE_MS` of the fill's clock.
const PAGE_ROWS: usize = 8;
const PAGE: u64 = 8;
const ROWS_PER_SECOND: u64 = 4;
const PAGE_MS: u64 = 2_000;
/// The scrub's pass interval: the longest wait before the fill tries a failed page again.
const PASS_INTERVAL_MS: u64 = 3_600_000;
/// The whole runs of an older root: three records of each give a row, so the fill reads many
/// pages.
const RUNS: usize = 40;
/// Every insert into the index fails, the writer's and the fill's.
const REFUSE_INSERTS: &str = "CREATE TRIGGER gate_468_s2a_refuse BEFORE INSERT ON ledger_run_facts BEGIN SELECT RAISE(ABORT, 'gate-468-s2a-fixture'); END;";

fn epoch() -> OwnerEpoch {
    *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport()
}

/// A start: the Runtime's writer of `database` (a failure plan with a scrub, whose clock the test
/// never lets run, and pages of `PAGE_ROWS` records), whose run index fill runs on `fill`.
fn start(
    database: &Arc<RuntimeDatabase>,
    fill: &Arc<SteppingScrubClock>,
) -> (GlobalLedger, LedgerOpenTiming) {
    let state_root = database.root().canonicalize().expect("state root");
    let gate =
        LedgerRunFactsClockGate::arm(&state_root, Arc::clone(fill) as Arc<dyn LedgerScrubClock>)
            .expect("the fill's clock");
    let scrub = LedgerScrubPolicy::new(ROWS_PER_SECOND, PAGE_ROWS, PASS_INTERVAL_MS)
        .expect("scrub policy")
        .with_clock(SteppingScrubClock::new() as Arc<dyn LedgerScrubClock>);
    let plan = LedgerFailurePlan::new(
        LedgerWritePolicy::new(1, vec![0], 120_000, 1_000, 1_073_741_824).expect("write policy"),
        &state_root,
        None,
        epoch(),
        AT_MS,
    )
    .with_scrub(scrub)
    .with_history_page_rows(PAGE_ROWS);
    let limits = MaintenanceLimits::default();
    let mut timing = LedgerOpenTiming::default();
    let ledger = LedgerMaintenance::acquire(
        &state_root,
        false,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("maintenance owner")
    .open_writer_timed(Arc::clone(database), OWNER.into(), Some(plan), &mut timing)
    .expect("the Runtime's writer");
    drop(gate);
    (ledger, timing)
}

/// The run index fill of the Runtime's writer.
fn fill_of(ledger: &GlobalLedger) -> &RunFactsThread {
    ledger.run_facts.as_ref().expect("the run index fill")
}

/// The fill has nothing left to do: it waits for a stall.
fn settled(ledger: &GlobalLedger) -> bool {
    fill_of(ledger).wait_settled(GATE_WAIT)
}

/// What the fill and the writer handed out since the last call.
fn said(ledger: &GlobalLedger) -> Vec<LedgerRunFactsReport> {
    ledger.take_run_facts_reports()
}

fn building(from: u64, through: u64, head: u64) -> LedgerRunFactsReport {
    LedgerRunFactsReport::Line(LedgerRunFactsLine::Building {
        from,
        through,
        head,
    })
}

fn complete(head: u64) -> LedgerRunFactsReport {
    LedgerRunFactsReport::Line(LedgerRunFactsLine::Complete { head })
}

/// The finding `report` is.
fn finding(report: &LedgerRunFactsReport) -> &GlobalLedgerError {
    match report {
        LedgerRunFactsReport::Finding(finding) => finding,
        other => panic!("a finding: {other:?}"),
    }
}

fn head_of(ledger: &GlobalLedger) -> u64 {
    ledger.latest_sequence().expect("head")
}

/// A closed formal root whose records an older build appended: `RUNS` whole runs on two
/// instances, without run index rows; the extent stays at `1..=0`.
fn older_root(dir: &Path) -> Arc<RuntimeDatabase> {
    let (database, ledger) = formal_root(dir);
    ledger.close().expect("close the formal writer");
    let gate = LedgerRunFactsSkipGate::arm(dir).expect("the skip gate");
    let (older, _) = reopen(&database);
    let records = Records::new(&older);
    let instances = [records.instance(), records.instance()];
    for index in 0..RUNS {
        records.whole_run(instances[index % 2], &format!("neutral.pack-{index}"));
    }
    older.close().expect("close the older writer");
    drop(gate);
    database
}

/// An older build's root: those records, and no run index tables at all.
fn without_run_index(dir: &Path) -> Arc<RuntimeDatabase> {
    let database = older_root(dir);
    doctor(
        &database,
        "DROP TABLE ledger_run_facts; DROP TABLE ledger_run_facts_extent;",
    );
    database
}

/// Changes one digit inside the stored record's event id, through the writer's own connection
/// between its commits: the JSON stays valid and decodable, so only the record's hash, tag and
/// columns tell.
fn flip_event_id_digit(database: &RuntimeDatabase, sequence: u64) {
    let connection = connection(database);
    let mut record: Vec<u8> = connection
        .query_row(
            "SELECT canonical_record FROM ledger_events WHERE sequence=?1",
            [encode(sequence)],
            |row| row.get(0),
        )
        .expect("stored record");
    let digit = record
        .windows(5)
        .position(|window| window == b"\"evt_")
        .expect("event id string")
        + 5;
    record[digit] = if record[digit] == b'0' { b'1' } else { b'0' };
    connection
        .execute(
            "UPDATE ledger_events SET canonical_record=?1 WHERE sequence=?2",
            rusqlite::params![record, encode(sequence)],
        )
        .expect("damage the record");
}

#[test]
fn s2a_a_an_older_root_without_the_run_index_is_filled_down_to_the_first_record() {
    let dir = tempfile::tempdir().expect("state root");
    let database = without_run_index(dir.path());
    let fill = SteppingScrubClock::new();
    let (ledger, timing) = start(&database, &fill);
    let head = head_of(&ledger);

    // The open reads no record: it creates the tables after the head and says nothing.
    assert_eq!(reset_line(&timing), None, "tables this open created");
    assert_eq!(extent(&database), Some((head + 1, head)));
    assert!(rows(&database).is_empty(), "nothing filled at the open");

    // The fill: nothing above the extent, then every record below it, down to 1.
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(
        said(&ledger),
        vec![building(head + 1, head, head), complete(head)],
        "one line when it starts, one when it is complete"
    );
    ledger.close().expect("close the writer");
    let expected = derived(&verified_records(&database));
    assert_eq!(expected.len(), 3 * RUNS, "three rows a run");
    assert_eq!(
        rows(&database),
        expected,
        "exactly the rows each record gives"
    );
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2a_b_the_writer_appends_while_the_fill_backfills_and_every_batch_keeps_its_rows() {
    let dir = tempfile::tempdir().expect("state root");
    let database = without_run_index(dir.path());
    let fill = SteppingScrubClock::new();
    let (ledger, _) = start(&database, &fill);
    let opened = head_of(&ledger);

    // Two pages, then the fill holds its third page's read snapshot.
    fill.run_until(PAGE_MS);
    assert!(fill.wait_idle(GATE_WAIT), "parked before its third page");
    fill.hold_chunks(true);
    fill.run_until(u64::MAX);
    assert!(fill.wait_held(GATE_WAIT), "the fill holds its snapshot");

    // The writer appends meanwhile: every batch commits and writes its rows.
    let records = Records::new(&ledger);
    let instance = records.instance();
    let mut appended = Vec::new();
    for index in 0..3 {
        appended.extend(records.whole_run(instance, &format!("neutral.during-{index}")));
    }
    let head = head_of(&ledger);
    assert_eq!(
        (
            appended.first().map(PersistedEvent::sequence),
            appended.last().map(PersistedEvent::sequence)
        ),
        (Some(opened + 1), Some(head)),
        "every batch committed"
    );
    let (from, through) = extent(&database).expect("the extent");
    assert_eq!(through, head, "the batches extend the extent");
    assert!(
        1 < from && from <= opened,
        "the backfill is half way: {from}"
    );
    let below = rows(&database)
        .into_iter()
        .filter(|row| row.sequence > opened)
        .collect::<Vec<_>>();
    assert_eq!(below, derived(&appended), "each batch wrote its rows");

    // The fill goes on to the first record.
    fill.hold_chunks(false);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(
        said(&ledger),
        vec![building(opened + 1, opened, opened), complete(head)]
    );
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&verified_records(&database)));
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2a_c_a_fill_closed_half_way_goes_on_from_its_extent_at_the_next_start() {
    let dir = tempfile::tempdir().expect("state root");
    let database = without_run_index(dir.path());
    let fill = SteppingScrubClock::new();
    let (ledger, _) = start(&database, &fill);
    let head = head_of(&ledger);

    // Two pages, at 0 ms and one page's pace later; the third is due after the limit.
    fill.run_until(PAGE_MS);
    assert!(fill.wait_idle(GATE_WAIT), "parked before its third page");
    ledger.close().expect("close the writer");
    let (from, through) = extent(&database).expect("the extent");
    assert_eq!(through, head);
    assert!(from > 1, "half way: {from}");
    let half = rows(&database);
    assert_eq!(half.len(), 2 * PAGE_ROWS, "two pages of rows");
    let records = verified_records(&database);
    assert_eq!(
        half,
        derived(records.iter().filter(|event| event.sequence() >= from)),
        "the rows of the extent, none below it"
    );

    // The next start keeps the extent and its rows, says nothing at the open, and goes on.
    let fill = SteppingScrubClock::new();
    let (ledger, timing) = start(&database, &fill);
    assert_eq!(reset_line(&timing), None, "a kept extent says nothing");
    assert_eq!(extent(&database), Some((from, head)), "not cleared");
    assert_eq!(rows(&database), half, "not cleared");
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(
        said(&ledger),
        vec![building(from, head, head), complete(head)]
    );
    ledger.close().expect("close the writer");
    assert_eq!(
        rows(&database),
        derived(&verified_records(&database)),
        "no row twice, none missing"
    );
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2a_d_a_gap_an_older_build_left_is_kept_at_the_open_and_filled_by_the_fill() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    let before = records.whole_run(instance, PACKAGE);
    let kept = head_of(&ledger);
    ledger.close().expect("close the writer");

    // An older build appends whole runs without their rows.
    let gate = LedgerRunFactsSkipGate::arm(dir.path()).expect("the skip gate");
    let (older, _) = reopen(&database);
    let appended = Records::new(&older);
    for index in 0..RUNS / 4 {
        appended.whole_run(instance, &format!("neutral.older-{index}"));
    }
    let head = head_of(&older);
    older.close().expect("close the older writer");
    drop(gate);
    assert_eq!(extent(&database), Some((1, kept)), "the gap");

    // The open keeps the extent and its rows, and says nothing.
    let fill = SteppingScrubClock::new();
    let (ledger, timing) = start(&database, &fill);
    assert_eq!(head_of(&ledger), head);
    assert_eq!(reset_line(&timing), None, "a kept extent says nothing");
    assert_eq!(rows(&database), derived(&before), "the rows are kept");
    assert_eq!(extent(&database), Some((1, kept)), "the extent is kept");

    // The fill fills the gap up to the head.
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(said(&ledger), vec![building(1, kept, head), complete(head)]);
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&verified_records(&database)));
    assert_eq!(extent(&database), Some((1, head)));
}

#[test]
fn s2a_e_a_batch_whose_index_fails_is_one_stalled_line_and_the_fill_fills_its_gap() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    records.whole_run(instance, PACKAGE);
    let kept = head_of(&ledger);
    ledger.close().expect("close the writer");

    // The fill waits at its first page's time while the batches commit.
    let fill = SteppingScrubClock::new();
    let (ledger, timing) = start(&database, &fill);
    assert_eq!(reset_line(&timing), None);
    assert_eq!(extent(&database), Some((1, kept)), "a complete index");
    doctor(&database, REFUSE_INSERTS);
    let records = Records::new(&ledger);
    let stalled = records.whole_run(instance, "neutral.stalled");
    let after = records.whole_run(instance, "neutral.after");
    let head = head_of(&ledger);
    assert_eq!(
        stalled.first().map(PersistedEvent::sequence),
        Some(kept + 1),
        "the batch right after the extent failed its index"
    );
    assert_eq!(
        after.last().map(PersistedEvent::sequence),
        Some(head),
        "every batch committed"
    );
    assert_eq!(extent(&database), Some((1, kept)), "the extent stays");

    // One stalled line for the stop, not one a batch. The fill reads the gap at once; its page's
    // write fails too: one finding, and it tries again one page's pace later.
    fill.run_until(0);
    assert!(fill.wait_idle(GATE_WAIT), "the fill waits to try again");
    let reports = said(&ledger);
    assert_eq!(reports.len(), 3, "{reports:?}");
    let stall = LedgerRunFactsLine::Stalled {
        cause: ("ledger_sqlite_failed", "write_ledger_run_facts"),
        through: Some(kept),
    };
    assert_eq!(reports[0], LedgerRunFactsReport::Line(stall));
    assert_eq!(
        stall.line(),
        format!(
            "run_facts=stalled cause=ledger_sqlite_failed cause_operation=write_ledger_run_facts through_sequence={kept}"
        )
    );
    assert_eq!(reports[1], building(1, kept, head));
    let failed = finding(&reports[2]);
    assert_eq!(
        (failed.code(), failed.operation(), failed.is_fatal()),
        ("ledger_index_mismatch", "ledger_run_facts_fill", false),
        "a non-fatal finding of the fill"
    );
    assert!(
        failed.detail().is_some_and(|detail| detail
            .contains("cause=ledger_sqlite_failed cause_operation=write_ledger_run_facts")),
        "{failed:?}"
    );
    assert_eq!(fill.waits(), vec![0, PAGE_MS]);

    // Tried again, it fails the same way: no second finding, and the next wait is twice as long.
    fill.run_until(PAGE_MS);
    assert!(fill.wait_idle(GATE_WAIT), "the fill waits to try again");
    assert_eq!(fill.waits(), vec![0, PAGE_MS, 3 * PAGE_MS]);
    assert!(said(&ledger).is_empty(), "each cause once");
    assert_eq!(extent(&database), Some((1, kept)));

    // The fault goes: the fill fills the gap, and the batches extend the extent again.
    doctor(&database, "DROP TRIGGER gate_468_s2a_refuse");
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill is done");
    assert_eq!(said(&ledger), vec![complete(head)]);
    records.whole_run(instance, "neutral.next");
    let latest = head_of(&ledger);
    ledger
        .check_writer_health()
        .expect("the writer never failed");
    ledger.close().expect("close the writer");
    assert_eq!(rows(&database), derived(&verified_records(&database)));
    assert_eq!(extent(&database), Some((1, latest)));
}

#[test]
fn s2a_f_an_untrusted_extent_is_reset_at_the_open_and_filled_back_from_the_head() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    for index in 0..RUNS / 4 {
        records.whole_run(instance, &format!("neutral.pack-{index}"));
    }
    let head = head_of(&ledger);
    ledger.close().expect("close the writer");
    assert!(!rows(&database).is_empty(), "the rows the reset removes");
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET through_sequence={}",
            encode(head + 5)
        ),
    );

    // An extent past the head: the open resets it after the head, removes every row, says so.
    let fill = SteppingScrubClock::new();
    let (ledger, timing) = start(&database, &fill);
    assert_eq!(head_of(&ledger), head);
    assert_eq!(
        reset_line(&timing),
        Some(format!(
            "run_facts=reset stage=verify_ledger_run_facts through_sequence={} head_sequence={head}",
            head + 5
        ))
    );
    assert!(rows(&database).is_empty(), "every row removed");
    assert_eq!(extent(&database), Some((head + 1, head)));

    // The fill fills it back from the head down to 1.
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
fn s2a_g_a_record_that_fails_its_authentication_stops_the_fill_right_before_it() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger);
    let instance = records.instance();
    let before = records.whole_run(instance, PACKAGE);
    let kept = head_of(&ledger);
    ledger.close().expect("close the writer");
    let gate = LedgerRunFactsSkipGate::arm(dir.path()).expect("the skip gate");
    let (older, _) = reopen(&database);
    let older_records = Records::new(&older);
    let mut appended = Vec::new();
    for index in 0..RUNS / 4 {
        appended.extend(older_records.whole_run(instance, &format!("neutral.older-{index}")));
    }
    older.close().expect("close the older writer");
    drop(gate);

    // A dispatch intent in the middle of the gap is damaged after the open, which never reads it.
    let fill = SteppingScrubClock::new();
    let (ledger, _) = start(&database, &fill);
    let head = head_of(&ledger);
    let damaged = appended[4 * (RUNS / 8)].sequence();
    assert!(
        kept + PAGE < damaged && damaged < head,
        "inside the gap, past a page"
    );
    flip_event_id_digit(&database, damaged);

    // The fill stops right before it, with one non-fatal finding.
    fill.run_until(u64::MAX);
    assert!(settled(&ledger), "the fill has nothing more it can do");
    let reports = said(&ledger);
    assert_eq!(reports.len(), 2, "{reports:?}");
    assert_eq!(reports[0], building(1, kept, head));
    let failed = finding(&reports[1]);
    assert_eq!(
        (failed.code(), failed.operation(), failed.is_fatal()),
        ("ledger_index_mismatch", "ledger_run_facts_fill", false)
    );
    let detail = failed.detail().unwrap_or_default();
    assert!(
        detail.contains(&format!("sequence={damaged} "))
            && detail.contains("cause=ledger_record_mismatch cause_operation=verify_sqlite_record"),
        "{detail}"
    );
    assert_eq!(
        extent(&database),
        Some((1, damaged - 1)),
        "the extent stops right before the record"
    );
    // The root cannot be verified past the damaged record: the rows expected are those the
    // records appended before it give.
    assert_eq!(
        rows(&database),
        derived(
            before
                .iter()
                .chain(&appended)
                .filter(|event| event.sequence() < damaged)
        ),
        "every row before it, none at or after it"
    );

    // The writer and the ledger go on: a run commits, and nothing is latched.
    let next = Records::new(&ledger).whole_run(instance, "neutral.next");
    assert_eq!(
        next.last().map(PersistedEvent::sequence),
        Some(head_of(&ledger))
    );
    ledger
        .check_writer_health()
        .expect("the writer never failed");
    assert!(ledger.scrub_finding().is_none(), "no fatal finding");
    assert!(said(&ledger).is_empty(), "each cause once");
    ledger.close().expect("close the writer");
    assert_eq!(
        extent(&database),
        Some((1, damaged - 1)),
        "until the next open"
    );
}

#[test]
fn s2a_h_the_close_stops_the_fill_inside_its_page_which_is_not_written() {
    let dir = tempfile::tempdir().expect("state root");
    let database = without_run_index(dir.path());
    let fill = SteppingScrubClock::new();
    let (ledger, _) = start(&database, &fill);
    let opened = extent(&database);

    // The fill reads its first page and is held inside the page's read transaction.
    fill.hold_chunks(true);
    fill.run_until(u64::MAX);
    assert!(
        fill.wait_held(GATE_WAIT),
        "the fill is inside its first page"
    );
    ledger.close().expect("the close stops the fill");
    assert!(fill.has_ended(), "the fill's thread ended");
    assert_eq!(
        extent(&database),
        opened,
        "the page it was in is not written"
    );
    assert!(rows(&database).is_empty(), "no row of that page");
}

#[test]
fn s2a_i_the_fill_looks_at_no_more_records_than_its_rate_allows_and_one_page() {
    let dir = tempfile::tempdir().expect("state root");
    let database = without_run_index(dir.path());
    let fill = SteppingScrubClock::new();
    let (ledger, _) = start(&database, &fill);
    let mut fastest = ROWS_PER_SECOND;
    let mut seen = 0;
    // Four limits of the fill's clock; before the third the rate doubles, from the next page on.
    for (limit, rate) in [
        (3 * PAGE_MS / 2, None),
        (7 * PAGE_MS / 2, None),
        (9 * PAGE_MS / 2, Some(2 * ROWS_PER_SECOND)),
        (6 * PAGE_MS, None),
    ] {
        if let Some(rate) = rate {
            ledger.set_scrub_rows_per_second(rate).expect("a new rate");
            fastest = fastest.max(rate);
        }
        fill.run_until(limit);
        assert!(
            fill.wait_idle(GATE_WAIT),
            "the fill waits for its next page at {limit} ms"
        );
        let examined = fill_of(&ledger).examined();
        assert!(examined > seen, "it went on by {limit} ms");
        assert!(
            examined * 1_000 <= fastest * limit + PAGE * 1_000,
            "{examined} records by {limit} ms at {fastest} a second"
        );
        seen = examined;
    }
    assert!(
        seen < 3 * RUNS as u64,
        "not done yet: every page waited for its time"
    );
    ledger.close().expect("close the writer");
}

#[test]
fn s2a_j_every_statement_the_fill_adds_passes_the_plan_rule() {
    for sql in fill_statements() {
        let check = check_plan(&sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        // Each finds its rows by a key: no step scans a table.
        assert!(
            check.plan.iter().any(|step| step.contains("SEARCH "))
                && !check
                    .plan
                    .iter()
                    .any(|step| step.trim_start().starts_with("SCAN ")),
            "{sql}: {check:?}"
        );
    }
}
