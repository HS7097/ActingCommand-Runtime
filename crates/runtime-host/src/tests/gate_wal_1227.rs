// SPDX-License-Identifier: AGPL-3.0-only

//! The production stop of 2026-12-27 (register §1.574; `contracts/ledger-observer.md` §15), the
//! host's part: a host opens its ledger with the write-ahead log's background copy, takes the log's
//! limit, the copy's interval and the time over the limit from `ledger_observer.*`, and hands what
//! the ledger's storage threads say to the daemon's log once, latching nothing (h1); a copy its close
//! leaves behind is a daemon line too, and the Runtime closes as usual (h2). Since 0.12.200 the scrub's
//! whole-file check takes its own limit for the log from there (h3).
//!
//! The copy runs on a stepping clock the test drives, so no wait follows the wall clock.
//! `GATE_WAIT` only bounds a broken run.

use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, FactScalar, RuntimeConfigManifest,
};
use actingcommand_ledger::{LedgerCode, LedgerScrubClock, LedgerScrubStop, SteppingScrubClock};
use actingcommand_runtime_database::{DatabaseLocation, RuntimeDatabase};
use std::sync::Mutex;

const GATE_WAIT: Duration = Duration::from_secs(60);
/// `ledger_observer.wal_limit_bytes`, its least value.
const LIMIT_BYTES: i64 = 16_777_216;
/// `ledger_observer.wal_checkpoint_interval_ms` and `ledger_observer.wal_over_limit_ms`, not their
/// defaults.
const ROUND_MS: u64 = 2_000;
const OVER_LIMIT_MS: u64 = 5_000;
/// The default of `ledger_observer.close_timeout_ms`, and a read budget no read of h2 spends, both
/// on the writer's clock.
const CLOSE_BOUND_MS: u64 = 60_000;
const READ_BUDGET: Duration = Duration::from_secs(1);

/// A start as actingd makes one, with the log's three keys set and what `more` sets beside them.
fn manifest(limit_bytes: i64, more: Vec<(&str, FactScalar)>) -> RuntimeConfigManifest {
    let explicit = |key: &str, value: FactScalar| ConfigParameter {
        key: key.to_owned(),
        value,
        source: ConfigParameterSource::Explicit,
        settable: false,
    };
    let mut parameters = vec![
        ConfigParameter {
            key: "bind_port".to_owned(),
            value: FactScalar::Integer(0),
            source: ConfigParameterSource::Default,
            settable: false,
        },
        explicit(
            "ledger_observer.wal_limit_bytes",
            FactScalar::Integer(limit_bytes),
        ),
        explicit(
            "ledger_observer.wal_checkpoint_interval_ms",
            FactScalar::DurationMs(ROUND_MS),
        ),
        explicit(
            "ledger_observer.wal_over_limit_ms",
            FactScalar::DurationMs(OVER_LIMIT_MS),
        ),
    ];
    parameters.extend(more.into_iter().map(|(key, value)| explicit(key, value)));
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The daemon's log, as actingd's reporter writes it: what the ledger's storage threads said, but for
/// the lines of each open about the scrub's progress, which are another gate's (`gate_scrub_1227`).
#[derive(Default)]
struct DaemonLog {
    storage: Mutex<Vec<(Outcome, String)>>,
}

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, _outcome: &Outcome) {}

    fn ledger_storage(&self, outcome: &Outcome, developer: &str) {
        if outcome.is(LedgerCode::LedgerCheckProgress) {
            return;
        }
        self.storage
            .lock()
            .expect("daemon log")
            .push((outcome.clone(), developer.to_owned()));
    }
}

/// The background copy's clock for a thread that does not hear the close, as one whose disk does
/// not answer would not: the close bound passes on the writer's clock instead.
struct DeafClock {
    stepping: Arc<SteppingScrubClock>,
    writer_ms: Arc<AtomicU64>,
}

