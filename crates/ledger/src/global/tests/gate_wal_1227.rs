// SPDX-License-Identifier: AGPL-3.0-only

//! The production stop of 2026-12-27 (register §1.574; `contracts/ledger-observer.md` §15): no
//! commit pays for a long read. A read snapshot held for 41 minutes kept the write-ahead log from
//! being copied, and the first commit after it copied all of it, 21 s long.
//!
//! - t1: the commit after a long snapshot copies nothing, whether 8 MiB waited or 64: what a commit
//!   does no longer grows with what waits. The work is counted (the frames copied out of the log,
//!   the database file's length), not timed: the time grew by exactly that work.
//! - t2: the background copy takes what waited, the next commit starts the log again, and the log
//!   does not grow with what is written after it.
//! - t3: a whole-file check gives its snapshot back once the log passes its limit, says so, finds
//!   nothing, and runs again at the end of the next pass.
//! - t4: a copy that fails is an error the ledger records and actingd writes; so is its end.
//! - t5: so is a log that stays over its limit.
//! - t6: a clean close leaves no log, and every record is in the database file.
//! - t7: the whole-file check keeps its own interval, not each pass's end, and what it finds stops
//!   the Runtime as before.
//!
//! Every root is a real formal root on disk, written through the Runtime's writer and its shared
//! connection. The scrub and the background copy each run on a stepping clock the test drives, so no
//! wait follows the wall clock. `GATE_WAIT` only bounds a broken run.

use crate::global::{
    GlobalLedger, LedgerFailurePlan, LedgerMaintenance, LedgerOpenTiming, LedgerScrubClock,
    LedgerScrubPolicy, LedgerWalPolicy, LedgerWritePolicy, Sha256SecretFingerprinter,
    SteppingScrubClock,
};
use crate::{LedgerCode, LedgerLocation};
use actingcommand_contract::outcome::{Category, Outcome};
use actingcommand_contract::{
    AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventPayload, EventQuery,
    EventSeverity, EventSource, EventType, IdentifierIssuer, LedgerPayload, LedgerSegmentEdge,
    MonitorPayloadDraft, OriginModule, OwnerEpoch, SanitizedEventDraft,
};
use actingcommand_runtime_database::{
    DatabaseCode, DatabaseLocation, MaintenanceLimits, RuntimeDatabase,
};
use actingcommand_runtime_state::RuntimeStateStore;
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

const GATE_WAIT: Duration = Duration::from_secs(60);
// The State integrity key and the writer's owner id: neutral fixture words.
const STATE_KEY: &[u8] = b"ledger-wal-fixture";
const OWNER: &str = "ledger-wal-fixture";
const AT_MS: u64 = 1_752_147_200_000;
/// The fixture's records, read by a pass in chunks of `CHUNK_ROWS`, four rows a second.
const RECORDS: u64 = 40;
const CHUNK_ROWS: usize = 8;
const ROWS_PER_SECOND: u64 = 4;
const PASS_INTERVAL_MS: u64 = 3_600_000;
/// The background copy: a round a second, a limit of 2 MiB, reported after ten seconds.
const ROUND_MS: u64 = 1_000;
const LIMIT_BYTES: u64 = 2_097_152;
const OVER_LIMIT_MS: u64 = 10_000;
/// The database's page, so 256 frames of the log are at least 1 MiB of it.
const PAGE_BYTES: u64 = 4_096;
const FRAMES_PER_MIB: u64 = 1_048_576 / PAGE_BYTES;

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
    .sanitize(&Sha256SecretFingerprinter::new(b"ledger-wal-fixture").expect("salt"))
    .expect("an observational draft")
}

fn append(ledger: &GlobalLedger) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    ledger.append(draft(&ids)).expect("a record");
}

/// The clocks of the scrub and of the background copy; both park until the test lets them run.
struct Clocks {
    scrub: Arc<SteppingScrubClock>,
    wal: Arc<SteppingScrubClock>,
}

impl Clocks {
    fn new() -> Self {
        Self {
            scrub: SteppingScrubClock::new(),
            wal: SteppingScrubClock::new(),
        }
    }

