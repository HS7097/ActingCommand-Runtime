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
//! - t3: a whole-file check gives a table's snapshot back once the log passes its limit, says so, finds
//!   nothing, and reads that table again at the end of the next pass.
//! - t4: a copy that fails is an error the ledger records and actingd writes; so is its end.
//! - t5: so is a log that stays over its limit.
//! - t6: a clean close leaves no log, and every record is in the database file.
//! - t7: the whole-file check keeps its own interval, not each pass's end, and what it finds stops
//!   the Runtime as before.
//! - t8: a close whose copy does not end waits its one bound, says so, and leaves the copy's thread
//!   and the log behind; the next open has every record and copies the log.
//! - t9: an open over the log of a writer that was killed copies nothing, neither as SQLite reads
//!   that log nor with the open's own commits; the first round copies it.
//! - t10: a copy whose thread does not start, and t11 one whose thread panics, are one recorded
//!   error, and the commits copy the log again.
//! - t12: a commit begins and returns while the background copy is under way.
//! - t13: a log that goes on growing over its limit is said again each time it has doubled.
//!
//! Every root is a real formal root on disk, written through the Runtime's writer and its shared
//! connection. The scrub and the background copy each run on a stepping clock the test drives, so no
//! wait follows the wall clock. What a start reads on threads of its own beside those two has ended
//! before the test goes on ([`await_the_starts_reads`]), so the only snapshots that hold the log are
//! the test's. `GATE_WAIT` only bounds a broken run.

use crate::global::sqlite::wal_checkpoint::LedgerWalSpawnFaultGate;
use crate::global::{
    GlobalLedger, LedgerFailurePlan, LedgerMaintenance, LedgerOpenTiming, LedgerScrubClock,
    LedgerScrubPolicy, LedgerScrubStop, LedgerWalPolicy, LedgerWritePolicy,
    Sha256SecretFingerprinter, SteppingScrubClock,
};
use crate::{LedgerCode, LedgerLocation};
use actingcommand_contract::outcome::{Category, Outcome};
use actingcommand_contract::{
    AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventPayload, EventQuery,
    EventSeverity, EventSource, EventType, IdentifierIssuer, LedgerPayload, LedgerSegmentEdge,
    MonitorPayloadDraft, OriginModule, OwnerEpoch, SanitizedEventDraft,
};
use actingcommand_runtime_database::{
    DATABASE_FILE, DatabaseCode, DatabaseLocation, INTEGRITY_KEY_FILE, MaintenanceLimits,
    RuntimeDatabase,
};
use actingcommand_runtime_state::RuntimeStateStore;
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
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
/// The whole-file check's interval where no pass of the test reaches it.
const DAY_MS: u64 = 86_400_000;
/// The close bound of t8, the default of `ledger_observer.close_timeout_ms`, on the writer's clock.
const CLOSE_BOUND_MS: u64 = 60_000;
const MIB: u64 = 1_048_576;
/// The database's page, so 256 frames of the log are at least 1 MiB of it.
const PAGE_BYTES: u64 = 4_096;
const FRAMES_PER_MIB: u64 = MIB / PAGE_BYTES;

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

