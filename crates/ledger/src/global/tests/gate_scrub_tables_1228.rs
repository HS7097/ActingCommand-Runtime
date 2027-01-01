// SPDX-License-Identifier: AGPL-3.0-only

//! The scrub's whole-file check reads the file table by table (since 0.12.200,
//! `contracts/ledger-observer.md` §15), so that a round ends on a busy Runtime too.
//!
//! - t1: a log past its ordinary limit while a table is read, within the check's own, is one info of
//!   that table and no alarm, for longer than an alarm waits; the next table begins only once the log
//!   is copied back, and the round ends. The read budget spans tables; a close wakes its wait.
//! - t2: a log past the check's own limit puts that table off: the others are read all the same, the
//!   pass's end records that it alone is left, and the next pass's end reads it alone and ends the
//!   round. Low physical memory instead ends the pass's check, with a reserve to recover.
//! - t3: a restart goes on with the tables left; one found sound before it is not read again.
//!   A failed budget sample leaves a waiting record, not a claim that the Runtime ended.
//! - t4: a table the log stops at every pass's end, after which the log is not copied back in time,
//!   does not keep the table behind it from its turn: that one did not begin, so it stays before the
//!   stopped one and is read first at the next pass's end, over a restart too. A log stop
//!   remains a log stop under pressure; damage found on the retry is still fatal.
//!
//! Every root is a real formal root on disk, written through the Runtime's writer and its shared
//! connection. The scrub and the background copy of the write-ahead log each run on a stepping clock
//! the test drives, so nothing reads the time or waits for it. `GATE_WAIT` only bounds a broken run.

use crate::global::{
    GlobalLedger, LedgerFailurePlan, LedgerMaintenance, LedgerOpenTiming, LedgerScrubClock,
    LedgerScrubPolicy, LedgerScrubProgressPolicy, LedgerWalPolicy, LedgerWritePolicy,
    Sha256SecretFingerprinter, SteppingScrubClock,
};
use crate::{LedgerCode, LedgerLocation};
use actingcommand_contract::outcome::{Category, Outcome};
use actingcommand_contract::{
    AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventQuery, EventSeverity,
    EventSource, EventType, IdentifierIssuer, LedgerCheckInterruption, LedgerCheckPhase,
    MonitorPayloadDraft, OriginModule, OwnerEpoch, SanitizedEventDraft,
};
use actingcommand_runtime_database::{
    DatabaseCode, DatabaseLocation, MaintenanceLimits, RuntimeDatabase,
};
use actingcommand_runtime_state::RuntimeStateStore;
use rusqlite::{Connection, OpenFlags};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