    /// Runs the background copy through its round `round`, counted from 0 at the open.
    fn round(&self, round: u64) {
        self.wal.run_until(round * ROUND_MS);
        assert!(self.wal.wait_idle(GATE_WAIT), "round {round} ends");
        assert!(!self.wal.has_ended(), "the copy goes on after {round}");
    }

    /// Runs the scrub until just before its pass `pass` is due, counted from 0 at the open.
    fn before_pass(&self, pass: u64) {
        self.scrub.run_until(pass * PASS_INTERVAL_MS - 1);
        assert!(self.scrub.wait_idle(GATE_WAIT), "the pass before {pass}");
    }
}

/// What the log holds: its frames, and how many of them, from its start, are in the database file.
#[derive(Debug, Clone, Copy)]
struct Log {
    frames: u64,
    copied: u64,
}

/// A connection of the test's own that reads the log's state and copies nothing.
struct Probe(Connection);

impl Probe {
    fn log(&self) -> Log {
        self.0
            .query_row("PRAGMA wal_checkpoint(NOOP)", [], |row| {
                Ok((row.get::<_, i64>(1)?, row.get::<_, i64>(2)?))
            })
            .map(|(frames, copied)| Log {
                frames: u64::try_from(frames).expect("the log's frames"),
                copied: u64::try_from(copied).expect("the copied frames"),
            })
            .expect("the log's state")
    }
}

/// A read snapshot held open, as a long read holds one.
struct Snapshot(Connection);

impl Snapshot {
    fn release(self) {
        self.0.execute_batch("COMMIT").expect("end the long read");
    }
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

    /// A start: the Runtime's writer with a scrub and a background copy on `clocks`, `RECORDS`
    /// records, and the table [`Self::ballast`] fills.
    fn open(&self, clocks: &Clocks, whole_file_check_interval_ms: u64) -> GlobalLedger {
        let wal = LedgerWalPolicy::new(ROUND_MS, LIMIT_BYTES, OVER_LIMIT_MS)
            .expect("log policy")
            .with_clock(Arc::clone(&clocks.wal) as Arc<dyn LedgerScrubClock>);
        let scrub = LedgerScrubPolicy::new(ROWS_PER_SECOND, CHUNK_ROWS, PASS_INTERVAL_MS)
            .and_then(|scrub| scrub.with_whole_file_check_interval_ms(whole_file_check_interval_ms))
            .expect("scrub policy")
            .with_wal_checkpoint(wal)
            .with_clock(Arc::clone(&clocks.scrub) as Arc<dyn LedgerScrubClock>);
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
        for _ in 0..RECORDS {
            append(&ledger);
        }
        self.write("CREATE TABLE fixture_ballast (data BLOB NOT NULL)");
        ledger
    }

    /// Runs `sql` on the writer's own connection, between its commits, as the State store does.
    fn write(&self, sql: &str) {
        self.database
            .connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("the shared connection")
            .execute_batch(sql)
            .expect("write to the fixture");
    }

    /// One commit of `mib` MiB on the shared connection.
    fn ballast(&self, mib: u64) {
        self.write(&format!(
            "INSERT INTO fixture_ballast (data) VALUES (randomblob({}))",
            mib * 1_048_576
        ));
    }

    fn probe(&self) -> Probe {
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
        Probe(connection)
    }

    fn snapshot(&self) -> Snapshot {
        let connection = self
            .database
            .read_snapshot_connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("a reader's connection");
        connection
            .execute_batch("BEGIN; SELECT COUNT(*) FROM ledger_events;")
            .expect("a long read begins");
        Snapshot(connection)
    }

    fn database_bytes(&self) -> u64 {
        fs::metadata(self.database.database_path())
            .expect("the database file")
            .len()
    }

    fn log_file(&self) -> PathBuf {
        let mut path = self.database.database_path().as_os_str().to_owned();
        path.push("-wal");
        path.into()
    }

    fn log_file_bytes(&self) -> u64 {
        fs::metadata(self.log_file()).expect("the log's file").len()
    }
}

/// Copies the log whole and commits until a commit has started it again from its beginning, which a
/// reader that has not ended yet can put off by a round; the round it ended at.
fn start_the_log_again(
    ledger: &GlobalLedger,
    clocks: &Clocks,
    probe: &Probe,
    mut round: u64,
) -> u64 {
    for _ in 0..20 {
        round += 1;
        clocks.round(round);
        append(ledger);
        if probe.log().frames < FRAMES_PER_MIB {
            return round;
        }
    }
    panic!("no commit started the log again: {:?}", probe.log());
}

