// SPDX-License-Identifier: AGPL-3.0-only

//! How far the background scrub is lies in the ledger, and a restart goes on there (since 0.12.196,
//! `contracts/ledger-observer.md` §15).
//!
//! - p1: a stretch of a pass is recorded; the next open says where it stands and reads from the last
//!   record that stretch authenticated, not from the first.
//! - p2: that record is authenticated again: damage there is the scrub's finding, with the code any
//!   other row's damage has.
//! - p3: the whole-file check's interval counts over restarts, from the end of the latest round.
//! - p4: a check the Runtime's end cut off is said at the next open and runs again at its pass's end,
//!   ten minutes after the open.
//! - p5: nothing is said at a first open; a round missing for seven days is said once a day, over
//!   restarts too, until a round ends.
//! - p6: progress that does not hold together starts the pass at the first record, recorded.
//! - p7: a whole-file check that is due waits until the ledger has been open for ten minutes; the pass
//!   before it keeps its place, over a restart too.
//! - p8: a missing round says whether a pass is missing or only the whole-file check after one.
//! - p9: an open that finds no record of the scrub reads the other health records at the scrub's pace,
//!   and the status and the daemon's log say so meanwhile.
//! - p10: a whole-file check whose own interval is as long as the days a round may be missing is not
//!   said to be missing when it falls due.
//! - p11: that search ends at its limit: the pass begins, the open's record is written at once, and the
//!   next open finds it in its first statement.
//! - p12: a pass that a restart left after its last record reads only what was written since, and that
//!   is not a time every record was read at; a whole pass is.
//!
//! Every root is a real formal root on disk, and a restart is a close and an open of the Runtime's
//! writer over it. The scrub runs on a stepping clock the test drives, whose Unix time the test
//! chooses for each start (`SteppingScrubClock::starting_at`), so nothing reads the time or waits for
//! it. `GATE_WAIT` only bounds a broken run.

use crate::global::{
    GlobalLedger, LedgerFailurePlan, LedgerMaintenance, LedgerOpenTiming, LedgerScrubClock,
    LedgerScrubPolicy, LedgerScrubProgressPolicy, LedgerStorageReport, LedgerWalPolicy,
    LedgerWritePolicy, Sha256SecretFingerprinter, SteppingScrubClock,
};
use crate::{LedgerCode, LedgerLocation};
use actingcommand_contract::outcome::{Category, Outcome};
use actingcommand_contract::{
    AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventQuery, EventSeverity,
    EventSource, EventType, IdentifierIssuer, LedgerCheckInterrupted, LedgerCheckInterruption,
    LedgerCheckPhase, LedgerCheckStatus, LedgerSegmentEdge, MonitorPayloadDraft, OriginModule,
    OwnerEpoch, SanitizedEventDraft,
};
use actingcommand_runtime_database::{DatabaseLocation, MaintenanceLimits, RuntimeDatabase};
use actingcommand_runtime_state::RuntimeStateStore;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

const GATE_WAIT: Duration = Duration::from_secs(60);
// The State integrity key and the writer's owner id: neutral fixture words.
const STATE_KEY: &[u8] = b"ledger-scrub-fixture";
const OWNER: &str = "ledger-scrub-fixture";
/// The Unix time of a root's first start.
const AT_MS: u64 = 1_752_147_200_000;
const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 86_400_000;
/// The fixture's records, read by a pass in chunks of `CHUNK_ROWS`, one every `CHUNK_MS`.
const RECORDS: u64 = 40;
const CHUNK_ROWS: u64 = 8;
const ROWS_PER_SECOND: u64 = 4;
const CHUNK_MS: u64 = 2_000;
/// The scrub's record interval: a pass's third chunk is the first after it.
const RECORD_MS: u64 = 2 * CHUNK_MS;
/// What the third chunk leaves read.
const THIRD_CHUNK: u64 = 3 * CHUNK_ROWS;
const OVERDUE_DAYS: u64 = 7;
/// How long a ledger has been open before its whole-file check begins.
const AFTER_OPEN_MS: u64 = 600_000;
/// The health records an open reads in one statement (the tests' chunk of a newest-first read), the
/// time they take at the scrub's rate, and how many statements it reads at most.
const SEARCHED_ROWS: u64 = 4;
const SEARCHED_MS: u64 = 1_000;
const SEARCHES: u64 = 16;

fn epoch() -> OwnerEpoch {
    *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport()
}