impl LedgerScrubClock for DeafClock {
    fn now_ms(&self) -> u64 {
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

#[test]
fn wal_h2_a_copy_the_close_leaves_behind_is_a_daemon_line_and_the_runtime_closes_as_usual() {
    let root = TempDir::new().expect("tempdir");
    let stepping = SteppingScrubClock::new();
    let writer_ms = Arc::new(AtomicU64::new(0));
    let deaf = DeafClock {
        stepping: Arc::clone(&stepping),
        writer_ms: Arc::clone(&writer_ms),
    };
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        config(&root)
            .with_daemon_reporter(log.clone())
            .with_ledger_read_budget_for_test(
                READ_BUDGET,
                Arc::new(move || writer_ms.load(Ordering::SeqCst)),
            )
            .with_ledger_wal_clock_for_test(Arc::new(deaf)),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    assert!(
        stepping.wait_idle(GATE_WAIT),
        "the copy waits for its rounds"
    );

    let (closed_tx, closed) = mpsc::channel();
    thread::spawn(move || {
        let _ = closed_tx.send(host.close());
    });
    closed
        .recv_timeout(GATE_WAIT)
        .expect("the close ends at its bound while the copy's thread does not")
        .expect("the Runtime closes as usual");
    assert!(!stepping.has_ended(), "the thread is left behind");
    let said = log.storage.lock().expect("daemon log").clone();
    let [(outcome, developer)] = said.as_slice() else {
        panic!("one daemon line: {said:?}");
    };
    assert!(outcome.is(LedgerCode::LedgerCloseTimeout), "{outcome:?}");
    assert_eq!(developer, "timeout_ms=60000 stage=ledger_wal_checkpoint");

    // Let go at last, the thread sees the stop and ends.
    stepping.run_until(u64::MAX);
    assert!(
        stepping.wait_idle(GATE_WAIT) && stepping.has_ended(),
        "the thread ends once it can"
    );
}

#[test]
fn wal_h1_a_log_over_the_configured_limit_is_one_daemon_line_and_the_runtime_keeps_running() {
    let root = TempDir::new().expect("tempdir");
    let clock = SteppingScrubClock::new();
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        config(&root)
            .with_config_manifest(manifest(LIMIT_BYTES, Vec::new()))
            .with_daemon_reporter(log.clone())
            .with_ledger_wal_clock_for_test(Arc::clone(&clock) as Arc<dyn LedgerScrubClock>),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    assert!(clock.wait_idle(GATE_WAIT), "the copy waits for its rounds");

    // A reader holds its snapshot while 20 MiB are committed beside the host.
    let reader = RuntimeDatabase::open_existing(root.path(), true).expect("a reader");
    let held = reader
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the reader's connection");
    held.execute_batch("BEGIN; SELECT COUNT(*) FROM ledger_events;")
        .expect("a long read begins");
    {
        let writer = RuntimeDatabase::open_existing(root.path(), false).expect("a writer");
        writer
            .connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("the writer's connection")
            .execute_batch(
                "CREATE TABLE fixture_ballast (data BLOB NOT NULL);
                 INSERT INTO fixture_ballast (data) VALUES (randomblob(20971520));",
            )
            .expect("20 MiB in the log");
    }

    // Rounds at 0, 2 000 and 4 000 ms: over its limit, not yet for the configured time.
    clock.run_until(2 * ROUND_MS);
    assert!(clock.wait_idle(GATE_WAIT), "the third round ends");
    assert!(host.fatal_error().expect("health").is_none());
    assert!(
        log.storage.lock().expect("daemon log").is_empty(),
        "nothing said yet"
    );

    clock.run_until(4 * ROUND_MS);
    assert!(clock.wait_idle(GATE_WAIT), "the fifth round ends");
    for _ in 0..2 {
        assert!(
            host.fatal_error().expect("health").is_none(),
            "nothing is latched"
        );
    }
    assert!(
        !host.is_shutdown_requested().expect("shutdown state"),
        "the Runtime keeps running"
    );
    let said = log.storage.lock().expect("daemon log").clone();
    let [(outcome, developer)] = said.as_slice() else {
        panic!("the daemon's log has it exactly once: {said:?}");
    };
    assert!(outcome.is(LedgerCode::LedgerWalOverLimit), "{outcome:?}");
    assert_eq!(
        outcome
            .value("limit_bytes")
            .and_then(serde_json::Value::as_i64),
        Some(LIMIT_BYTES),
        "{outcome:?}"
    );
    assert_eq!(
        outcome
            .value("elapsed_ms")
            .and_then(serde_json::Value::as_u64),
        Some(3 * ROUND_MS),
        "the first round past the configured time: {outcome:?}"
    );
    assert!(
        developer.starts_with("segment_edge=started wal_bytes="),
        "{developer}"
    );

    held.execute_batch("COMMIT").expect("end the long read");
    drop(held);
    drop(reader);
    host.close().expect("the Runtime closes as usual");
}

/// No round of the copy runs, so the log's file is measured: whatever else reads the database beside
/// the check, its length alone decides.
#[test]
fn wal_h3_a_tables_check_gives_way_at_its_own_configured_limit_in_one_daemon_line() {
    const MIB: i64 = 1_048_576;
    /// More than a start writes to the log, and twice that while a table is read.
    const ORDINARY_BYTES: i64 = 32 * MIB;
    const CHECK_BYTES: i64 = 64 * MIB;
    /// The default of `ledger_observer.scrub_pass_interval_ms`; the check is due after an hour, so at
    /// the end of the third pass.
    const PASS_MS: u64 = 2_400_000;
    let root = TempDir::new().expect("tempdir");
    let scrub = SteppingScrubClock::starting_at(1_752_147_200_000);
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        config(&root)
            .with_config_manifest(manifest(
                ORDINARY_BYTES,
                vec![
                    (
                        "ledger_observer.scrub_whole_file_check_interval_ms",
                        FactScalar::DurationMs(3_600_000),
                    ),
                    (
                        "ledger_observer.scrub_whole_file_check_wal_limit_bytes",
                        FactScalar::Integer(CHECK_BYTES),
                    ),
                ],
            ))
            .with_daemon_reporter(log.clone())
            .with_ledger_wal_clock_for_test(SteppingScrubClock::new())
            .with_ledger_scrub_clock_for_test(Arc::clone(&scrub) as Arc<dyn LedgerScrubClock>),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    assert!(scrub.wait_idle(GATE_WAIT), "the scrub waits for its pass");
    let writer = RuntimeDatabase::open_existing(root.path(), false).expect("a writer");
    let write = |sql: &str| {
        writer
            .connection(DatabaseLocation::OpenExistingDatabase.location())
            .expect("the writer's connection")
            .execute_batch(sql)
            .expect("write beside the host");
    };
    write(
        "CREATE TABLE fixture_ballast (data BLOB NOT NULL);
         CREATE TABLE fixture_rows (v INTEGER NOT NULL);
         INSERT INTO fixture_rows (v) WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 5000) SELECT v FROM n;",
    );

    // 72 MiB are committed while the check reads the last table.
    scrub.hold_whole_file_check_at(Some("fixture_rows"));
    scrub.run_until(3 * PASS_MS - 1);
    assert!(
        scrub.wait_whole_file_check_held(GATE_WAIT),
        "the third pass ends with the check"
    );
    write("INSERT INTO fixture_ballast (data) VALUES (randomblob(75497472));");
    scrub.hold_whole_file_check_at(None);
    assert!(scrub.wait_idle(GATE_WAIT), "the scrub waits again");
    assert!(!scrub.has_ended(), "the scrub goes on");
    for _ in 0..2 {
        assert!(
            host.fatal_error().expect("health").is_none(),
            "nothing is latched"
        );
    }
    let said = log.storage.lock().expect("daemon log").clone();
    let [(outcome, developer)] = said.as_slice() else {
        panic!("one daemon line: {said:?}");
    };
    assert!(
        outcome.is(LedgerCode::LedgerWholeFileCheckStopped),
        "{outcome:?}"
    );
    assert_eq!(
        outcome
            .value("limit_bytes")
            .and_then(serde_json::Value::as_i64),
        Some(CHECK_BYTES),
        "{outcome:?}"
    );
    assert!(developer.contains(" table=fixture_rows "), "{developer}");
    drop(writer);
    host.close().expect("the Runtime closes as usual");
}