const GATE_WAIT: Duration = Duration::from_secs(60);
// The State integrity key and the writer's owner id: neutral fixture words.
const STATE_KEY: &[u8] = b"ledger-tables-fixture";
const OWNER: &str = "ledger-tables-fixture";
/// The Unix time of a root's first start.
const AT_MS: u64 = 1_752_147_200_000;
/// A pass an hour, each with a whole-file check at its end while the round before has not ended.
const PASS_INTERVAL_MS: u64 = 3_600_000;
const CHECK_INTERVAL_MS: u64 = 1;
const RECORDS: u64 = 40;
const CHUNK_ROWS: usize = 8;
const ROWS_PER_SECOND: u64 = 4;
/// The scrub's record interval, less than one wait for the log.
const RECORD_MS: u64 = 500;
/// The background copy: a round a second, a limit of 2 MiB reported after three seconds, and 8 MiB
/// while the check reads a table.
const ROUND_MS: u64 = 1_000;
const LIMIT_BYTES: u64 = 2_097_152;
const OVER_LIMIT_MS: u64 = 3_000;
const CHECK_LIMIT_BYTES: u64 = 8_388_608;
const MIB: u64 = 1_048_576;
// Workflow #285 D1: the stepping clock's physical-memory sample and the two watermarks.
const PHYSICAL: u64 = 8_192 * MIB;
const LOW: u64 = 1_024 * MIB;
const RECOVERED: u64 = 1_280 * MIB;
/// The two tables the tests hold the check at, created after every other, in this order.
const FIRST: &str = "fixture_first";
const SECOND: &str = "fixture_second";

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
    .sanitize(&Sha256SecretFingerprinter::new(b"ledger-tables-fixture").expect("salt"))
    .expect("an observational draft")
}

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

    /// A start at `unix_ms`, returned once its own reads have ended and its scrub waits for its first
    /// pass.
    fn start(&self, unix_ms: u64) -> Run<'_> {
        self.start_with_progress(unix_ms, true)
    }

    fn start_with_progress(&self, unix_ms: u64, progress: bool) -> Run<'_> {
        let scrub_clock = SteppingScrubClock::starting_at(unix_ms);
        let copy_clock = SteppingScrubClock::new();
        let wal = LedgerWalPolicy::new(ROUND_MS, LIMIT_BYTES, OVER_LIMIT_MS)
            .and_then(|wal| wal.with_check_limit_bytes(CHECK_LIMIT_BYTES))
            .expect("log policy")
            .with_clock(Arc::clone(&copy_clock) as Arc<dyn LedgerScrubClock>);
        let scrub = LedgerScrubPolicy::new(ROWS_PER_SECOND, CHUNK_ROWS, PASS_INTERVAL_MS)
            .and_then(|scrub| scrub.with_whole_file_check_interval_ms(CHECK_INTERVAL_MS))
            .expect("scrub policy")
            .with_wal_checkpoint(wal)
            .with_clock(Arc::clone(&scrub_clock) as Arc<dyn LedgerScrubClock>);
        let scrub = if progress {
            scrub.with_progress(
                LedgerScrubProgressPolicy::new(RECORD_MS, 7).expect("progress policy"),
            )
        } else {
            scrub
        };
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
        // The reads a start leaves running on threads and connections of their own, which would hold
        // the log against the copy.
        assert!(
            ledger.lab_relations_settled_for_test(GATE_WAIT).is_some(),
            "the build of the Lab relations ends"
        );
        let fill = ledger.run_facts.as_ref().expect("the run index's fill");
        assert!(
            fill.wait_settled(GATE_WAIT),
            "the run index has nothing left to fill"
        );
        assert!(scrub_clock.wait_idle(GATE_WAIT), "the scrub waits");
        Run {
            root: self,
            ledger,
            scrub: scrub_clock,
            copy: copy_clock,
            round: 0,
        }
    }

    /// Changes the root through the writer's own connection, between its commits.
    fn write(&self, sql: &str) {
        self.database
            .connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("the shared connection")
            .execute_batch(sql)
            .expect("write to the fixture");
    }

    /// The frames in the log, on a connection of the test's own that copies nothing.
    fn log_frames(&self) -> i64 {
        let connection = Connection::open_with_flags(
            self.database.database_path(),
            OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .expect("a connection of the test's own");
        connection
            .query_row("SELECT COUNT(*) FROM sqlite_schema", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("the log is open");
        connection
            .query_row("PRAGMA wal_checkpoint(NOOP)", [], |row| row.get(1))
            .expect("the log's state")
    }
}

/// One start of the Runtime's writer over a root, its two clocks and the latest round of its copy.
struct Run<'a> {
    root: &'a Root,
    ledger: GlobalLedger,
    scrub: Arc<SteppingScrubClock>,
    copy: Arc<SteppingScrubClock>,
    round: u64,
}