// `monitor.probe_requested`, an observational record without links.
fn draft(ids: &IdentifierIssuer) -> SanitizedEventDraft {
    EventDraft::new(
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
    .sanitize(&Sha256SecretFingerprinter::new(b"ledger-scrub-fixture").expect("salt"))
    .expect("an observational draft")
}

/// A stored sequence (`ordered-u64-v1`).
fn stored(sequence: u64) -> i64 {
    (sequence ^ (1_u64 << 63)) as i64
}

/// The two paces of a start's scrub, and whether its whole-file check meets a log that is over its
/// limit and is not copied back.
#[derive(Clone, Copy)]
struct Pace {
    pass_interval_ms: u64,
    whole_file_check_interval_ms: u64,
    log_over_limit: bool,
}

/// A pass an hour, a whole-file check a day.
const DAILY: Pace = Pace {
    pass_interval_ms: HOUR_MS,
    whole_file_check_interval_ms: DAY_MS,
    log_over_limit: false,
};

/// A pass an hour, each with a whole-file check at its end.
const EACH_PASS: Pace = Pace {
    whole_file_check_interval_ms: 1,
    ..DAILY
};

// A formal root as acsetup leaves it.
struct Root {
    directory: TempDir,
    database: Arc<RuntimeDatabase>,
}

impl Root {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("state root");
        let database = Arc::new(
            RuntimeStateStore::open_database(directory.path(), STATE_KEY).expect("State database"),
        );
        let limits = MaintenanceLimits::default();
        let maintenance = LedgerMaintenance::acquire(
            directory.path(),
            true,
            limits,
            limits.deadline().expect("deadline"),
        )
        .expect("maintenance owner");
        maintenance
            .initialize_empty(&database)
            .expect("formal ledger");
        maintenance
            .open_writer(Arc::clone(&database), OWNER.into())
            .expect("formal writer")
            .close()
            .expect("close the formal writer");
        Self {
            directory,
            database,
        }
    }

    /// A start: the Runtime's writer, its scrub on `clock`, returned once the scrub has read where it
    /// stands and waits for its first pass.
    fn start(&self, clock: &Arc<SteppingScrubClock>, pace: Pace) -> GlobalLedger {
        let progress =
            LedgerScrubProgressPolicy::new(RECORD_MS, OVERDUE_DAYS).expect("progress policy");
        let mut scrub = LedgerScrubPolicy::new(
            ROWS_PER_SECOND,
            usize::try_from(CHUNK_ROWS).expect("a chunk"),
            pace.pass_interval_ms,
        )
        .and_then(|scrub| {
            scrub.with_whole_file_check_interval_ms(pace.whole_file_check_interval_ms)
        })
        .expect("scrub policy")
        .with_progress(progress)
        .with_clock(Arc::clone(clock) as Arc<dyn LedgerScrubClock>);
        if pace.log_over_limit {
            // A limit of one byte, on a clock no round of which ever runs: the log's file is
            // measured, and it is longer. The check waits a millisecond for the log, in vain.
            scrub = scrub.with_wal_checkpoint(
                LedgerWalPolicy::new(1_000, 1, 1)
                    .expect("log policy")
                    .with_clock(SteppingScrubClock::new()),
            );
        }
        let plan = LedgerFailurePlan::new(
            LedgerWritePolicy::new(1, vec![0], 120_000, 1_000, 1_073_741_824)
                .expect("write policy"),
            &self.directory.path().canonicalize().expect("state root"),
            None,
            epoch(),
            AT_MS,
        )
        .with_scrub(scrub);
        let limits = MaintenanceLimits::default();
        let ledger = LedgerMaintenance::acquire(
            self.directory.path(),
            false,
            limits,
            limits.deadline().expect("deadline"),
        )
        .expect("maintenance owner")
        .open_writer_timed(
            Arc::clone(&self.database),
            OWNER.into(),
            Some(plan),
            &mut LedgerOpenTiming::default(),
        )
        .expect("the Runtime's writer");
        assert!(clock.wait_idle(GATE_WAIT), "the scrub waits for its pass");
        assert!(ledger.scrub_finding().is_none(), "nothing found");
        ledger
    }

    /// The first start at `AT_MS`, with `RECORDS` records.
    fn first_start(&self, clock: &Arc<SteppingScrubClock>, pace: Pace) -> GlobalLedger {
        let ledger = self.start(clock, pace);
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        for _ in 0..RECORDS {
            ledger.append(draft(&ids)).expect("a record");
        }
        ledger
    }

    /// Changes the root through the writer's own connection, between its commits.
    fn write(&self, sql: &str) {
        self.database
            .connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("the shared connection")
            .execute_batch(sql)
            .expect("write to the fixture");
    }

    /// Rows enough for a whole-file check to look at its stop and at the log's length.
    fn furnish(&self) {
        self.write(
            "CREATE TABLE fixture_rows (v INTEGER NOT NULL);
             INSERT INTO fixture_rows (v) WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 5000) SELECT v FROM n;",
        );
    }
}

/// Runs the scrub until it waits for something due after `limit_ms`.
fn run(ledger: &GlobalLedger, clock: &SteppingScrubClock, limit_ms: u64) {
    clock.run_until(limit_ms);
    assert!(clock.wait_idle(GATE_WAIT), "the scrub waits again");
    assert!(!clock.has_ended(), "the scrub goes on");
    assert!(ledger.scrub_finding().is_none(), "nothing found");
}

/// The scrub's records of `code`, in ledger order, each with its sequence.
fn recorded(ledger: &GlobalLedger, code: LedgerCode) -> Vec<(u64, Outcome)> {
    ledger
        .query(EventQuery {
            event_type: Some(EventType::LedgerHealthObserved),
            ..EventQuery::default()
        })
        .expect("the health records")
        .iter()
        .filter_map(|record| {
            let outcome = record.payload().outcome()?;
            outcome
                .is(code)
                .then(|| (record.sequence(), outcome.clone()))
        })
        .collect()
}