/// The records `ledger.health_observed` of `code`, with their segment edge, in ledger order.
fn recorded(ledger: &GlobalLedger, code: LedgerCode) -> Vec<(Option<LedgerSegmentEdge>, Outcome)> {
    ledger
        .query(EventQuery {
            event_type: Some(EventType::LedgerHealthObserved),
            ..EventQuery::default()
        })
        .expect("the health records")
        .iter()
        .filter_map(|record| match record.payload() {
            EventPayload::Ledger(LedgerPayload::HealthObserved(payload)) => {
                let outcome = record.payload().outcome()?;
                outcome
                    .is(code)
                    .then(|| (payload.segment_edge(), outcome.clone()))
            }
            _ => None,
        })
        .collect()
}

fn integer(outcome: &Outcome, key: &str) -> Option<u64> {
    outcome.value(key).and_then(serde_json::Value::as_u64)
}

#[test]
fn wal_t1_the_commit_after_a_long_snapshot_copies_nothing_however_much_waited() {
    for waiting_mib in [8, 64] {
        let root = Root::new();
        let clocks = Clocks::new();
        let ledger = root.open(&clocks, 86_400_000);
        let probe = root.probe();
        clocks.round(0);

        // A reader holds its snapshot; what is committed meanwhile waits in the log, and the rounds
        // cannot copy it.
        let snapshot = root.snapshot();
        root.ballast(waiting_mib);
        clocks.round(1);
        let held = probe.log();
        assert!(
            held.frames - held.copied >= waiting_mib * FRAMES_PER_MIB,
            "{waiting_mib} MiB wait: {held:?}"
        );
        let file_bytes = root.database_bytes();

        // The reader ends. The next commit finds everything waiting and copies none of it: not a
        // frame leaves the log and the database file does not grow, whatever waits.
        snapshot.release();
        append(&ledger);
        let after = probe.log();
        assert_eq!(
            after.copied, held.copied,
            "{waiting_mib} MiB waited: the commit copied nothing"
        );
        assert_eq!(
            root.database_bytes(),
            file_bytes,
            "{waiting_mib} MiB waited: the commit wrote only the log"
        );
        assert!(
            after.frames - held.frames < FRAMES_PER_MIB,
            "{waiting_mib} MiB waited: the commit wrote its own pages: {held:?} {after:?}"
        );

        // The next round copies it, off every commit.
        clocks.round(2);
        let copied = probe.log();
        assert_eq!(copied.copied, copied.frames, "copied whole: {copied:?}");
        assert!(root.database_bytes() >= file_bytes + waiting_mib * 1_048_576);
        drop(probe);
        ledger.close().expect("close the writer");
    }
}

#[test]
fn wal_t2_the_background_copy_takes_what_waited_and_the_log_starts_again() {
    let root = Root::new();
    let clocks = Clocks::new();
    let ledger = root.open(&clocks, 86_400_000);
    let probe = root.probe();
    clocks.round(0);
    let snapshot = root.snapshot();
    root.ballast(8);
    clocks.round(1);
    assert!(probe.log().copied < probe.log().frames, "a reader holds it");
    snapshot.release();

    let round = start_the_log_again(&ledger, &clocks, &probe, 1);
    // Twice as much again, a MiB a round: the log's file never passes its largest use so far.
    let largest = root.log_file_bytes();
    for step in 1..=16 {
        root.ballast(1);
        clocks.round(round + step);
        let log = probe.log();
        assert_eq!(log.copied, log.frames, "round {step}: {log:?}");
    }
    assert_eq!(root.log_file_bytes(), largest, "the log did not grow");
    assert!(
        ledger.take_storage_reports().is_empty(),
        "nothing to report"
    );
    drop(probe);
    ledger.close().expect("close the writer");
}