/// Waits until the two reads a start leaves running have ended: the reader pool's build of its Lab
/// relations and the run index's fill, each on a thread and a connection of its own and on no clock
/// of the test's. While one of them holds its snapshot, a passive copy ends at that snapshot's last
/// frame: what is committed after it waits for a later round, which the test may not drive. Neither
/// reads again while the batches keep the run index.
fn await_the_starts_reads(ledger: &GlobalLedger) {
    assert!(
        ledger.lab_relations_settled_for_test(GATE_WAIT).is_some(),
        "the build of the Lab relations ends"
    );
    let fill = ledger.run_facts.as_ref().expect("the run index's fill");
    assert!(
        fill.wait_settled(GATE_WAIT),
        "the run index has nothing left to fill"
    );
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

/// The background copy's stepping clock for a thread that goes wrong as the test says.
struct FaultyClock {
    stepping: Arc<SteppingScrubClock>,
    /// The thread's next look at the time panics.
    panics: AtomicBool,
    /// The writer's clock. The thread does not hear that it is to end, as one whose disk does not
    /// answer would not: the close bound passes on this clock instead.
    writer_ms: AtomicU64,
}

impl FaultyClock {
    fn over(stepping: &Arc<SteppingScrubClock>) -> Arc<Self> {
        Arc::new(Self {
            stepping: Arc::clone(stepping),
            panics: AtomicBool::new(false),
            writer_ms: AtomicU64::new(0),
        })
    }
}

impl LedgerScrubClock for FaultyClock {
    fn now_ms(&self) -> u64 {
        assert!(
            !self.panics.load(Ordering::SeqCst),
            "ledger-wal-fixture: the copy's thread ends here"
        );
        self.stepping.now_ms()
    }

    fn wait_until(&self, due_ms: u64, stop: &LedgerScrubStop) {
        self.stepping.wait_until(due_ms, stop);
    }

    fn wake(&self) {
        self.writer_ms.fetch_add(CLOSE_BOUND_MS, Ordering::SeqCst);
    }

    fn ended(&self) {
        self.stepping.ended();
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

    /// A start over this root: the Runtime's writer with a scrub and a background copy on `clocks`.
    fn start(&self, clocks: &Clocks, whole_file_check_interval_ms: u64) -> GlobalLedger {
        let wal = Arc::clone(&clocks.wal) as Arc<dyn LedgerScrubClock>;
        self.start_with(
            clocks,
            wal,
            whole_file_check_interval_ms,
            std::convert::identity,
        )
    }

    /// A start as [`Self::start`], its background copy on `wal`, with what `plan` adds to the
    /// failure plan; returned once its own reads have ended ([`await_the_starts_reads`]).
    fn start_with(
        &self,
        clocks: &Clocks,
        wal: Arc<dyn LedgerScrubClock>,
        whole_file_check_interval_ms: u64,
        plan: impl FnOnce(LedgerFailurePlan) -> LedgerFailurePlan,
    ) -> GlobalLedger {
        let wal = LedgerWalPolicy::new(ROUND_MS, LIMIT_BYTES, OVER_LIMIT_MS)
            .expect("log policy")
            .with_clock(wal);
        let scrub = LedgerScrubPolicy::new(ROWS_PER_SECOND, CHUNK_ROWS, PASS_INTERVAL_MS)
            .and_then(|scrub| scrub.with_whole_file_check_interval_ms(whole_file_check_interval_ms))
            .expect("scrub policy")
            .with_wal_checkpoint(wal)
            .with_clock(Arc::clone(&clocks.scrub) as Arc<dyn LedgerScrubClock>);
        let plan = plan(
            LedgerFailurePlan::new(
                LedgerWritePolicy::new(1, vec![0], 120_000, 1_000, 1_073_741_824)
                    .expect("write policy"),
                &self.directory.path().canonicalize().expect("state root"),
                None,
                epoch(),
                AT_MS,
            )
            .with_scrub(scrub),
        );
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
        await_the_starts_reads(&ledger);
        ledger
    }

    /// `RECORDS` records, and the table [`Self::ballast`] fills.
    fn furnish(&self, ledger: &GlobalLedger) {
        for _ in 0..RECORDS {
            append(ledger);
        }
        self.write("CREATE TABLE fixture_ballast (data BLOB NOT NULL)");
    }

    /// The first start of a new root, furnished.
    fn open(&self, clocks: &Clocks, whole_file_check_interval_ms: u64) -> GlobalLedger {
        let ledger = self.start(clocks, whole_file_check_interval_ms);
        self.furnish(&ledger);
        ledger
    }

    /// The root as a process that was killed leaves it: its files as they are, the log uncopied
    /// among them, and its writer's owner still active (the line its close wrote is left out). The
    /// writer is closed, so that its lock can be read; the shared connection still holds the log.
    fn killed(&self) -> Self {
        let directory = tempfile::tempdir().expect("state root");
        let (from, to) = (self.directory.path(), directory.path());
        let log = format!("{DATABASE_FILE}-wal");
        for file in [DATABASE_FILE, log.as_str(), INTEGRITY_KEY_FILE] {
            let bytes = fs::read(from.join(file)).expect("a file of the root");
            fs::write(to.join(file), bytes).expect("its copy");
        }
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
        Self {
            directory,
            database,
        }
    }

    /// The pages in the log from which a commit of the shared connection copies it; 0: none does.
    fn commit_level(&self) -> i64 {
        self.database
            .connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("the shared connection")
            .query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))
            .expect("the commits' level")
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
    // The log is short, so the check does not wait for it.
    let probe = root.probe();
    clocks.round(0);
    let round = start_the_log_again(&ledger, &clocks, &probe, 0);
    clocks.round(round + 1);

    // The check is in its statement, with its snapshot, when the log passes its limit.
    clocks.scrub.hold_whole_file_check(true);
    clocks.scrub.run_until(PASS_INTERVAL_MS - 1);
    assert!(
        clocks.scrub.wait_whole_file_check_held(GATE_WAIT),
        "the first pass ends with the whole-file check"
    );
    root.ballast(4);
    append(&ledger);
    clocks.round(round + 2);
    let held = probe.log();
    assert!(
        held.frames - held.copied >= 4 * FRAMES_PER_MIB,
        "the check's snapshot holds the log: {held:?}"
    );
    assert!(ledger.take_storage_reports().is_empty(), "nothing said yet");

    // The table it reads is put off; before the next one the check waits for the log.
    clocks.scrub.run_until(clocks.scrub.now());
    clocks.scrub.hold_whole_file_check(false);
    assert!(clocks.scrub.wait_idle(GATE_WAIT), "the scrub waits");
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
    let round = start_the_log_again(&ledger, &clocks, &probe, round + 2);
    clocks.round(round + 1);

    // The other tables are read, and the next pass's end reads that one again, to its end this time.
    clocks.before_pass(1);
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
    assert_eq!(root.commit_level(), 1_000, "SQLite's own default");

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
    // A NULL in a column its table declares NOT NULL: no chunk of the scrub reads it, the whole-file
    // check does. (Not a row that a CHECK constraint refuses: the scrub's connection is read-only,
    // and there SQLite leaves those out of the schema it reads, so `quick_check` has none to check.)
    let damage = "CREATE TABLE fixture_checked (v INTEGER);
         INSERT INTO fixture_checked (v) VALUES (NULL);
         PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET sql = 'CREATE TABLE fixture_checked (v INTEGER NOT NULL)' WHERE type = 'table' AND name = 'fixture_checked';
         PRAGMA writable_schema = OFF;";
    root.write(damage);
    // The log is short, so nothing stops the check.
    let probe = root.probe();
    clocks.round(0);
    let round = start_the_log_again(&ledger, &clocks, &probe, 0);
    clocks.round(round + 1);
    drop(probe);

    // The row is there from the first pass on, so a check at its end would have found it.
    clocks.before_pass(1);
    assert!(
        !clocks.scrub.has_ended(),
        "the first pass ended without the whole-file check"
    );
    assert!(ledger.scrub_finding().is_none(), "and found nothing");
    assert_eq!(
        clocks.scrub.whole_file_check_steps(),
        0,
        "no look of a check"
    );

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
    assert_eq!(
        finding.detail(),
        Some("table=fixture_checked; phase=scrub"),
        "it names the table"
    );
    assert!(
        ledger.take_storage_reports().is_empty(),
        "a finding is no stopped check"
    );
    ledger.close().expect("close the writer");

    // The last poll saw nothing. The same damage has already stopped the scrub
    // before the close starts; it is now the close's responsibility.
    let root = Root::new();
    let clocks = Clocks::new();
    let ledger = root.open(&clocks, PASS_INTERVAL_MS);
    root.write(damage);
    clocks.round(1);
    clocks.before_pass(1);
    assert!(ledger.scrub_finding().is_none());
    clocks.before_pass(2);
    assert!(clocks.scrub.has_ended());
    let late = ledger.close().expect_err("the last poll missed the damage");
    assert!(late.is_fatal());
    assert_eq!(late.code(), finding.code());
    assert_eq!(late.operation(), finding.operation());
    assert_eq!(late.detail(), finding.detail());
    let cause = late.outcome_values().expect("the cause for the host");
    assert!(cause.is(DatabaseCode::StateDatabaseCorrupt));
    assert_eq!(
        cause.value("operation").and_then(serde_json::Value::as_str),
        Some(finding.operation())
    );
    let [native] = cause.causes() else {
        panic!("the table behind the finding: {cause:?}");
    };
    assert_eq!(
        native
            .outcome()
            .value("raw_text")
            .and_then(serde_json::Value::as_str),
        finding.detail()
    );

    // A writer close timeout still leads with its bound and stage. The unread
    // finding remains attached in full rather than replacing the timeout.
    let timeout = crate::global::GlobalLedgerError::close_timed_out(
        Duration::from_millis(CLOSE_BOUND_MS),
        Some((LedgerLocation::QueryEvents.location(), ROUND_MS)),
    );
    let both = finding.scrub_at_close(Err(timeout));
    assert_eq!(both.code(), LedgerCode::LedgerCloseTimeout.as_str());
    let top = both.outcome_values().expect("the original timeout");
    assert_eq!(integer(top, "timeout_ms"), Some(CLOSE_BOUND_MS));
    assert_eq!(
        top.value("stage").and_then(serde_json::Value::as_str),
        Some(LedgerLocation::QueryEvents.as_str())
    );
    let [secondary] = top.causes() else {
        panic!("one secondary finding: {top:?}");
    };
    assert!(*secondary.relation() == actingcommand_contract::outcome::CauseRelation::Secondary);
    assert_eq!(secondary.outcome(), cause);
}

#[test]
fn wal_t8_a_close_whose_copy_does_not_end_waits_one_bound_and_leaves_the_log_to_the_next_open() {
    let root = Root::new();
    let clocks = Clocks::new();
    let copy = FaultyClock::over(&clocks.wal);
    let writer = Arc::clone(&copy);
    let ledger = root.start_with(&clocks, copy, PASS_INTERVAL_MS, |plan| {
        plan.with_close_timeout(Duration::from_millis(CLOSE_BOUND_MS))
            .with_clock(Arc::new(move || writer.writer_ms.load(Ordering::SeqCst)))
    });
    root.furnish(&ledger);
    let probe = root.probe();
    clocks.round(1);
    // A scrub warning that nobody polled must reach the same close as the WAL timeout.
    clocks.scrub.set_whole_file_memory(Err(5));
    clocks.before_pass(2);
    assert!(!clocks.scrub.has_ended());
    root.ballast(8);
    append(&ledger);
    let head = ledger.latest_sequence().expect("head");

    let (sender, closing) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(ledger.close_reporting());
    });
    let (closed, said) = closing
        .recv_timeout(GATE_WAIT)
        .expect("the close ends at its bound while the copy's thread does not");
    closed.expect("a copy left behind fails no close");
    assert!(!clocks.wal.has_ended(), "its thread is left behind");
    let [warning, left] = said.as_slice() else {
        panic!("one unread warning and the copy left behind: {said:?}");
    };
    assert!(warning.outcome.is(LedgerCode::LedgerCheckBudgetUnavailable));
    assert!(warning.developer.contains("os_error=5"));
    assert!(left.outcome.is(LedgerCode::LedgerCloseTimeout), "{left:?}");
    assert_eq!(left.outcome.category(), Category::Error);
    assert_eq!(integer(&left.outcome, "timeout_ms"), Some(CLOSE_BOUND_MS));
    assert_eq!(
        left.outcome
            .value("stage")
            .and_then(serde_json::Value::as_str),
        Some(LedgerLocation::LedgerWalCheckpoint.as_str()),
        "{left:?}"
    );
    let log = probe.log();
    assert!(
        log.frames - log.copied >= 8 * FRAMES_PER_MIB,
        "what waited is still in the log: {log:?}"
    );

    // The next open has every record, and its first round copies the log.
    let next = Clocks::new();
    let ledger = root.start(&next, DAY_MS);
    assert!(
        ledger.latest_sequence().expect("head") >= head,
        "no record is lost"
    );
    next.round(0);
    let log = probe.log();
    assert_eq!(log.copied, log.frames, "copied whole: {log:?}");
    ledger.close().expect("close the writer");

    // Let go at last, the thread that was left behind sees the stop and ends.
    clocks.wal.run_until(u64::MAX);
    assert!(
        clocks.wal.wait_idle(GATE_WAIT) && clocks.wal.has_ended(),
        "the thread ends once it can"
    );
}