fn newest(ledger: &GlobalLedger, code: LedgerCode) -> Outcome {
    recorded(ledger, code)
        .pop()
        .expect("a record of the scrub")
        .1
}

fn integer(outcome: &Outcome, key: &str) -> Option<u64> {
    outcome.value(key).and_then(serde_json::Value::as_u64)
}

fn word<'a>(outcome: &'a Outcome, key: &str) -> Option<&'a str> {
    outcome.value(key).and_then(serde_json::Value::as_str)
}

fn status(ledger: &GlobalLedger) -> LedgerCheckStatus {
    ledger.check_status().expect("the scrub's status")
}

/// The two lines an open says for the daemon's log: that the scrub looks for its newest record, and
/// what it found, which is returned.
fn open_line(ledger: &GlobalLedger) -> LedgerStorageReport {
    let mut lines = ledger.take_storage_reports();
    let line = lines.pop().expect("a line for the open");
    let [search] = lines.as_slice() else {
        panic!("two lines for the open: {lines:?}, {line:?}");
    };
    assert_search_line(search);
    assert!(line.outcome.is(LedgerCode::LedgerCheckProgress), "{line:?}");
    assert!(line.developer.starts_with("at=open "), "{line:?}");
    line
}

fn assert_search_line(line: &LedgerStorageReport) {
    assert!(line.outcome.is(LedgerCode::LedgerCheckProgress), "{line:?}");
    assert_eq!(word(&line.outcome, "check_phase"), Some("searching"));
    assert!(
        line.developer
            .starts_with("at=search phase=searching rows_total="),
        "{line:?}"
    );
}

/// Writes `count` health records that are not the scrub's.
fn other_findings(ledger: &GlobalLedger, count: u64) {
    for _ in 0..count {
        ledger.queue.capture_finding(
            Outcome::new(LedgerCode::LedgerCaptureBufferBusy)
                .segment_edge(LedgerSegmentEdge::Started),
        );
    }
    assert_eq!(
        u64::try_from(recorded(ledger, LedgerCode::LedgerCaptureBufferBusy).len()),
        Ok(count)
    );
}

/// The chunks a start's one pass read: the scrub waited for the pass, for each chunk and, last, for
/// what comes after the pass, beside the wait of a whole-file check for its time after the open.
fn chunks(clock: &SteppingScrubClock) -> u64 {
    let waits = clock.waits();
    let of_the_pass = waits.iter().filter(|due| **due != AFTER_OPEN_MS).count();
    u64::try_from(of_the_pass).expect("the waits") - 2
}

/// The chunks of a pass that reads the records `from..=head`.
fn chunks_from(from: u64, head: u64) -> u64 {
    (head + 1 - from).div_ceil(CHUNK_ROWS)
}