#[test]
fn wal_t3_a_whole_file_check_gives_its_snapshot_back_over_the_limit_and_runs_again() {
    let root = Root::new();
    let clocks = Clocks::new();
    // The check is due at the first pass's end, and again at every pass's end after it.
    let ledger = root.open(&clocks, 1);
    // Rows enough for the check to look at the log's length many times.
    root.write(
        "CREATE TABLE fixture_rows (v INTEGER NOT NULL);
         INSERT INTO fixture_rows (v) WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 5000) SELECT v FROM n;",
    );
    let probe = root.probe();
    clocks.round(0);

    // The check is in its statement, with its snapshot, when the log passes its limit.
    clocks.scrub.hold_whole_file_check(true);
    clocks.scrub.run_until(PASS_INTERVAL_MS - 1);
    assert!(
        clocks.scrub.wait_whole_file_check_held(GATE_WAIT),
        "the first pass ends with the whole-file check"
    );
    root.ballast(4);
    append(&ledger);
    clocks.round(1);
    let held = probe.log();
    assert!(
        held.frames - held.copied >= 4 * FRAMES_PER_MIB,
        "the check's snapshot holds the log: {held:?}"
    );
    assert!(ledger.take_storage_reports().is_empty(), "nothing said yet");

    clocks.scrub.hold_whole_file_check(false);
    assert!(
        clocks.scrub.wait_idle(GATE_WAIT),
        "the scrub waits for its next pass"
    );
    assert!(!clocks.scrub.has_ended(), "the scrub goes on");
    assert!(ledger.scrub_finding().is_none(), "no finding");
    let reports = ledger.take_storage_reports();
    let [stopped] = reports.as_slice() else {
        panic!("one line for the check: {reports:?}");
    };
    assert!(
        stopped.outcome.is(LedgerCode::LedgerWholeFileCheckStopped),
        "{stopped:?}"
    );
    assert_eq!(stopped.outcome.category(), Category::Info);
    assert_eq!(
        integer(&stopped.outcome, "limit_bytes"),
        Some(LIMIT_BYTES),
        "{stopped:?}"
    );
    assert!(
        integer(&stopped.outcome, "actual_bytes").is_some_and(|bytes| bytes >= 4 * 1_048_576),
        "how long the log was: {stopped:?}"
    );

    // The snapshot is back: the log is copied whole and starts again, and the round after that
    // measures it.
    let round = start_the_log_again(&ledger, &clocks, &probe, 1);
    clocks.round(round + 1);

    // The next pass's end checks again, to the end this time.
    let looks = clocks.scrub.whole_file_check_steps();
    clocks.before_pass(2);
    assert!(
        clocks.scrub.whole_file_check_steps() > looks,
        "the check ran again"
    );
    assert!(!clocks.scrub.has_ended(), "it found the file sound");
    assert!(ledger.scrub_finding().is_none(), "no finding");
    assert!(
        ledger.take_storage_reports().is_empty(),
        "and nothing stopped it"
    );
    drop(probe);
    ledger.close().expect("close the writer");
}