impl Run<'_> {
    fn append(&self) {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        self.ledger.append(draft(&ids)).expect("a record");
    }

    /// `RECORDS` records, the table [`Self::ballast`] fills and the two tables a check is held at,
    /// each with rows enough for many looks.
    fn furnish(&self) {
        for _ in 0..RECORDS {
            self.append();
        }
        self.root
            .write("CREATE TABLE fixture_ballast (data BLOB NOT NULL)");
        for table in [FIRST, SECOND] {
            self.root.write(&format!(
                "CREATE TABLE {table} (v INTEGER NOT NULL);
                 INSERT INTO {table} (v) WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 5000) SELECT v FROM n;"
            ));
        }
    }

    /// `rounds` more rounds of the copy.
    fn rounds(&mut self, rounds: u64) {
        self.round += rounds;
        self.copy.run_until(self.round * ROUND_MS);
        assert!(self.copy.wait_idle(GATE_WAIT), "round {} ends", self.round);
        assert!(!self.copy.has_ended(), "the copy goes on");
    }

    /// Copies the log whole, commits until a commit has started it again from its beginning, and
    /// lets a round measure it: it is short, and copied back.
    fn copy_back(&mut self) {
        for _ in 0..20 {
            self.rounds(1);
            self.append();
            if self.root.log_frames() < 256 {
                self.rounds(1);
                return;
            }
        }
        panic!("no commit started the log again");
    }

    /// One commit of `mib` MiB and one record after it, in the log.
    fn ballast(&self, mib: u64) {
        self.root.write(&format!(
            "INSERT INTO fixture_ballast (data) VALUES (randomblob({}))",
            mib * MIB
        ));
        self.append();
    }

    /// A cumulative cache-miss sample on this clock only, in the file's actual pages.
    fn misses(&self, mib: u64) {
        let bytes: i64 = self
            .root
            .database
            .read_snapshot_connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("the fixture's reader")
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .expect("page size");
        let bytes = u64::try_from(bytes)
            .ok()
            .filter(|&size| size > 0)
            .expect("positive SQLite page size");
        self.scrub
            .set_whole_file_misses(Some(Ok(mib * MIB / bytes)));
    }

    /// Lets the scrub run until it waits for something due after `limit_ms`.
    fn run_until(&self, limit_ms: u64) {
        self.scrub.run_until(limit_ms);
        assert!(self.scrub.wait_idle(GATE_WAIT), "the scrub waits again");
        assert!(!self.scrub.has_ended(), "the scrub goes on");
        assert!(self.ledger.scrub_finding().is_none(), "nothing found");
    }

    /// Runs the scrub into its first pass's whole-file check and holds it while that reads `table`,
    /// with the snapshot. From there on its clock stands still.
    fn hold_at(&self, table: &str) {
        self.hold_until(table, PASS_INTERVAL_MS - 1);
    }

    /// The same in the check of the latest pass that starts by `limit_ms`.
    fn hold_until(&self, table: &str, limit_ms: u64) {
        self.scrub.hold_whole_file_check_at(Some(table));
        self.scrub.run_until(limit_ms);
        assert!(
            self.scrub.wait_whole_file_check_held(GATE_WAIT),
            "the check reads {table}"
        );
        assert_eq!(self.checked().last().map(String::as_str), Some(table));
        self.scrub.run_until(self.scrub.now());
    }

    /// Lets the check read on, until it waits: for the log, before the next table.
    fn let_go(&self) {
        self.scrub.hold_whole_file_check_at(None);
        assert!(self.scrub.wait_idle(GATE_WAIT), "the check waits");
        assert!(!self.scrub.has_ended(), "the scrub goes on");
        assert!(self.ledger.scrub_finding().is_none(), "nothing found");
    }

    /// Every table this start's checks began to read, in order.
    fn checked(&self) -> Vec<String> {
        self.scrub.checked_tables()
    }

    /// The scrub's records of `code`, in ledger order.
    fn recorded(&self, code: LedgerCode) -> Vec<Outcome> {
        self.ledger
            .query(EventQuery {
                event_type: Some(EventType::LedgerHealthObserved),
                ..EventQuery::default()
            })
            .expect("the health records")
            .iter()
            .filter_map(|record| record.payload().outcome())
            .filter(|outcome| outcome.is(code))
            .cloned()
            .collect()
    }

    /// The records that say that the log is long while a table is read.
    fn long_logs(&self) -> Vec<Outcome> {
        self.recorded(LedgerCode::LedgerCheckProgress)
            .into_iter()
            .filter(|outcome| outcome.value("actual_bytes").is_some())
            .collect()
    }

    /// Pressure does not make a log stop, a restart, or a completed round.
    fn waiting_for(&self, left: &[&str]) {
        let progress = self.recorded(LedgerCode::LedgerCheckProgress);
        let last = progress.last().expect("a durable progress record");
        assert_eq!(word(last, "check_phase"), Some("waiting"));
        assert_eq!(tables_left(last), left);
        assert!(last.value("interrupted_by").is_none());
        let status = self.ledger.check_status().expect("the scrub's status");
        assert_eq!(status.phase, LedgerCheckPhase::Waiting);
        assert!(status.interrupted.is_none());
        assert!(status.checked_at_unix_ms.is_none());
        assert!(
            self.recorded(LedgerCode::LedgerWholeFileCheckStopped)
                .is_empty()
        );
        assert!(self.recorded(LedgerCode::LedgerCheckRoundEnded).is_empty());
    }
}