#[test]
fn scrub_p1_a_stretch_of_a_pass_is_recorded_and_the_next_open_goes_on_there() {
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, DAILY);
    let first = status(&ledger);
    assert_eq!(
        (first.checked_at_unix_ms, first.unchecked_since_unix_ms),
        (None, Some(AT_MS)),
        "a first open counts from itself"
    );
    assert_eq!((first.rows_checked, first.interrupted), (0, None));
    assert!(
        recorded(&ledger, LedgerCode::LedgerCheckProgress).is_empty(),
        "and writes nothing yet: the ledger has no health record to read past"
    );

    // The third chunk is the first after the record interval; the fourth is not recorded.
    run(&ledger, &clock, 3 * CHUNK_MS);
    assert_eq!(status(&ledger).rows_checked, THIRD_CHUNK + CHUNK_ROWS);
    let records = recorded(&ledger, LedgerCode::LedgerCheckProgress);
    let [(_, stretch)] = records.as_slice() else {
        panic!("one record for the stretch: {records:?}");
    };
    assert_eq!(stretch.category(), Category::Info);
    assert_eq!(integer(stretch, "check_position"), Some(THIRD_CHUNK));
    assert_eq!(word(stretch, "check_phase"), Some("rows"));
    assert_eq!(integer(stretch, "unchecked_since_unix_ms"), Some(AT_MS));
    ledger.close().expect("close the writer");

    // The next open says where it stands before it reads a record.
    let clock = SteppingScrubClock::starting_at(AT_MS + HOUR_MS);
    let ledger = root.start(&clock, DAILY);
    let opened = status(&ledger);
    assert_eq!(opened.rows_checked, THIRD_CHUNK, "where the record says");
    assert_eq!(opened.unchecked_since_unix_ms, Some(AT_MS));
    assert_eq!(
        open_line(&ledger).developer,
        format!(
            "at=open checked_at_unix_ms=never unchecked_since_unix_ms={AT_MS} phase=rows rows_checked={THIRD_CHUNK} rows_total={} search=found searched_records=1 search_ms=0",
            opened.rows_total
        )
    );

    // Its pass reads the last record of the stretch and those after it, no other.
    run(&ledger, &clock, HOUR_MS - 1);
    let passed = status(&ledger);
    assert_eq!(passed.phase, LedgerCheckPhase::Waiting);
    assert_eq!(passed.rows_checked, passed.rows_total);
    assert_eq!(
        chunks(&clock),
        chunks_from(THIRD_CHUNK, passed.rows_total),
        "the pass went on from record {THIRD_CHUNK}"
    );
    assert_eq!(
        word(
            &newest(&ledger, LedgerCode::LedgerCheckProgress),
            "check_phase"
        ),
        Some("waiting"),
        "the pass's end is recorded, so the next open reads from the first record"
    );
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p2_the_record_it_goes_on_from_is_authenticated_again_and_damage_there_is_the_finding() {
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, DAILY);
    run(&ledger, &clock, 2 * CHUNK_MS);
    assert_eq!(
        integer(
            &newest(&ledger, LedgerCode::LedgerCheckProgress),
            "check_position"
        ),
        Some(THIRD_CHUNK)
    );
    ledger.close().expect("close the writer");

    let clock = SteppingScrubClock::starting_at(AT_MS + HOUR_MS);
    let ledger = root.start(&clock, DAILY);
    // The keyed tag of the record the scrub goes on from: its stored hash, which the record after it
    // names, stays as it is, so only this record's own check can tell.
    root.write(&format!(
        "UPDATE ledger_events SET integrity_tag = substr(integrity_tag, 1, length(integrity_tag) - 1) || CASE substr(integrity_tag, -1) WHEN '0' THEN '1' ELSE '0' END WHERE sequence = {}",
        stored(THIRD_CHUNK)
    ));

    clock.run_until(HOUR_MS - 1);
    assert!(clock.wait_idle(GATE_WAIT), "the scrub stops");
    assert!(clock.has_ended(), "it ended at its finding");
    assert_eq!(clock.now(), 0, "found by the first chunk");
    let finding = ledger.scrub_finding().expect("the scrub's finding");
    assert!(finding.is_fatal());
    assert_eq!(
        (finding.code(), finding.operation()),
        (
            LedgerCode::LedgerRecordMismatch.as_str(),
            LedgerLocation::VerifySqliteRecord.as_str()
        ),
        "the code of a damaged row anywhere in a pass"
    );
    let stopped = status(&ledger);
    assert_eq!(
        (stopped.phase, stopped.rows_checked),
        (LedgerCheckPhase::Rows, THIRD_CHUNK),
        "it did not start over"
    );
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p3_the_interval_of_the_whole_file_check_counts_over_restarts() {
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, DAILY);
    run(&ledger, &clock, HOUR_MS - 1);
    assert!(
        recorded(&ledger, LedgerCode::LedgerCheckRoundEnded).is_empty(),
        "the check is due a day after the first open"
    );
    ledger.close().expect("close the writer");

    // A second start a moment before that day is over: its first pass ends after it.
    let start = AT_MS + DAY_MS - 1;
    let clock = SteppingScrubClock::starting_at(start);
    let ledger = root.start(&clock, DAILY);
    run(&ledger, &clock, HOUR_MS - 1);
    let rounds = recorded(&ledger, LedgerCode::LedgerCheckRoundEnded);
    let [(_, round)] = rounds.as_slice() else {
        panic!("one round: {rounds:?}");
    };
    let checked = status(&ledger);
    let checked_at = checked.checked_at_unix_ms.expect("a round has ended");
    assert!((start..start + HOUR_MS).contains(&checked_at));
    assert_eq!(checked.unchecked_since_unix_ms, None);
    assert_eq!(checked.phase, LedgerCheckPhase::Waiting);
    assert_eq!(integer(round, "checked_at_unix_ms"), Some(checked_at));
    assert_eq!(word(round, "check_phase"), Some("waiting"));
    assert_eq!(
        ledger
            .take_storage_reports()
            .iter()
            .filter(|line| line.outcome.is(LedgerCode::LedgerCheckRoundEnded))
            .count(),
        1,
        "and one line for the daemon's log"
    );
    ledger.close().expect("close the writer");

    // Starts within a day of it read the records and leave the file alone; the first start after
    // that day checks it again.
    for (start, rounds) in [(checked_at + HOUR_MS, 1), (checked_at + DAY_MS, 2)] {
        let clock = SteppingScrubClock::starting_at(start);
        let ledger = root.start(&clock, DAILY);
        assert_eq!(status(&ledger).checked_at_unix_ms, Some(checked_at));
        run(&ledger, &clock, HOUR_MS - 1);
        let passed = status(&ledger);
        assert_eq!(passed.rows_checked, passed.rows_total, "a whole pass");
        assert_eq!(
            chunks(&clock),
            chunks_from(1, passed.rows_total),
            "from the first record"
        );
        assert_eq!(
            recorded(&ledger, LedgerCode::LedgerCheckRoundEnded).len(),
            rounds,
            "at {start}"
        );
        ledger.close().expect("close the writer");
    }
}