/// The copy fails in SQLite itself: the database file is shorter than its pages and the log can
/// make it (`SQLITE_CORRUPT` before a page is written), because the test cut its end off, which
/// holds only the ballast's pages; put back, the next copy goes through.
#[test]
fn wal_t4_a_copy_that_fails_is_a_recorded_error_until_one_goes_through() {
    let root = Root::new();
    let clocks = Clocks::new();
    let ledger = root.open(&clocks, 86_400_000);
    let probe = root.probe();
    clocks.round(0);
    let round = start_the_log_again(&ledger, &clocks, &probe, 0);
    root.ballast(4);
    clocks.round(round + 1);
    let log = probe.log();
    assert_eq!(log.copied, log.frames, "copied whole: {log:?}");

    let whole = root.database_bytes();
    let cut = whole - 3 * 1_048_576;
    let mut file = fs::File::options()
        .read(true)
        .write(true)
        .open(root.database.database_path())
        .expect("the database file");
    let mut tail = Vec::new();
    file.seek(SeekFrom::Start(cut)).expect("the ballast's end");
    file.read_to_end(&mut tail).expect("the ballast's end");
    file.set_len(cut).expect("cut the ballast's end off");

    // A commit starts the log again, so the few pages it holds cannot make up for what is missing.
    append(&ledger);
    let log = probe.log();
    assert!(
        log.frames < FRAMES_PER_MIB && log.copied == 0,
        "the log started again: {log:?}"
    );
    clocks.round(round + 2);
    clocks.round(round + 3);
    let reports = ledger.take_storage_reports();
    let [started] = reports.as_slice() else {
        panic!("one start for two failed rounds: {reports:?}");
    };
    assert!(
        started.outcome.is(LedgerCode::LedgerWalCheckpointFailed),
        "{started:?}"
    );
    assert_eq!(started.outcome.category(), Category::Error);
    let causes = started
        .outcome
        .causes()
        .iter()
        .map(|link| link.outcome().code().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        causes,
        [DatabaseCode::DatabaseMaintenanceSqlFailed.as_str()],
        "{started:?}"
    );
    assert!(started.developer.contains("sqlite=11"), "{started:?}");
    let edges = recorded(&ledger, LedgerCode::LedgerWalCheckpointFailed);
    assert_eq!(
        edges.iter().map(|(edge, _)| *edge).collect::<Vec<_>>(),
        [Some(LedgerSegmentEdge::Started)],
        "{edges:?}"
    );
    assert!(ledger.scrub_finding().is_none(), "nothing latched");

    file.seek(SeekFrom::Start(cut)).expect("the cut");
    file.write_all(&tail)
        .and_then(|()| file.sync_all())
        .expect("put the ballast's end back");
    drop(file);
    clocks.round(round + 4);
    let log = probe.log();
    assert_eq!(log.copied, log.frames, "copied whole: {log:?}");
    let reports = ledger.take_storage_reports();
    let [ended] = reports.as_slice() else {
        panic!("one end: {reports:?}");
    };
    assert!(
        ended.outcome.is(LedgerCode::LedgerWalCheckpointFailed),
        "{ended:?}"
    );
    assert_eq!(
        integer(&ended.outcome, "elapsed_ms"),
        Some(2 * ROUND_MS),
        "from the first failed round to the one that went through: {ended:?}"
    );
    let edges = recorded(&ledger, LedgerCode::LedgerWalCheckpointFailed);
    assert_eq!(
        edges.iter().map(|(edge, _)| *edge).collect::<Vec<_>>(),
        [
            Some(LedgerSegmentEdge::Started),
            Some(LedgerSegmentEdge::Ended)
        ],
        "{edges:?}"
    );
    drop(probe);
    ledger.close().expect("close the writer");
}

#[test]
fn wal_t5_a_log_that_stays_over_its_limit_is_a_recorded_error_until_it_no_longer_does() {
    let root = Root::new();
    let clocks = Clocks::new();
    let ledger = root.open(&clocks, 86_400_000);
    let probe = root.probe();
    // What the open and the fixture wrote is copied, and the round after it finds nothing waiting.
    clocks.round(1);
    let snapshot = root.snapshot();
    root.ballast(4);

    // Over its limit from round 2 on, for less than the time it may be.
    let said_at = 2 + OVER_LIMIT_MS / ROUND_MS;
    clocks.round(said_at - 1);
    assert!(
        ledger.take_storage_reports().is_empty(),
        "it may be for a while"
    );
    clocks.round(said_at);
    let reports = ledger.take_storage_reports();
    let [started] = reports.as_slice() else {
        panic!("one start: {reports:?}");
    };
    assert!(
        started.outcome.is(LedgerCode::LedgerWalOverLimit),
        "{started:?}"
    );
    assert_eq!(started.outcome.category(), Category::Error);
    assert_eq!(
        integer(&started.outcome, "limit_bytes"),
        Some(LIMIT_BYTES),
        "{started:?}"
    );
    assert!(
        integer(&started.outcome, "actual_bytes").is_some_and(|bytes| bytes >= 4 * 1_048_576),
        "{started:?}"
    );
    assert_eq!(
        integer(&started.outcome, "elapsed_ms"),
        Some(OVER_LIMIT_MS),
        "{started:?}"
    );
    clocks.round(said_at + 5);
    assert!(
        ledger.take_storage_reports().is_empty(),
        "said once while it lasts"
    );
    let edges = recorded(&ledger, LedgerCode::LedgerWalOverLimit);
    assert_eq!(
        edges.iter().map(|(edge, _)| *edge).collect::<Vec<_>>(),
        [Some(LedgerSegmentEdge::Started)],
        "{edges:?}"
    );

    snapshot.release();
    clocks.round(said_at + 8);
    let reports = ledger.take_storage_reports();
    let [ended] = reports.as_slice() else {
        panic!("one end: {reports:?}");
    };
    assert!(
        ended.outcome.is(LedgerCode::LedgerWalOverLimit),
        "{ended:?}"
    );
    let edges = recorded(&ledger, LedgerCode::LedgerWalOverLimit);
    assert_eq!(
        edges.iter().map(|(edge, _)| *edge).collect::<Vec<_>>(),
        [
            Some(LedgerSegmentEdge::Started),
            Some(LedgerSegmentEdge::Ended)
        ],
        "{edges:?}"
    );
    assert!(ledger.scrub_finding().is_none(), "nothing latched");
    drop(probe);
    ledger.close().expect("close the writer");
}

