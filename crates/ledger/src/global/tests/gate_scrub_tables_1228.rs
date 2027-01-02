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
//! - t5 (since 0.12.205): with an estimate before each table, one the log would not outlast is not
//!   begun, which is said with what was estimated, and as a warning once it happened as often as the
//!   policy names; the others are read, and that one is, alone, once the log is quiet. Without an
//!   estimate, the default, it is begun in the first pass's check.
//! - t6: a table put off three times in a row, over a restart, is one warning, said again after three
//!   more and not in between; found sound, it is counted anew.
//! - t7: each limit of a table's check is in effect: the pace and the burst, and the line at which low
//!   memory makes it yield, by its share and within its bounds, and the one at which it goes on.
//! - t8: an estimate whose statement fails is one warning for each table in a round and no finding: the
//!   tables are begun as without one, the round ends, and damage is still found by the table's own check.
//! - t9: a table not begun for its estimate three times in a row, over a restart, is begun in its next
//!   turn whatever is estimated; ended by the log it is counted anew, and found sound it is no more.
//!
//! Every root is a real formal root on disk, written through the Runtime's writer and its shared
//! connection. The scrub and the background copy of the write-ahead log each run on a stepping clock
//! the test drives, so nothing reads the time or waits for it. `GATE_WAIT` only bounds a broken run.