#[test]
fn scrub_p4_a_check_the_runtimes_end_cut_off_is_said_and_runs_again_at_the_next_open() {
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, EACH_PASS);
    root.furnish();
    clock.hold_whole_file_check(true);
    clock.run_until(HOUR_MS - 1);
    assert!(
        clock.wait_whole_file_check_held(GATE_WAIT),
        "the pass ends with the whole-file check"
    );
    let running = status(&ledger);
    assert_eq!(running.phase, LedgerCheckPhase::WholeFile);
    assert_eq!(running.rows_checked, running.rows_total);
    let before = newest(&ledger, LedgerCode::LedgerCheckProgress);
    assert_eq!(word(&before, "check_phase"), Some("whole_file"));
    assert_eq!(
        integer(&before, "check_position"),
        Some(running.rows_total),
        "every record is read"
    );
    ledger.close().expect("the close ends the check");

    let start = AT_MS + HOUR_MS;
    let clock = SteppingScrubClock::starting_at(start);
    let ledger = root.start(&clock, EACH_PASS);
    let interrupted = Some(LedgerCheckInterrupted {
        at_unix_ms: start,
        by: LedgerCheckInterruption::RuntimeEnded,
    });
    let opened = status(&ledger);
    assert_eq!(opened.interrupted, interrupted);
    assert_eq!(opened.rows_checked, running.rows_total);
    let said = newest(&ledger, LedgerCode::LedgerCheckProgress);
    assert_eq!(word(&said, "interrupted_by"), Some("runtime_ended"));
    assert_eq!(integer(&said, "interrupted_at_unix_ms"), Some(start));
    assert!(
        recorded(&ledger, LedgerCode::LedgerCheckRoundEnded).is_empty(),
        "no round has ended"
    );

    // The pass reads what was written since, and the check runs again, to its end, but not at once.
    run(&ledger, &clock, HOUR_MS - 1);
    let checked = status(&ledger);
    assert_eq!(
        checked.checked_at_unix_ms,
        Some(start + AFTER_OPEN_MS),
        "ten minutes after the open: {checked:?}"
    );
    assert_eq!(checked.interrupted, interrupted, "still the latest one");
    assert_eq!(
        chunks(&clock),
        chunks_from(running.rows_total, checked.rows_total)
    );
    assert_eq!(
        recorded(&ledger, LedgerCode::LedgerCheckRoundEnded).len(),
        1
    );
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p5_a_round_missing_for_seven_days_is_said_once_a_day_until_one_ends() {
    let never_ends = Pace {
        pass_interval_ms: 3 * DAY_MS,
        whole_file_check_interval_ms: 1,
        log_over_limit: true,
    };
    let said_at = |ledger: &GlobalLedger| -> Vec<u64> {
        recorded(ledger, LedgerCode::LedgerCheckOverdue)
            .iter()
            .filter_map(|(_, outcome)| integer(outcome, "overdue_said_unix_ms"))
            .collect()
    };
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, never_ends);
    root.furnish();

    // Three passes in seven days, and the log cuts each one's check off: nothing is overdue yet.
    run(&ledger, &clock, 7 * DAY_MS - 1);
    let stopped = recorded(&ledger, LedgerCode::LedgerWholeFileCheckStopped);
    assert_eq!(stopped.len(), 3, "{stopped:?}");
    for (_, outcome) in &stopped {
        assert_eq!(word(outcome, "interrupted_by"), Some("log_over_limit"));
        assert_eq!(word(outcome, "check_phase"), Some("waiting"));
        assert_eq!(integer(outcome, "elapsed_ms"), Some(1), "it waited");
    }
    assert!(clock.checked_tables().is_empty(), "no table was begun");
    assert_eq!(
        status(&ledger).interrupted.map(|last| last.by),
        Some(LedgerCheckInterruption::LogOverLimit)
    );
    assert!(said_at(&ledger).is_empty(), "seven days are not over");

    // From then on once a day, a record and a line each time.
    run(&ledger, &clock, 8 * DAY_MS + HOUR_MS);
    assert_eq!(said_at(&ledger), [AT_MS + 7 * DAY_MS, AT_MS + 8 * DAY_MS]);
    let overdue = newest(&ledger, LedgerCode::LedgerCheckOverdue);
    assert_eq!(overdue.category(), Category::Warning);
    assert_eq!(integer(&overdue, "elapsed_ms"), Some(8 * DAY_MS));
    assert_eq!(integer(&overdue, "limit_ms"), Some(OVERDUE_DAYS * DAY_MS));
    assert_eq!(
        word(&overdue, "check_missing"),
        Some("whole_file"),
        "every record was read two days before"
    );
    let tables = overdue
        .value("check_tables_left")
        .and_then(serde_json::Value::as_array)
        .expect("the tables that no check has found sound");
    assert!(
        ["sqlite_schema", "ledger_events", "fixture_rows"]
            .iter()
            .all(|table| tables.iter().any(|left| left == table)),
        "{tables:?}"
    );
    assert_eq!(
        ledger
            .take_storage_reports()
            .iter()
            .filter(|line| line.outcome.is(LedgerCode::LedgerCheckOverdue))
            .count(),
        2
    );
    ledger.close().expect("close the writer");

    // A restart does not say it again before the day is over, and says it then.
    let clock = SteppingScrubClock::starting_at(AT_MS + 8 * DAY_MS + 2 * HOUR_MS);
    let ledger = root.start(&clock, never_ends);
    run(&ledger, &clock, 22 * HOUR_MS - 1);
    assert_eq!(said_at(&ledger).len(), 2, "said two hours before the start");
    run(&ledger, &clock, 22 * HOUR_MS);
    assert_eq!(said_at(&ledger).last(), Some(&(AT_MS + 9 * DAY_MS)));
    ledger.close().expect("close the writer");

    // A round ends: nothing is missing any more, the days after it included.
    let clock = SteppingScrubClock::starting_at(AT_MS + 9 * DAY_MS + HOUR_MS);
    let ledger = root.start(
        &clock,
        Pace {
            log_over_limit: false,
            ..never_ends
        },
    );
    run(&ledger, &clock, 5 * DAY_MS);
    assert!(status(&ledger).checked_at_unix_ms.is_some());
    assert_eq!(said_at(&ledger).len(), 3, "not said again");
    assert_eq!(
        integer(
            &newest(&ledger, LedgerCode::LedgerCheckRoundEnded),
            "overdue_said_unix_ms"
        ),
        None
    );
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p6_progress_that_does_not_hold_together_starts_the_pass_again_and_says_so() {
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, DAILY);
    // A position no record before this one has.
    ledger.queue.capture_finding(
        Outcome::new(LedgerCode::LedgerCheckProgress)
            .operation(LedgerLocation::LedgerScrub)
            .check_position(1_000_000_u64)
            .check_phase(LedgerCheckPhase::Rows)
            .unchecked_since_unix_ms(AT_MS),
    );
    let records = recorded(&ledger, LedgerCode::LedgerCheckProgress);
    let [(unusable, _)] = records.as_slice() else {
        panic!("the one record: {records:?}");
    };
    let unusable = *unusable;
    ledger.close().expect("close the writer");

    let start = AT_MS + HOUR_MS;
    let clock = SteppingScrubClock::starting_at(start);
    let ledger = root.start(&clock, DAILY);
    let opened = status(&ledger);
    assert_eq!(opened.rows_checked, 0);
    assert_eq!(opened.unchecked_since_unix_ms, Some(start));
    let said = newest(&ledger, LedgerCode::LedgerCheckProgress);
    assert_eq!(
        integer(&said, "ledger_sequence"),
        Some(unusable),
        "{said:?}"
    );
    assert_eq!(integer(&said, "check_position"), Some(0));
    let line = open_line(&ledger);
    assert!(
        line.developer
            .ends_with(&format!(" unusable_record={unusable}")),
        "{line:?}"
    );

    run(&ledger, &clock, HOUR_MS - 1);
    assert_eq!(
        chunks(&clock),
        chunks_from(1, status(&ledger).rows_total),
        "the pass read every record"
    );
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p7_a_whole_file_check_waits_until_the_ledger_has_been_open_for_ten_minutes() {
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, EACH_PASS);
    root.furnish();
    // The pass ends within seconds and its check is due; it does not begin.
    run(&ledger, &clock, AFTER_OPEN_MS - 1);
    let waiting = status(&ledger);
    assert_eq!(waiting.phase, LedgerCheckPhase::Rows);
    assert_eq!(waiting.rows_checked, waiting.rows_total, "every record");
    assert_eq!(clock.whole_file_check_steps(), 0, "no check has begun");
    ledger.close().expect("close the writer");

    // A restart meanwhile cut no check off and does not start the pass over; the check waits for ten
    // minutes of the new open.
    let start = AT_MS + HOUR_MS;
    let clock = SteppingScrubClock::starting_at(start);
    let ledger = root.start(&clock, EACH_PASS);
    let opened = status(&ledger);
    assert_eq!(opened.interrupted, None);
    assert!(opened.rows_checked >= THIRD_CHUNK, "{opened:?}");
    run(&ledger, &clock, AFTER_OPEN_MS - 1);
    assert_eq!(clock.whole_file_check_steps(), 0, "no check has begun");
    assert!(recorded(&ledger, LedgerCode::LedgerCheckRoundEnded).is_empty());

    run(&ledger, &clock, HOUR_MS - 1);
    assert!(clock.whole_file_check_steps() > 0, "the check ran");
    let checked = status(&ledger);
    assert_eq!(checked.checked_at_unix_ms, Some(start + AFTER_OPEN_MS));
    assert_eq!(
        chunks(&clock),
        chunks_from(opened.rows_checked, checked.rows_total),
        "the pass went on where the one before stood"
    );
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p8_a_missing_round_says_whether_a_pass_or_only_the_whole_file_check_is_missing() {
    let never_ends = Pace {
        pass_interval_ms: 3 * DAY_MS,
        whole_file_check_interval_ms: 1,
        log_over_limit: true,
    };
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, never_ends);
    root.furnish();
    run(&ledger, &clock, 2 * CHUNK_MS);
    ledger.close().expect("close the writer in its first pass");

    // Seven days later no pass has read every record. The first one then does, and the log cuts its
    // whole-file check off: a day later that check alone is missing.
    let start = AT_MS + 7 * DAY_MS;
    let clock = SteppingScrubClock::starting_at(start);
    let ledger = root.start(&clock, never_ends);
    run(&ledger, &clock, DAY_MS + HOUR_MS);
    let said = recorded(&ledger, LedgerCode::LedgerCheckOverdue);
    let [(_, no_pass), (_, no_check)] = said.as_slice() else {
        panic!("once a day: {said:?}");
    };
    assert_eq!(word(no_pass, "check_missing"), Some("rows"));
    assert_eq!(integer(no_pass, "rows_checked_at_unix_ms"), None);
    assert_eq!(word(no_check, "check_missing"), Some("whole_file"));
    let read_at = integer(no_check, "rows_checked_at_unix_ms").expect("a pass has ended");
    assert!((start..start + AFTER_OPEN_MS).contains(&read_at));
    let lines = ledger.take_storage_reports();
    for missing in ["missing=rows ", "missing=whole_file "] {
        assert!(
            lines
                .iter()
                .any(|line| line.outcome.is(LedgerCode::LedgerCheckOverdue)
                    && line.developer.starts_with(missing)),
            "{missing}: {lines:?}"
        );
    }
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p9_an_open_that_finds_no_progress_reads_the_other_health_records_at_the_scrubs_pace() {
    let root = Root::new();
    // A start whose scrub never runs, as if every one before had been of an earlier version: the
    // ledger's health records are other findings of its own.
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, DAILY);
    other_findings(&ledger, 2 * SEARCHED_ROWS + 2);
    ledger.close().expect("close the writer");

    let start = AT_MS + HOUR_MS;
    let clock = SteppingScrubClock::starting_at(start);
    let ledger = root.start(&clock, DAILY);
    assert_eq!(clock.waits(), [SEARCHED_MS], "it waits after the first");
    let searching = status(&ledger);
    assert_eq!(searching.phase, LedgerCheckPhase::Searching);
    assert_eq!(
        (
            searching.checked_at_unix_ms,
            searching.unchecked_since_unix_ms
        ),
        (None, None),
        "it does not know yet"
    );
    assert_eq!(searching.rows_checked, 0);
    assert!(searching.rows_total > RECORDS, "{searching:?}");
    let lines = ledger.take_storage_reports();
    let [line] = lines.as_slice() else {
        panic!("one line while it searches: {lines:?}");
    };
    assert_search_line(line);
    run(&ledger, &clock, SEARCHED_MS);
    assert_eq!(clock.waits(), [SEARCHED_MS, 2 * SEARCHED_MS]);
    assert_eq!(status(&ledger), searching);

    // The last two are read: this is a first open, counted from its beginning, and its pass begins.
    run(&ledger, &clock, 2 * SEARCHED_MS);
    let opened = status(&ledger);
    assert_eq!(opened.phase, LedgerCheckPhase::Rows);
    assert_eq!(opened.unchecked_since_unix_ms, Some(start));
    assert!(opened.rows_checked > 0, "{opened:?}");
    let lines = ledger.take_storage_reports();
    let [line] = lines.as_slice() else {
        panic!("one line once it has ended: {lines:?}");
    };
    assert!(line.developer.starts_with("at=open "), "{line:?}");
    assert!(
        line.developer
            .ends_with(" search=none searched_records=10 search_ms=2000"),
        "{line:?}"
    );
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p10_a_whole_file_check_that_only_now_falls_due_is_not_said_to_be_missing() {
    let weekly = Pace {
        pass_interval_ms: OVERDUE_DAYS * DAY_MS / 2,
        whole_file_check_interval_ms: OVERDUE_DAYS * DAY_MS,
        log_over_limit: false,
    };
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, weekly);
    run(&ledger, &clock, OVERDUE_DAYS * DAY_MS + HOUR_MS);
    assert_eq!(
        recorded(&ledger, LedgerCode::LedgerCheckRoundEnded).len(),
        1,
        "the third pass ends with the check"
    );
    assert!(recorded(&ledger, LedgerCode::LedgerCheckOverdue).is_empty());
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p11_the_search_for_progress_ends_at_its_limit_and_the_next_open_finds_a_record_at_once() {
    let root = Root::new();
    // More health records than an open reads, none of the scrub's.
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, DAILY);
    other_findings(&ledger, (SEARCHES + 4) * SEARCHED_ROWS);
    ledger.close().expect("close the writer");

    // The search reads its statements at the scrub's rate, and the last of them ends it.
    let start = AT_MS + HOUR_MS;
    let clock = SteppingScrubClock::starting_at(start);
    let ledger = root.start(&clock, DAILY);
    let search_ms = (SEARCHES - 1) * SEARCHED_MS;
    run(&ledger, &clock, search_ms - 1);
    let waited: Vec<u64> = (1..SEARCHES).map(|nth| nth * SEARCHED_MS).collect();
    assert_eq!(clock.waits(), waited);
    assert_eq!(status(&ledger).phase, LedgerCheckPhase::Searching);
    assert!(recorded(&ledger, LedgerCode::LedgerCheckProgress).is_empty());

    // The pass begins at the first record with no further wait, and the open's record is written.
    run(&ledger, &clock, search_ms);
    assert_eq!(clock.now(), search_ms);
    let opened = status(&ledger);
    assert_eq!(opened.phase, LedgerCheckPhase::Rows);
    assert_eq!(opened.unchecked_since_unix_ms, Some(start));
    assert_eq!(opened.rows_checked, CHUNK_ROWS, "the first chunk");
    let records = recorded(&ledger, LedgerCode::LedgerCheckProgress);
    let [(_, first)] = records.as_slice() else {
        panic!("one record for the open: {records:?}");
    };
    assert_eq!(integer(first, "check_position"), Some(0));
    assert_eq!(word(first, "check_phase"), Some("rows"));
    assert_eq!(integer(first, "unchecked_since_unix_ms"), Some(start));
    let line = open_line(&ledger);
    let searched = SEARCHES * SEARCHED_ROWS;
    assert!(
        line.developer.ends_with(&format!(
            " search=limit searched_records={searched} search_ms={search_ms}"
        )),
        "{line:?}"
    );
    ledger.close().expect("close the writer");

    // The next open has that record in its first statement: it waits for nothing but its pass, and
    // counts from the open before.
    let clock = SteppingScrubClock::starting_at(start + HOUR_MS);
    let ledger = root.start(&clock, DAILY);
    assert_eq!(clock.waits(), [0], "the pass's own wait");
    assert_eq!(status(&ledger).unchecked_since_unix_ms, Some(start));
    let line = open_line(&ledger);
    assert!(
        line.developer
            .ends_with(" search=found searched_records=1 search_ms=0"),
        "{line:?}"
    );
    ledger.close().expect("close the writer");
}