#[test]
fn wal_t6_a_clean_close_copies_what_waits_and_leaves_no_log() {
    let root = Root::new();
    let clocks = Clocks::new();
    let ledger = root.open(&clocks, 86_400_000);
    clocks.round(0);
    // Waiting in the log as the close begins: no round runs any more.
    root.ballast(8);
    append(&ledger);
    let head = ledger.latest_sequence().expect("head");
    assert!(root.log_file_bytes() >= 8 * 1_048_576, "8 MiB wait");
    ledger.close().expect("close the writer");
    // The shared connection copies at its commits again, as before the writer opened.
    let level: i64 = root
        .database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the shared connection")
        .query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))
        .expect("the commit's level");
    assert_eq!(level, 1_000, "SQLite's own default");

    let log_file = root.log_file();
    let Root {
        directory,
        database,
    } = root;
    drop(database);
    assert!(!log_file.exists(), "the last connection removed the log");
    // The whole file checks (`open_existing` runs `quick_check`) and holds every record.
    let database =
        RuntimeDatabase::open_existing(directory.path(), true).expect("the closed database");
    let records: i64 = database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("its connection")
        .query_row("SELECT COUNT(*) FROM ledger_events", [], |row| row.get(0))
        .expect("its records");
    assert!(
        u64::try_from(records).expect("a count") >= head,
        "{records} records, {head} before the close"
    );
}

#[test]
fn wal_t7_the_whole_file_check_keeps_its_own_interval_and_its_finding_stops_the_scrub() {
    let root = Root::new();
    let clocks = Clocks::new();
    // Due from the second pass's end on, not at the first's.
    let ledger = root.open(&clocks, PASS_INTERVAL_MS);
    // A row its table's own check refuses: no chunk of the scrub reads it, the whole-file check does.
    root.write(
        "CREATE TABLE fixture_checked (v INTEGER CHECK (v > 0));
         PRAGMA ignore_check_constraints = ON;
         INSERT INTO fixture_checked (v) VALUES (-1);
         PRAGMA ignore_check_constraints = OFF;",
    );
    // The log is short, so nothing stops the check.
    let probe = root.probe();
    clocks.round(0);
    let round = start_the_log_again(&ledger, &clocks, &probe, 0);
    clocks.round(round + 1);
    drop(probe);

    clocks.before_pass(1);
    assert_eq!(
        clocks.scrub.whole_file_check_steps(),
        0,
        "the first pass ended without the whole-file check"
    );
    assert!(!clocks.scrub.has_ended(), "and found nothing");
    assert!(ledger.scrub_finding().is_none());

    clocks.before_pass(2);
    assert!(
        clocks.scrub.has_ended(),
        "the scrub ended at the check's finding"
    );
    let finding = ledger.scrub_finding().expect("the check's finding");
    assert!(finding.is_fatal(), "the Runtime latches it");
    assert_eq!(
        (finding.code(), finding.operation()),
        (
            DatabaseCode::StateDatabaseCorrupt.as_str(),
            LedgerLocation::LedgerScrub.as_str()
        )
    );
    assert!(
        finding
            .detail()
            .is_some_and(|detail| detail.contains("phase=scrub")),
        "{:?}",
        finding.detail()
    );
    assert!(
        ledger.take_storage_reports().is_empty(),
        "a finding is no stopped check"
    );
    ledger.close().expect("close the writer");
}