use crate::global::{
    GlobalLedger, LedgerFailurePlan, LedgerMaintenance, LedgerOpenTiming, LedgerScrubClock,
    LedgerScrubPolicy, LedgerScrubProgressPolicy, LedgerTableCheckLimits, LedgerWalPolicy,
    LedgerWritePolicy, Sha256SecretFingerprinter, SteppingScrubClock,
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
/// A table of about 8 MiB, many times as long as any other of the fixture, created before the two.
const WIDE: &str = "fixture_wide";
/// How much a second a table's check reads by the estimate of t5: about a minute for that one.
const ESTIMATED_PACE: u64 = 262_144;

/// What a start sets beside the fixture's own paces; nothing of it, and the policy's own defaults
/// stand.
#[derive(Clone, Copy, Default)]
struct Set {
    without_progress: bool,
    limits: Option<LedgerTableCheckLimits>,
    growth_window_ms: u64,
    deferrals_warn: Option<u64>,
}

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
        self.start_set(unix_ms, Set::default())
    }

    fn start_set(&self, unix_ms: u64, set: Set) -> Run<'_> {
        let scrub_clock = SteppingScrubClock::starting_at(unix_ms);
        let copy_clock = SteppingScrubClock::new();
        let mut wal = LedgerWalPolicy::new(ROUND_MS, LIMIT_BYTES, OVER_LIMIT_MS)
            .and_then(|wal| wal.with_check_limit_bytes(CHECK_LIMIT_BYTES))
            .expect("log policy")
            .with_clock(Arc::clone(&copy_clock) as Arc<dyn LedgerScrubClock>);
        if set.growth_window_ms > 0 {
            wal = wal.with_growth_window_ms(set.growth_window_ms);
        }
        let mut scrub = LedgerScrubPolicy::new(ROWS_PER_SECOND, CHUNK_ROWS, PASS_INTERVAL_MS)
            .and_then(|scrub| scrub.with_whole_file_check_interval_ms(CHECK_INTERVAL_MS))
            .expect("scrub policy")
            .with_wal_checkpoint(wal)
            .with_clock(Arc::clone(&scrub_clock) as Arc<dyn LedgerScrubClock>);
        if !set.without_progress {
            scrub = scrub.with_progress(
                LedgerScrubProgressPolicy::new(RECORD_MS, 7).expect("progress policy"),
            );
        }
        if let Some(limits) = set.limits {
            scrub = scrub.with_table_check_limits(limits).expect("limits");
        }
        if let Some(times) = set.deferrals_warn {
            scrub = scrub.with_deferrals_warn(times).expect("a count");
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

    /// The table [`WIDE`], four rows to a page.
    fn widen(&self) {
        self.root.write(&format!(
            "CREATE TABLE {WIDE} (data BLOB NOT NULL);
             INSERT INTO {WIDE} (data) WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 8000) SELECT randomblob(1000) FROM n;"
        ));
    }

    /// Commits `mib` MiB to the log and leaves no table longer for it.
    fn churn(&self, mib: u64) {
        self.ballast(mib);
        self.root.write("DELETE FROM fixture_ballast");
    }

    /// Commits 4 MiB within a few rounds and copies them back. The copy's clock stands still from then
    /// on, so that stays what is known of the log's growth.
    fn grow(&mut self) {
        self.copy_back();
        self.churn(4);
        self.copy_back();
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

/// The counts under `key`, one for each of `check_tables_left`, in their order.
fn table_counts(outcome: &Outcome, key: &str) -> Option<Vec<u64>> {
    outcome
        .value(key)
        .and_then(serde_json::Value::as_array)
        .map(|times| times.iter().filter_map(serde_json::Value::as_u64).collect())
}

/// How often in a row each of them was put off.
fn deferrals(outcome: &Outcome) -> Option<Vec<u64>> {
    table_counts(outcome, "check_deferrals")
}

/// How often in a row its estimate kept each of them from being begun, since it last was.
fn not_begun(outcome: &Outcome) -> Option<Vec<u64>> {
    table_counts(outcome, "check_not_begun")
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
        let mut run = root.start_set(
            AT_MS,
            Set {
                without_progress: !progress,
                ..Set::default()
            },
        );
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
        assert_eq!(deferrals(stopped), Some(vec![0, 1]));
        assert_eq!(deferrals(waited), Some(vec![1, 1]), "its turn was put off");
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
        assert_eq!(
            deferrals(again),
            Some(vec![2]),
            "counted on over the restart"
        );
        assert!(
            run.recorded(LedgerCode::LedgerCheckTableDeferred)
                .is_empty()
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

#[test]
fn scrub_t5_a_table_the_log_would_not_outlast_is_not_begun_until_it_would() {
    let estimated = Set {
        limits: Some(LedgerTableCheckLimits {
            bytes_per_second: ESTIMATED_PACE,
            ..LedgerTableCheckLimits::default()
        }),
        growth_window_ms: 60 * ROUND_MS,
        deferrals_warn: Some(2),
        ..Set::default()
    };
    let root = Root::new();
    let mut run = root.start_set(AT_MS, estimated);
    run.widen();
    run.furnish();
    run.copy_back();
    run.churn(4);
    run.copy_back();
    let seconds = run.round;
    run.ledger.take_storage_reports();

    // The others are read, and the pass is over without a round.
    run.run_until(PASS_INTERVAL_MS - 1);
    let checked = run.checked();
    assert!(ends_with_both(&checked), "{checked:?}");
    assert!(!checked.iter().any(|table| table == WIDE), "{checked:?}");
    run.waiting_for(&[WIDE]);
    let said = run.recorded(LedgerCode::LedgerCheckTableNotBegun);
    let [skipped] = said.as_slice() else {
        panic!("one record for the table: {said:?}");
    };
    assert_eq!(skipped.category(), Category::Info);
    assert_eq!(word(skipped, "check_table"), Some(WIDE));
    assert_eq!(
        tables_left(skipped),
        ["fixture_ballast", FIRST, SECOND, WIDE],
        "the others have their turn before it"
    );
    assert_eq!(deferrals(skipped), Some(vec![0, 0, 0, 1]));

    // What was estimated: 8 MiB of rows, gone through twice, at that pace, and the log's growth.
    let number =
        |key: &str| integer(skipped, key).unwrap_or_else(|| panic!("no {key}: {skipped:?}"));
    let (read_bytes, read_ms) = (number("check_read_bytes"), number("check_read_ms"));
    assert!(
        (12 * MIB..=20 * MIB).contains(&read_bytes),
        "{read_bytes} bytes"
    );
    assert_eq!(read_ms, (read_bytes * 1_000).div_ceil(ESTIMATED_PACE));
    let per_second = number("wal_bytes_per_second");
    assert!(
        (4 * MIB / seconds..8 * MIB / seconds).contains(&per_second),
        "4 MiB and a few records in {seconds} s, none counted twice: {per_second}"
    );
    let expected = number("expected_bytes");
    assert_eq!(number("limit_bytes"), CHECK_LIMIT_BYTES);
    assert!(expected > CHECK_LIMIT_BYTES);
    assert!(expected >= number("actual_bytes") + per_second * read_ms / 1_000);
    let lines = run.ledger.take_storage_reports();
    assert!(
        lines.iter().any(|line| line.outcome == *skipped
            && line.developer.starts_with("table=fixture_wide read_bytes=")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|line| line
            .developer
            .starts_with("at=estimate table=fixture_first read_bytes=")),
        "a table that is begun says its estimate too: {lines:?}"
    );
    assert!(
        run.recorded(LedgerCode::LedgerCheckTableDeferred)
            .is_empty()
    );

    // At the next pass's end nothing has changed: not begun again, which is now a warning.
    run.run_until(2 * PASS_INTERVAL_MS - 1);
    assert_eq!(run.checked(), checked, "no table was begun");
    let said = run.recorded(LedgerCode::LedgerCheckTableNotBegun);
    let again = said.last().expect("the second time");
    assert_eq!(said.len(), 2);
    assert_eq!(
        (word(again, "check_phase"), tables_left(again)),
        (Some("waiting"), vec![WIDE])
    );
    assert_eq!(deferrals(again), Some(vec![2]));
    let warned = run.recorded(LedgerCode::LedgerCheckTableDeferred);
    let [warning] = warned.as_slice() else {
        panic!("one warning: {warned:?}");
    };
    assert_eq!(warning.category(), Category::Warning);
    assert_eq!(word(warning, "check_table"), Some(WIDE));
    assert_eq!(
        (integer(warning, "count"), integer(warning, "limit_count")),
        (Some(2), Some(2))
    );
    assert_eq!(tables_left(warning), [WIDE]);
    let [cause] = warning.causes() else {
        panic!("what put it off: {warning:?}");
    };
    assert_eq!(cause.outcome(), again);

    // The log is quiet for the window: the table is read, alone, and the round ends.
    run.rounds(61);
    run.run_until(3 * PASS_INTERVAL_MS - 1);
    assert_eq!(run.checked()[checked.len()..], [WIDE.to_owned()]);
    let rounds = run.recorded(LedgerCode::LedgerCheckRoundEnded);
    let [round] = rounds.as_slice() else {
        panic!("one round: {rounds:?}");
    };
    assert_eq!(deferrals(round), None);
    assert_eq!(run.recorded(LedgerCode::LedgerCheckTableDeferred).len(), 1);
    let lines = run.ledger.take_storage_reports();
    assert!(
        lines.iter().any(|line| line
            .developer
            .starts_with("at=estimate table=fixture_wide read_bytes=")
            && !line.developer.contains(" not_begun=")),
        "for its estimate, not for the turns it has waited: {lines:?}"
    );
    run.ledger.close().expect("close the writer");

    // Without an estimate the same table is begun in its turn, whatever the log does.
    let root = Root::new();
    let mut run = root.start(AT_MS);
    run.widen();
    run.furnish();
    run.copy_back();
    run.churn(4);
    run.copy_back();
    run.run_until(PASS_INTERVAL_MS - 1);
    let checked = run.checked();
    assert!(checked.iter().any(|table| table == WIDE), "{checked:?}");
    assert!(ends_with_both(&checked), "{checked:?}");
    assert_eq!(run.recorded(LedgerCode::LedgerCheckRoundEnded).len(), 1);
    assert!(
        run.recorded(LedgerCode::LedgerCheckTableNotBegun)
            .is_empty()
    );
    let lines = run.ledger.take_storage_reports();
    assert!(
        !lines
            .iter()
            .any(|line| line.developer.starts_with("at=estimate")),
        "{lines:?}"
    );
    run.ledger.close().expect("close the writer");
}

#[test]
fn scrub_t6_a_table_put_off_three_times_in_a_row_is_a_warning_and_again_after_three_more() {
    const SCHEMA: &str = "sqlite_schema";
    // The first table left and how often it was put off, as the scrub's latest record has it.
    let first_left = |run: &Run<'_>| {
        let progress = run.recorded(LedgerCode::LedgerCheckProgress);
        let last = progress.last().expect("a record of the scrub");
        (
            tables_left(last).first().map(ToString::to_string),
            deferrals(last).and_then(|times| times.first().copied()),
        )
    };
    let counts = |run: &Run<'_>| -> Vec<Option<u64>> {
        run.recorded(LedgerCode::LedgerCheckTableDeferred)
            .iter()
            .map(|warning| integer(warning, "count"))
            .collect()
    };
    let root = Root::new();
    let mut run = root.start(AT_MS);
    run.furnish();
    run.copy_back();
    run.scrub.set_whole_file_memory(Ok((PHYSICAL, LOW)));
    run.run_until(2 * PASS_INTERVAL_MS - 1);
    assert_eq!(run.recorded(LedgerCode::LedgerCheckMemoryLow).len(), 2);
    assert_eq!(first_left(&run), (Some(SCHEMA.to_owned()), Some(2)));
    assert!(counts(&run).is_empty(), "twice is no warning");
    run.ledger.close().expect("close the writer");

    // The next open counts on: its first deferral is the third.
    let mut run = root.start(AT_MS + 2 * PASS_INTERVAL_MS);
    run.copy_back();
    run.scrub.set_whole_file_memory(Ok((PHYSICAL, LOW)));
    run.ledger.take_storage_reports();
    run.run_until(PASS_INTERVAL_MS - 1);
    let said = run.recorded(LedgerCode::LedgerCheckTableDeferred);
    let [warning] = said.as_slice() else {
        panic!("one warning: {said:?}");
    };
    assert_eq!(warning.category(), Category::Warning);
    assert_eq!(
        word(warning, "operation"),
        Some(LedgerLocation::LedgerScrub.as_str())
    );
    assert_eq!(word(warning, "check_table"), Some(SCHEMA));
    assert_eq!(
        (integer(warning, "count"), integer(warning, "limit_count")),
        (Some(3), Some(3)),
        "the default"
    );
    assert!(tables_left(warning).contains(&FIRST));
    let [cause] = warning.causes() else {
        panic!("what put it off: {warning:?}");
    };
    assert!(cause.outcome().is(LedgerCode::LedgerCheckMemoryLow));
    assert_eq!(integer(cause.outcome(), "actual_bytes"), Some(LOW));
    let lines = run.ledger.take_storage_reports();
    assert!(
        lines.iter().any(|line| line.outcome == *warning
            && line.developer.starts_with(
                "table=sqlite_schema deferrals=3 warn_after=3 cause=ledger_check_memory_low "
            )),
        "{lines:?}"
    );

    // Not at the fourth and the fifth; at the sixth again.
    run.run_until(3 * PASS_INTERVAL_MS - 1);
    assert_eq!(counts(&run), [Some(3)]);
    run.run_until(4 * PASS_INTERVAL_MS - 1);
    assert_eq!(counts(&run), [Some(3), Some(6)]);

    // Found sound, it is counted from the beginning.
    run.scrub.set_whole_file_memory(Ok((PHYSICAL, RECOVERED)));
    run.run_until(5 * PASS_INTERVAL_MS - 1);
    assert_eq!(run.recorded(LedgerCode::LedgerCheckRoundEnded).len(), 1);
    run.scrub.set_whole_file_memory(Ok((PHYSICAL, LOW)));
    run.run_until(7 * PASS_INTERVAL_MS - 1);
    assert_eq!(first_left(&run), (Some(SCHEMA.to_owned()), Some(2)));
    assert_eq!(counts(&run), [Some(3), Some(6)]);
    run.ledger.close().expect("close the writer");
}

#[test]
fn scrub_t7_each_limit_of_a_tables_check_is_in_effect_and_the_defaults_are_the_fixed_ones() {
    let fixed = LedgerTableCheckLimits {
        bytes_per_second: 32 * MIB,
        burst_bytes: 4 * MIB,
        memory_yield_milli: 125,
        memory_yield_min_bytes: 512 * MIB,
        memory_yield_max_bytes: 8_192 * MIB,
        memory_resume_milli: 1_250,
    };
    assert_eq!(
        LedgerTableCheckLimits::default(),
        fixed,
        "until 0.12.205 in the code"
    );

    // t1's 8 MiB, here less a burst of 2 MiB at 16 MiB/s: 375 ms in place of its 125.
    let root = Root::new();
    let mut run = root.start_set(
        AT_MS,
        Set {
            limits: Some(LedgerTableCheckLimits {
                bytes_per_second: 16 * MIB,
                burst_bytes: 2 * MIB,
                ..fixed
            }),
            ..Set::default()
        },
    );
    run.furnish();
    run.copy_back();
    run.hold_at(FIRST);
    let began = run.scrub.now();
    run.misses(8);
    run.let_go();
    run.hold_until(SECOND, began + RECORD_MS);
    assert_eq!(run.scrub.now() - began, 375);
    run.ledger.close().expect("the close ends the check");

    // The share of 8 GiB, the least and the greatest line in its place, each in MiB with the line it
    // gives; a check that yielded goes on at half as much again.
    for (share, least, greatest, line) in [
        (250, 64, 8_192, 2_048),
        (10, 1_536, 8_192, 1_536),
        (500, 64, 768, 768),
    ] {
        let (line, resume) = (line * MIB, line * MIB * 3 / 2);
        let root = Root::new();
        let mut run = root.start_set(
            AT_MS,
            Set {
                limits: Some(LedgerTableCheckLimits {
                    memory_yield_milli: share,
                    memory_yield_min_bytes: least * MIB,
                    memory_yield_max_bytes: greatest * MIB,
                    memory_resume_milli: 1_500,
                    ..fixed
                }),
                ..Set::default()
            },
        );
        run.furnish();
        run.copy_back();
        run.scrub.set_whole_file_memory(Ok((PHYSICAL, line)));
        run.run_until(PASS_INTERVAL_MS - 1);
        run.scrub.set_whole_file_memory(Ok((PHYSICAL, resume - 1)));
        run.run_until(2 * PASS_INTERVAL_MS - 1);
        let lines: Vec<Option<u64>> = run
            .recorded(LedgerCode::LedgerCheckMemoryLow)
            .iter()
            .map(|low| integer(low, "limit_bytes"))
            .collect();
        assert_eq!(lines, [Some(line), Some(resume)], "{share} thousandths");
        assert!(run.checked().is_empty(), "no table was begun");
        run.scrub.set_whole_file_memory(Ok((PHYSICAL, resume)));
        run.run_until(3 * PASS_INTERVAL_MS - 1);
        assert_eq!(run.recorded(LedgerCode::LedgerCheckRoundEnded).len(), 1);
        run.ledger.close().expect("close the writer");
    }

    // Limits no check can go on within, and a warning each time.
    let policy = || {
        LedgerScrubPolicy::new(ROWS_PER_SECOND, CHUNK_ROWS, PASS_INTERVAL_MS).expect("scrub policy")
    };
    for limits in [
        LedgerTableCheckLimits {
            bytes_per_second: 0,
            ..fixed
        },
        LedgerTableCheckLimits {
            burst_bytes: 0,
            ..fixed
        },
        LedgerTableCheckLimits {
            memory_yield_max_bytes: 512 * MIB - 1,
            ..fixed
        },
        LedgerTableCheckLimits {
            memory_resume_milli: 999,
            ..fixed
        },
    ] {
        let refused = policy()
            .with_table_check_limits(limits)
            .expect_err("no check can go on within them");
        assert_eq!(refused.code(), LedgerCode::InvalidLedgerConfig.as_str());
    }
    let refused = policy()
        .with_deferrals_warn(1)
        .expect_err("a warning each time");
    assert_eq!(refused.code(), LedgerCode::InvalidLedgerConfig.as_str());
}

#[test]
fn scrub_t8_a_failed_estimate_is_a_warning_and_its_table_is_begun_all_the_same() {
    let warned = |run: &Run<'_>| -> Vec<String> {
        run.recorded(LedgerCode::LedgerCheckEstimateFailed)
            .iter()
            .filter_map(|warning| word(warning, "check_table").map(str::to_owned))
            .collect()
    };
    let root = Root::new();
    let mut run = root.start_set(
        AT_MS,
        Set {
            growth_window_ms: 60 * ROUND_MS,
            ..Set::default()
        },
    );
    run.furnish();
    // The name of a table as a BLOB: SQLite reads the same schema and finds nothing wrong with it, and
    // the estimate, which takes names as text, fails for every table.
    root.write(
        "PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET tbl_name = CAST(tbl_name AS BLOB)
             WHERE type = 'table' AND name = 'fixture_ballast';
         PRAGMA writable_schema = OFF;",
    );
    run.copy_back();

    // The log stops one of them, which so has a second turn in the round.
    run.hold_at(FIRST);
    run.ballast(12);
    run.rounds(1);
    run.let_go();
    run.copy_back();
    run.run_until(2 * PASS_INTERVAL_MS - 1);
    let checked = run.checked();
    assert!(
        checked.ends_with(&[FIRST, SECOND, FIRST].map(str::to_owned)),
        "{checked:?}"
    );
    assert_eq!(run.recorded(LedgerCode::LedgerCheckRoundEnded).len(), 1);
    assert!(
        run.recorded(LedgerCode::LedgerCheckTableNotBegun)
            .is_empty()
    );

    // One warning for each table, none for the second turn.
    let in_a_round = &checked[..checked.len() - 1];
    assert_eq!(warned(&run), in_a_round);
    let said = run.recorded(LedgerCode::LedgerCheckEstimateFailed);
    for warning in &said {
        assert_eq!(warning.category(), Category::Warning);
        assert_eq!(
            word(warning, "operation"),
            Some(LedgerLocation::LedgerScrub.as_str())
        );
        let [cause] = warning.causes() else {
            panic!("what failed: {warning:?}");
        };
        assert!(
            cause
                .outcome()
                .is(DatabaseCode::DatabaseMaintenanceSqlFailed),
            "{warning:?}"
        );
    }
    let lines = run.ledger.take_storage_reports();
    let begins = |text: &str| {
        lines
            .iter()
            .filter(|line| line.developer.starts_with(text))
            .count()
    };
    assert_eq!(
        (
            begins("table=fixture_first error=database_maintenance_sql_failed "),
            begins("at=estimate table=fixture_first estimate=unknown error="),
        ),
        (1, 2),
        "the warning once, and what is known of the estimate at each turn: {lines:?}"
    );

    // The next round says it again, and damage is the finding of the table's own check, which names it.
    root.write(
        "CREATE TABLE fixture_checked (v INTEGER);
         INSERT INTO fixture_checked (v) VALUES (NULL);
         PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET sql = 'CREATE TABLE fixture_checked (v INTEGER NOT NULL)'
             WHERE type = 'table' AND name = 'fixture_checked';
         PRAGMA writable_schema = OFF;",
    );
    run.copy_back();
    run.scrub.run_until(3 * PASS_INTERVAL_MS - 1);
    assert!(run.scrub.wait_idle(GATE_WAIT));
    assert!(run.scrub.has_ended());
    assert_eq!(warned(&run).len(), 2 * in_a_round.len() + 1);
    let finding = run.ledger.scrub_finding().expect("the table's own damage");
    assert_eq!(finding.code(), DatabaseCode::StateDatabaseCorrupt.as_str());
    assert_eq!(finding.detail(), Some("table=fixture_checked; phase=scrub"));
    run.ledger.close().expect("close after the finding");
}