#[test]
fn scrub_p12_a_pass_that_reads_only_what_was_written_since_is_no_new_time_of_every_record_read() {
    let rows_checked_at = |ledger: &GlobalLedger| {
        integer(
            &newest(ledger, LedgerCode::LedgerCheckProgress),
            "rows_checked_at_unix_ms",
        )
    };
    // Runs a start to its whole-file check, and ends it there.
    let cut_off = |ledger: GlobalLedger, clock: &SteppingScrubClock| {
        clock.hold_whole_file_check(true);
        clock.run_until(HOUR_MS - 1);
        assert!(
            clock.wait_whole_file_check_held(GATE_WAIT),
            "the whole-file check runs"
        );
        let checking = newest(&ledger, LedgerCode::LedgerCheckProgress);
        assert_eq!(word(&checking, "check_phase"), Some("whole_file"));
        assert_eq!(
            checking
                .value("check_tail_only")
                .and_then(serde_json::Value::as_bool),
            Some(true)
        );
        let read_at = rows_checked_at(&ledger);
        ledger.close().expect("the close ends the check");
        read_at
    };
    let root = Root::new();
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let ledger = root.first_start(&clock, EACH_PASS);
    root.furnish();
    let whole_pass = cut_off(ledger, &clock).expect("a pass has read every record");
    assert!((AT_MS..AT_MS + AFTER_OPEN_MS).contains(&whole_pass));

    // A day later the pass goes on after its last record, and the check is cut off again.
    let clock = SteppingScrubClock::starting_at(AT_MS + DAY_MS);
    let ledger = root.start(&clock, EACH_PASS);
    assert_eq!(
        cut_off(ledger, &clock),
        Some(whole_pass),
        "it read only what was written since"
    );

    // Seven days after that every record but the newest is older than the limit: a pass is missing,
    // not the check alone.
    let start = AT_MS + 8 * DAY_MS;
    let clock = SteppingScrubClock::starting_at(start);
    let ledger = root.start(&clock, EACH_PASS);
    run(&ledger, &clock, HOUR_MS - 1);
    let said = recorded(&ledger, LedgerCode::LedgerCheckOverdue);
    let [(_, overdue)] = said.as_slice() else {
        panic!("said once: {said:?}");
    };
    assert_eq!(word(overdue, "check_missing"), Some("rows"));
    assert_eq!(
        integer(overdue, "rows_checked_at_unix_ms"),
        Some(whole_pass)
    );

    // The check has run to its end now, and the next pass reads from the first record: a new time.
    let round = newest(&ledger, LedgerCode::LedgerCheckRoundEnded);
    assert_eq!(integer(&round, "rows_checked_at_unix_ms"), Some(whole_pass));
    assert_eq!(round.value("check_tail_only"), None);
    run(&ledger, &clock, 2 * HOUR_MS - 1);
    let read_at = rows_checked_at(&ledger).expect("a pass has read every record");
    assert!((start + HOUR_MS..start + 2 * HOUR_MS).contains(&read_at));
    ledger.close().expect("close the writer");
}