#[test]
fn wal_t9_an_open_over_a_killed_writers_log_copies_nothing_with_its_own_commits() {
    let root = Root::new();
    let clocks = Clocks::new();
    let ledger = root.open(&clocks, DAY_MS);
    clocks.round(0);
    root.ballast(8);
    append(&ledger);
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");

    // The start's open of the database: SQLite reads the whole log to index it, copies none of it,
    // and counts all of it as waiting.
    let killed = root.killed();
    let probe = killed.probe();
    let left = probe.log();
    assert_eq!(left.copied, 0, "all of it waits: {left:?}");
    assert!(left.frames >= 8 * FRAMES_PER_MIB, "8 MiB of it: {left:?}");
    let file_bytes = killed.database_bytes();
    assert_eq!(file_bytes, root.database_bytes(), "and none was copied");

    // The ledger's open commits records of its own (the owner that did not close, its tail).
    let clocks = Clocks::new();
    let ledger = killed.start(&clocks, DAY_MS);
    let opened = probe.log();
    assert!(
        opened.frames > left.frames,
        "the open committed: {left:?} {opened:?}"
    );
    append(&ledger);
    let appended = probe.log();
    assert_eq!(
        (opened.copied, appended.copied),
        (0, 0),
        "neither the open's commits nor the first append copied a frame"
    );
    assert_eq!(
        killed.database_bytes(),
        file_bytes,
        "they wrote only the log"
    );

    // The first round copies what the killed writer left.
    clocks.round(0);
    let log = probe.log();
    assert_eq!(log.copied, log.frames, "copied whole: {log:?}");
    assert!(killed.database_bytes() >= file_bytes + 8 * MIB);
    assert!(
        ledger.latest_sequence().expect("head") > head,
        "every record is there, and the open's own"
    );
    drop(probe);
    ledger.close().expect("close the writer");
}