#[test]
fn scrub_t9_a_table_not_begun_three_times_in_a_row_is_begun_the_fourth_and_counted_anew() {
    let estimated = Set {
        limits: Some(LedgerTableCheckLimits {
            bytes_per_second: ESTIMATED_PACE,
            ..LedgerTableCheckLimits::default()
        }),
        growth_window_ms: 60 * ROUND_MS,
        ..Set::default()
    };
    let root = Root::new();
    let mut run = root.start_set(AT_MS, estimated);
    run.widen();
    run.furnish();
    run.grow();
    run.run_until(2 * PASS_INTERVAL_MS - 1);
    assert!(!run.checked().iter().any(|table| table == WIDE));
    run.ledger.close().expect("close the writer");

    // The next open counts on: not begun at its first pass's end either, which is the third time. At
    // the second the log is expected to grow as much as before, and the table is begun.
    let mut run = root.start_set(AT_MS + 2 * PASS_INTERVAL_MS, estimated);
    run.grow();
    run.run_until(PASS_INTERVAL_MS - 1);
    assert!(run.checked().is_empty(), "{:?}", run.checked());
    run.hold_until(WIDE, 2 * PASS_INTERVAL_MS - 1);

    // The log does pass its limit, which ends the table as ever. It is a deferral like the others, and
    // the turns in which the table is not begun are counted from there.
    run.churn(12);
    run.rounds(1);
    run.let_go();
    let stops = run.recorded(LedgerCode::LedgerWholeFileCheckStopped);
    let [stopped] = stops.as_slice() else {
        panic!("one record for the table: {stops:?}");
    };
    assert_eq!(word(stopped, "interrupted_by"), Some("log_over_limit"));
    assert_eq!(tables_left(stopped), [WIDE]);
    assert_eq!(
        (deferrals(stopped), not_begun(stopped)),
        (Some(vec![4]), None)
    );
    run.copy_back();
    run.run_until(5 * PASS_INTERVAL_MS - 1);
    assert_eq!(run.checked(), [WIDE], "three more turns without it");
    assert!(run.recorded(LedgerCode::LedgerCheckRoundEnded).is_empty());

    // Begun again after them, it is read to its end: the round ends and nothing is counted any more.
    run.run_until(6 * PASS_INTERVAL_MS - 1);
    assert_eq!(run.checked(), [WIDE, WIDE]);
    let rounds = run.recorded(LedgerCode::LedgerCheckRoundEnded);
    let [round] = rounds.as_slice() else {
        panic!("one round: {rounds:?}");
    };
    assert_eq!((deferrals(round), not_begun(round)), (None, None));
    let lines = run.ledger.take_storage_reports();
    assert_eq!(
        lines
            .iter()
            .filter(|line| line
                .developer
                .starts_with("at=estimate table=fixture_wide ")
                && line.developer.ends_with(" not_begun=3"))
            .count(),
        2,
        "begun in spite of the estimate, each time after three turns: {lines:?}"
    );

    // In the next round it is not begun once more, which is the first time again.
    run.run_until(7 * PASS_INTERVAL_MS - 1);
    let last = |counts: Option<Vec<u64>>| counts.and_then(|counts| counts.last().copied());
    let counted: Vec<(Option<u64>, Option<u64>)> = run
        .recorded(LedgerCode::LedgerCheckTableNotBegun)
        .iter()
        .filter(|record| word(record, "check_table") == Some(WIDE))
        .map(|record| (last(deferrals(record)), last(not_begun(record))))
        .collect();
    assert_eq!(
        counted,
        [(1, 1), (2, 2), (3, 3), (5, 1), (6, 2), (7, 3), (1, 1)]
            .map(|(times, turns)| (Some(times), Some(turns))),
        "how often put off, and how often not begun since it last was"
    );
    let warned: Vec<Option<u64>> = run
        .recorded(LedgerCode::LedgerCheckTableDeferred)
        .iter()
        .filter(|warning| word(warning, "check_table") == Some(WIDE))
        .map(|warning| integer(warning, "count"))
        .collect();
    assert_eq!(warned, [Some(3), Some(6)]);
    run.ledger.close().expect("close the writer");
}