fn integer(outcome: &Outcome, key: &str) -> Option<u64> {
    outcome.value(key).and_then(serde_json::Value::as_u64)
}

fn word<'a>(outcome: &'a Outcome, key: &str) -> Option<&'a str> {
    outcome.value(key).and_then(serde_json::Value::as_str)
}

fn tables_left(outcome: &Outcome) -> Vec<&str> {
    outcome
        .value("check_tables_left")
        .and_then(serde_json::Value::as_array)
        .map(|tables| {
            tables
                .iter()
                .filter_map(serde_json::Value::as_str)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether the last tables read are the two of the tests, each once, in their order.
fn ends_with_both(checked: &[String]) -> bool {
    checked.ends_with(&[FIRST.to_owned(), SECOND.to_owned()])
        && checked.iter().filter(|table| *table == FIRST).count() == 1
}

#[test]
fn scrub_t1_a_log_long_while_a_table_is_read_is_one_info_and_the_next_table_waits_for_it() {
    let root = Root::new();
    let mut run = root.start(AT_MS);
    run.furnish();
    run.copy_back();
    run.hold_at(FIRST);
    run.ledger.take_storage_reports();

    // Past the ordinary limit, within the check's, for longer than an alarm waits.
    run.ballast(4);
    run.rounds(2 * OVER_LIMIT_MS / ROUND_MS);
    assert!(
        run.recorded(LedgerCode::LedgerWalOverLimit).is_empty(),
        "the check holds the log: no alarm"
    );

    run.let_go();
    let said = run.long_logs();
    let [long] = said.as_slice() else {
        panic!("one record for the table, whatever its looks: {said:?}");
    };
    assert_eq!(long.category(), Category::Info);
    assert_eq!(tables_left(long), [FIRST, SECOND], "of the first of them");
    assert_eq!(word(long, "check_phase"), Some("whole_file"));
    assert_eq!(integer(long, "limit_bytes"), Some(LIMIT_BYTES));
    assert!(integer(long, "actual_bytes").is_some_and(|bytes| bytes >= 4 * MIB));
    let lines = run.ledger.take_storage_reports();
    let begins = |text: &str| {
        lines
            .iter()
            .filter(|line| line.developer.starts_with(text))
            .count()
    };
    assert_eq!(
        (
            begins("at=log table=fixture_first wal_bytes="),
            begins("at=table table=fixture_first elapsed_ms="),
            lines.len()
        ),
        (1, 1, 2),
        "a line for the log and one for the table: {lines:?}"
    );
    assert_eq!(
        run.checked().last().map(String::as_str),
        Some(FIRST),
        "the next table waits for the log"
    );

    run.copy_back();
    run.run_until(PASS_INTERVAL_MS - 1);
    assert!(ends_with_both(&run.checked()), "{:?}", run.checked());
    assert_eq!(run.recorded(LedgerCode::LedgerCheckRoundEnded).len(), 1);
    assert_eq!(run.long_logs().len(), 1, "said once");
    for never in [
        LedgerCode::LedgerWalOverLimit,
        LedgerCode::LedgerWholeFileCheckStopped,
    ] {
        assert!(run.recorded(never).is_empty(), "{never}");
    }
    run.ledger.close().expect("close the writer");

    // D1: 8 MiB less the 4 MiB burst at 32 MiB/s takes 125 ms, in short waits.
    // No other time passes between the tables. Another 2 MiB must wait too.
    let root = Root::new();
    let mut run = root.start(AT_MS);
    run.furnish();
    run.copy_back();
    run.hold_at(FIRST);
    let began = run.scrub.now();
    let before = run.scrub.waits().len();
    run.misses(8);
    run.let_go();
    run.hold_until(SECOND, began + RECORD_MS);
    assert_eq!(run.scrub.now() - began, 125);
    let mut at = began;
    for &due in &run.scrub.waits()[before..] {
        assert!((1..=50).contains(&(due - at)), "wait {at}..{due}");
        at = due;
    }
    assert_eq!(at, began + 125);
    run.misses(10);
    run.let_go();
    let due = *run.scrub.waits().last().expect("the second table waits");
    assert!(
        (1..=50).contains(&(due - at)),
        "no fresh burst at a table boundary"
    );
    assert!(run.recorded(LedgerCode::LedgerCheckRoundEnded).is_empty());
    run.append();
    run.ledger.close().expect("close wakes the budget wait");
    assert!(run.scrub.has_ended());
    assert_eq!(run.scrub.now(), at, "no clock advance was needed");
}

#[test]
fn scrub_t2_a_table_the_log_stops_is_put_off_and_alone_left_for_the_next_passs_end() {
    let root = Root::new();
    let mut run = root.start(AT_MS);
    run.furnish();
    run.copy_back();
    run.hold_at(FIRST);
    run.ballast(12);
    run.rounds(1);

    run.let_go();
    let stops = run.recorded(LedgerCode::LedgerWholeFileCheckStopped);
    let [stopped] = stops.as_slice() else {
        panic!("one record for the table: {stops:?}");
    };
    assert_eq!(stopped.category(), Category::Info);
    assert_eq!(integer(stopped, "limit_bytes"), Some(CHECK_LIMIT_BYTES));
    assert!(integer(stopped, "actual_bytes").is_some_and(|bytes| bytes >= 12 * MIB));
    assert_eq!(word(stopped, "interrupted_by"), Some("log_over_limit"));
    assert_eq!(
        (word(stopped, "check_phase"), tables_left(stopped)),
        (Some("whole_file"), vec![SECOND, FIRST]),
        "it goes on with the other, and the table comes last"
    );

    // The other table is read; the pass's end records which one is left.
    run.copy_back();
    run.run_until(PASS_INTERVAL_MS - 1);
    let first_pass = run.checked();
    assert!(ends_with_both(&first_pass), "{first_pass:?}");
    let progress = run.recorded(LedgerCode::LedgerCheckProgress);
    let left = progress.last().expect("the pass's end is recorded");
    assert_eq!(
        (word(left, "check_phase"), tables_left(left)),
        (Some("waiting"), vec![FIRST])
    );
    assert!(
        run.recorded(LedgerCode::LedgerCheckRoundEnded).is_empty(),
        "no round has ended"
    );
    let status = run.ledger.check_status().expect("the scrub's status");
    assert_eq!(status.phase, LedgerCheckPhase::Waiting);

    // The next pass's end reads that one alone, and the round ends.
    run.run_until(2 * PASS_INTERVAL_MS - 1);
    assert_eq!(run.checked()[first_pass.len()..], [FIRST.to_owned()]);
    let rounds = run.recorded(LedgerCode::LedgerCheckRoundEnded);
    let [round] = rounds.as_slice() else {
        panic!("one round: {rounds:?}");
    };
    assert_eq!(round.value("check_tables_left"), None, "none is left");
    run.ledger.close().expect("close the writer");

    // A sample at the low watermark during a budget wait ends this check without
    // holding its snapshot or treating the current table as complete.
    let root = Root::new();
    let mut run = root.start(AT_MS);
    run.furnish();
    run.copy_back();
    run.hold_at(FIRST);
    let checked = run.checked();
    run.misses(8);
    run.let_go();
    run.scrub.set_whole_file_memory(Ok((PHYSICAL, LOW)));
    run.run_until(PASS_INTERVAL_MS - 1);
    assert_eq!(run.checked(), checked, "no second table or immediate retry");
    run.waiting_for(&[FIRST, SECOND]);
    let said = run.recorded(LedgerCode::LedgerCheckMemoryLow);
    let [low] = said.as_slice() else {
        panic!("one pressure warning: {said:?}");
    };
    assert_eq!(low.category(), Category::Warning);
    assert_eq!(
        word(low, "operation"),
        Some(LedgerLocation::LedgerScrub.as_str())
    );
    assert_eq!(integer(low, "actual_bytes"), Some(LOW));
    assert_eq!(integer(low, "limit_bytes"), Some(LOW));
    assert!(integer(low, "elapsed_ms").is_some_and(|ms| (1..=50).contains(&ms)));
    assert_eq!(tables_left(low), [FIRST, SECOND]);
    assert!(
        run.ledger
            .take_storage_reports()
            .iter()
            .any(|report| { report.outcome == *low && report.developer.contains(FIRST) })
    );

    // The copy can finish now. Between the two watermarks even the next pass's
    // check must wait, before starting a statement. At the upper one it goes on.
    run.ballast(1);
    run.copy_back();
    run.scrub
        .set_whole_file_memory(Ok((PHYSICAL, RECOVERED - 1)));
    run.run_until(2 * PASS_INTERVAL_MS - 1);
    assert_eq!(run.checked(), checked);
    run.waiting_for(&[FIRST, SECOND]);
    let warnings = run.recorded(LedgerCode::LedgerCheckMemoryLow);
    let [_, still_low] = warnings.as_slice() else {
        panic!("one warning for each deferred pass: {warnings:?}");
    };
    assert_eq!(integer(still_low, "actual_bytes"), Some(RECOVERED - 1));
    assert_eq!(integer(still_low, "limit_bytes"), Some(RECOVERED));
    run.scrub.set_whole_file_memory(Ok((PHYSICAL, RECOVERED)));
    run.copy_back();
    run.run_until(3 * PASS_INTERVAL_MS - 1);
    assert_eq!(run.checked()[checked.len()..], [FIRST, SECOND]);
    assert_eq!(run.recorded(LedgerCode::LedgerCheckRoundEnded).len(), 1);
    run.ledger.close().expect("close the writer");
}

#[test]
fn scrub_t3_a_restart_goes_on_with_the_tables_left_and_reads_no_table_twice() {
    let root = Root::new();
    let mut run = root.start(AT_MS);
    run.furnish();
    run.copy_back();
    // The first table is found sound; the wait for the log before the second outlasts the record
    // interval, so what is left then is recorded.
    run.hold_at(FIRST);
    run.ballast(1);
    run.rounds(1);
    run.let_go();
    run.copy_back();
    run.hold_at(SECOND);
    let progress = run.recorded(LedgerCode::LedgerCheckProgress);
    let left = progress.last().expect("a record of the check");
    assert_eq!(
        (word(left, "check_phase"), tables_left(left)),
        (Some("whole_file"), vec![SECOND])
    );
    run.ledger.close().expect("the close ends the check");

    let mut run = root.start(AT_MS + PASS_INTERVAL_MS);
    let opened = run.ledger.check_status().expect("the scrub's status");
    assert_eq!(
        opened.interrupted.map(|last| last.by),
        Some(LedgerCheckInterruption::RuntimeEnded)
    );
    run.copy_back();
    run.run_until(PASS_INTERVAL_MS - 1);
    assert_eq!(run.checked(), [SECOND], "the only one that was left");
    assert_eq!(run.recorded(LedgerCode::LedgerCheckRoundEnded).len(), 1);
    run.ledger.close().expect("close the writer");

    // A failed sample is reported even without progress capture. With capture the
    // warning is separate from the old reader's waiting record, which survives a restart.
    for progress in [false, true] {
        let root = Root::new();
        let mut run = root.start_with_progress(AT_MS, progress);
        run.furnish();
        if progress {
            // Enough ordinary rows to spend the burst on a fresh read connection.
            root.write(
                "INSERT INTO fixture_second (v) WITH RECURSIVE n(i) AS
                 (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 4096)
                 SELECT zeroblob(1536) FROM n;",
            );
        }
        run.copy_back();
        run.hold_at(SECOND);
        if progress {
            run.scrub.set_whole_file_misses(Some(Err(5)));
        } else {
            run.scrub.set_whole_file_memory(Err(5));
        }
        run.let_go();
        run.run_until(PASS_INTERVAL_MS - 1);
        let code = LedgerCode::LedgerCheckBudgetUnavailable;
        let reports = run.ledger.take_storage_reports();
        let mut failures = reports.iter().filter(|report| report.outcome.is(code));
        let failure = failures.next().expect("budget unavailable");
        assert!(failures.next().is_none(), "no immediate rescan");
        assert_eq!(failure.outcome.category(), Category::Warning);
        assert_eq!(
            word(&failure.outcome, "operation"),
            Some(LedgerLocation::LedgerScrub.as_str())
        );
        assert_eq!(tables_left(&failure.outcome), [SECOND]);
        assert!(integer(&failure.outcome, "elapsed_ms").is_some());
        assert!(failure.outcome.value("actual_bytes").is_none());
        assert!(failure.outcome.value("limit_bytes").is_none());
        assert!(failure.developer.contains(SECOND));
        let source = if progress {
            "sqlite3_db_status64(CACHE_MISS)"
        } else {
            "GlobalMemoryStatusEx"
        };
        assert!(failure.developer.contains(source), "{failure:?}");
        assert!(failure.developer.contains("os_error=5"), "{failure:?}");
        assert!(run.recorded(LedgerCode::LedgerCheckMemoryLow).is_empty());
        if !progress {
            assert!(run.recorded(code).is_empty());
            assert!(run.ledger.check_status().is_none());
            // The first warning was taken. The second falls after the host's last
            // poll and has no health record: only close_reporting can deliver it.
            run.scrub.set_whole_file_memory(Ok((PHYSICAL, LOW)));
            run.copy_back();
            run.run_until(2 * PASS_INTERVAL_MS - 1);
            let (closed, pending) = run.ledger.close_reporting();
            closed.expect("close without progress capture");
            let [last] = pending.as_slice() else {
                panic!("only the unread warning reaches the close: {pending:?}");
            };
            assert!(last.outcome.is(LedgerCode::LedgerCheckMemoryLow));
            assert_eq!(integer(&last.outcome, "actual_bytes"), Some(LOW));
            assert_eq!(tables_left(&last.outcome), [SECOND]);
            assert!(last.developer.contains(SECOND));
            continue;
        }
        assert_eq!(
            run.recorded(code).as_slice(),
            std::slice::from_ref(&failure.outcome)
        );
        run.waiting_for(&[SECOND]);
        run.ledger.close().expect("close after a deferred check");

        let mut run = root.start(AT_MS + PASS_INTERVAL_MS);
        assert!(
            run.ledger
                .check_status()
                .expect("restored progress")
                .interrupted
                .is_none()
        );
        run.scrub.set_whole_file_misses(None);
        run.copy_back();
        run.run_until(PASS_INTERVAL_MS - 1);
        assert_eq!(run.checked(), [SECOND]);
        let rounds = run.recorded(LedgerCode::LedgerCheckRoundEnded);
        let [completed] = rounds.as_slice() else {
            panic!("one finished round: {rounds:?}");
        };
        assert!(
            integer(completed, "elapsed_ms").is_some_and(|ms| ms > 0),
            "real cache misses were paced"
        );
        run.ledger.close().expect("close the writer");
    }
}

#[test]
fn scrub_t4_a_table_the_log_stops_at_every_pass_does_not_keep_the_next_one_from_its_turn() {
    for restart in [false, true] {
        let root = Root::new();
        let mut run = root.start(AT_MS);
        run.furnish();
        run.copy_back();
        run.hold_at(FIRST);
        run.ballast(12);
        run.rounds(1);
        run.let_go();

        // No round of the copy follows, so the wait for the log before the other table runs out.
        run.run_until(PASS_INTERVAL_MS - 1);
        assert_eq!(
            run.checked().last().map(String::as_str),
            Some(FIRST),
            "the other table did not begin"
        );
        let stops = run.recorded(LedgerCode::LedgerWholeFileCheckStopped);
        let [stopped, waited] = stops.as_slice() else {
            panic!("one record for the table and one for the wait: {stops:?}");
        };
        assert_eq!(integer(stopped, "limit_bytes"), Some(CHECK_LIMIT_BYTES));
        assert_eq!(tables_left(stopped), [SECOND, FIRST]);
        assert_eq!(integer(waited, "limit_bytes"), Some(LIMIT_BYTES));
        assert_eq!(integer(waited, "elapsed_ms"), Some(OVER_LIMIT_MS));
        assert_eq!(
            (word(waited, "check_phase"), tables_left(waited)),
            (Some("waiting"), vec![SECOND, FIRST]),
            "the one that did not begin stays before the one the log stopped"
        );
        let line =
            format!(" elapsed_ms={OVER_LIMIT_MS} table={SECOND} tables_left={SECOND},{FIRST}");
        assert!(
            run.ledger
                .take_storage_reports()
                .iter()
                .any(|report| report.developer.ends_with(&line)),
            "the line names the table that was waited for"
        );

        // The log stops the same table at the next pass's end too; the other one was read before it.
        let (read, limit_ms) = if restart {
            run.ledger.close().expect("close the writer");
            run = root.start(AT_MS + PASS_INTERVAL_MS);
            (0, PASS_INTERVAL_MS - 1)
        } else {
            (run.checked().len(), 2 * PASS_INTERVAL_MS - 1)
        };
        run.copy_back();
        run.hold_until(FIRST, limit_ms);
        assert_eq!(run.checked()[read..], [SECOND.to_owned(), FIRST.to_owned()]);
        run.ballast(12);
        run.rounds(1);
        run.let_go();
        let stops = run.recorded(LedgerCode::LedgerWholeFileCheckStopped);
        let [_, _, again] = stops.as_slice() else {
            panic!("one more record for the table: {stops:?}");
        };
        assert_eq!(integer(again, "limit_bytes"), Some(CHECK_LIMIT_BYTES));
        assert_eq!(
            (word(again, "check_phase"), tables_left(again)),
            (Some("waiting"), vec![FIRST]),
            "the other one is found sound"
        );
        assert!(
            run.recorded(LedgerCode::LedgerCheckRoundEnded).is_empty(),
            "no round has ended"
        );
        run.ledger.close().expect("close the writer");
    }

    // As in wal_t7, a NULL in a NOT NULL column is visible to read-only quick_check.
    // Put it at the end of the last table. A confirmed WAL stop takes precedence over
    // a simultaneous low sample; neither may stand in for the next read's finding.
    let root = Root::new();
    let mut run = root.start(AT_MS);
    run.furnish();
    root.write(
        "ALTER TABLE fixture_second ADD COLUMN required INTEGER;
         UPDATE fixture_second SET required = CASE WHEN v < 5000 THEN 1 ELSE NULL END;
         PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET sql = 'CREATE TABLE fixture_second (v INTEGER NOT NULL, required INTEGER NOT NULL)'
             WHERE type = 'table' AND name = 'fixture_second';
         PRAGMA writable_schema = OFF;",
    );
    run.copy_back();
    run.hold_at(SECOND);
    let read = run.checked().len();
    run.ballast(12);
    run.rounds(1);
    run.scrub.set_whole_file_memory(Ok((PHYSICAL, LOW)));
    run.let_go();
    let stops = run.recorded(LedgerCode::LedgerWholeFileCheckStopped);
    let [stopped] = stops.as_slice() else {
        panic!("one WAL stop: {stops:?}");
    };
    assert_eq!(word(stopped, "interrupted_by"), Some("log_over_limit"));
    assert_eq!(tables_left(stopped), [SECOND]);
    assert!(run.recorded(LedgerCode::LedgerCheckMemoryLow).is_empty());
    run.scrub.set_whole_file_memory(Ok((PHYSICAL, RECOVERED)));
    run.copy_back();
    run.scrub.run_until(2 * PASS_INTERVAL_MS - 1);
    assert!(run.scrub.wait_idle(GATE_WAIT));
    assert!(run.scrub.has_ended());
    assert_eq!(run.checked()[read..], [SECOND]);
    let finding = run.ledger.scrub_finding().expect("the real table error");
    assert!(finding.is_fatal());
    assert_eq!(finding.code(), DatabaseCode::StateDatabaseCorrupt.as_str());
    assert_eq!(finding.operation(), LedgerLocation::LedgerScrub.as_str());
    assert_eq!(finding.detail(), Some("table=fixture_second; phase=scrub"));
    assert_eq!(
        run.ledger.scrub_finding(),
        Some(finding),
        "a poll does not consume it"
    );
    assert!(run.recorded(LedgerCode::LedgerCheckRoundEnded).is_empty());
    run.ledger.close().expect("close after the finding");
}