/// The copy failed once, by `cause`, and gave the copying back: one record of the ledger and one
/// report for actingd, nothing latched.
fn assert_failed_once(ledger: &GlobalLedger, cause: LedgerCode) {
    let reports = ledger.take_storage_reports();
    let [failed] = reports.as_slice() else {
        panic!("one report: {reports:?}");
    };
    assert!(
        failed.outcome.is(LedgerCode::LedgerWalCheckpointFailed),
        "{failed:?}"
    );
    let causes = failed
        .outcome
        .causes()
        .iter()
        .map(|link| link.outcome().code().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(causes, [cause.as_str()], "{failed:?}");
    assert!(failed.developer.ends_with("restore=ok"), "{failed:?}");
    let edges = recorded(ledger, LedgerCode::LedgerWalCheckpointFailed);
    assert_eq!(
        edges.iter().map(|(edge, _)| *edge).collect::<Vec<_>>(),
        [Some(LedgerSegmentEdge::Started)],
        "{edges:?}"
    );
    assert!(ledger.scrub_finding().is_none(), "nothing latched");
}

/// The commits copy the log themselves, as SQLite does by default: the one after a reader's
/// snapshot copies all that waited behind it, and the ledger goes on.
fn assert_the_commits_copy(root: &Root, ledger: &GlobalLedger) {
    assert_eq!(root.commit_level(), 1_000, "SQLite's own default");
    let probe = root.probe();
    let snapshot = root.snapshot();
    root.ballast(8);
    let held = probe.log();
    assert!(held.copied < held.frames, "a reader holds it: {held:?}");
    snapshot.release();
    append(ledger);
    let log = probe.log();
    assert!(
        log.copied >= held.frames,
        "the commit copied what waited: {held:?} {log:?}"
    );
    append(ledger);
}

#[test]
fn wal_t10_a_copy_that_does_not_start_is_said_once_and_the_commits_go_on_copying() {
    let root = Root::new();
    let clocks = Clocks::new();
    let refused = LedgerWalSpawnFaultGate::arm(root.directory.path()).expect("the spawn fault");
    let ledger = root.open(&clocks, DAY_MS);
    drop(refused);
    assert_failed_once(&ledger, LedgerCode::WriterSpawnFailed);
    assert_the_commits_copy(&root, &ledger);
    ledger.close().expect("close the writer");
}

#[test]
fn wal_t11_a_copy_that_panics_is_said_once_and_gives_the_copying_back_to_the_commits() {
    let root = Root::new();
    let clocks = Clocks::new();
    let copy = FaultyClock::over(&clocks.wal);
    let wal = Arc::clone(&copy) as Arc<dyn LedgerScrubClock>;
    let ledger = root.start_with(&clocks, wal, DAY_MS, std::convert::identity);
    root.furnish(&ledger);
    clocks.round(0);
    assert_eq!(root.commit_level(), 0, "no commit copies beside the copy");

    copy.panics.store(true, Ordering::SeqCst);
    clocks.wal.run_until(ROUND_MS);
    assert!(
        clocks.wal.wait_idle(GATE_WAIT) && clocks.wal.has_ended(),
        "the thread ended in its second round"
    );
    assert_failed_once(&ledger, LedgerCode::WriterPanicked);
    assert_the_commits_copy(&root, &ledger);
    ledger.close().expect("close the writer");
}

/// SQLite copies a log in the order of the database's pages, so while one copy of new pages is
/// under way the database file is longer than before it and shorter than with all of them. A commit
/// that begins and returns between those two lengths waited for no copy: a commit that waits for
/// one always returns past the second.
#[test]
fn wal_t12_a_commit_begins_and_returns_while_the_background_copy_is_under_way() {
    const WAITING_MIB: u64 = 64;
    // Far more commits than fit beside one copy; they only bound a broken run.
    const COMMITS: u32 = 100_000;
    let root = Root::new();
    let clocks = Clocks::new();
    let ledger = root.open(&clocks, DAY_MS);
    clocks.round(0);

    // One round is enough unless the test's thread sleeps through its whole copy.
    let beside = (1..=8).any(|round| {
        root.ballast(WAITING_MIB);
        let before = root.database_bytes();
        let whole = before + WAITING_MIB * MIB;
        clocks.wal.run_until(round * ROUND_MS);
        let beside = (0..COMMITS)
            .take_while(|_| !clocks.wal.wait_idle(Duration::ZERO))
            .any(|_| {
                let began = root.database_bytes();
                append(&ledger);
                began > before && root.database_bytes() < whole
            });
        clocks.round(round);
        assert!(
            root.database_bytes() >= whole,
            "round {round} copied what waited"
        );
        beside
    });
    assert!(beside, "every commit waited for the copy beside it");
    assert!(
        ledger.take_storage_reports().is_empty(),
        "nothing to report"
    );
    ledger.close().expect("close the writer");
}

#[test]
fn wal_t13_a_log_that_goes_on_growing_over_its_limit_is_said_again_each_time_it_doubled() {
    let root = Root::new();
    let clocks = Clocks::new();
    let ledger = root.open(&clocks, DAY_MS);
    clocks.round(1);
    let snapshot = root.snapshot();
    root.ballast(4);
    let said_at = 2 + OVER_LIMIT_MS / ROUND_MS;
    clocks.round(said_at);
    let reports = ledger.take_storage_reports();
    let [started] = reports.as_slice() else {
        panic!("one start: {reports:?}");
    };
    let first = integer(&started.outcome, "actual_bytes").expect("the log's length");
    let first_mib = first.div_ceil(MIB);

    // Half as long again is not said; more than twice as long is, once, with its length.
    root.ballast(first_mib / 2);
    clocks.round(said_at + 1);
    assert!(
        ledger.take_storage_reports().is_empty(),
        "not twice as long yet"
    );
    root.ballast(first_mib);
    clocks.round(said_at + 3);
    let reports = ledger.take_storage_reports();
    let [again] = reports.as_slice() else {
        panic!("said once more: {reports:?}");
    };
    assert!(
        again.outcome.is(LedgerCode::LedgerWalOverLimit),
        "{again:?}"
    );
    assert_eq!(again.outcome.value("segment_edge"), None, "{again:?}");
    assert!(
        integer(&again.outcome, "actual_bytes").is_some_and(|bytes| bytes >= 2 * first),
        "{again:?}"
    );
    assert_eq!(
        integer(&again.outcome, "elapsed_ms"),
        Some(OVER_LIMIT_MS + 2 * ROUND_MS),
        "over its limit since the same round: {again:?}"
    );

    snapshot.release();
    clocks.round(said_at + 6);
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
            None,
            Some(LedgerSegmentEdge::Ended)
        ],
        "{edges:?}"
    );
    assert!(ledger.scrub_finding().is_none(), "nothing latched");
    ledger.close().expect("close the writer");
}
