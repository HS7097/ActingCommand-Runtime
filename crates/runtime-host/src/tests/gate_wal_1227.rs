// SPDX-License-Identifier: AGPL-3.0-only

//! The production stop of 2026-12-27 (register §1.574; `contracts/ledger-observer.md` §15), the
//! host's part: a host opens its ledger with the write-ahead log's background copy, takes the log's
//! limit, the copy's interval and the time over the limit from `ledger_observer.*`, and hands what
//! the ledger's storage threads say to the daemon's log once, latching nothing.
//!
//! The copy runs on a stepping clock the test drives, so no wait follows the wall clock.
//! `GATE_WAIT` only bounds a broken run.

use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, FactScalar, RuntimeConfigManifest,
};
use actingcommand_ledger::{LedgerCode, LedgerScrubClock, SteppingScrubClock};
use actingcommand_runtime_database::{DatabaseLocation, RuntimeDatabase};
use std::sync::Mutex;

const GATE_WAIT: Duration = Duration::from_secs(60);
/// `ledger_observer.wal_limit_bytes`, its least value.
const LIMIT_BYTES: i64 = 16_777_216;
/// `ledger_observer.wal_checkpoint_interval_ms` and `ledger_observer.wal_over_limit_ms`, not their
/// defaults.
const ROUND_MS: u64 = 2_000;
const OVER_LIMIT_MS: u64 = 5_000;

/// A start as actingd makes one, with the log's three keys set.
fn manifest() -> RuntimeConfigManifest {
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
            FactScalar::Integer(LIMIT_BYTES),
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
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The daemon's log, as actingd's reporter writes it: what the ledger's storage threads said.
#[derive(Default)]
struct DaemonLog {
    storage: Mutex<Vec<(Outcome, String)>>,
}

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, _outcome: &Outcome) {}

    fn ledger_storage(&self, outcome: &Outcome, developer: &str) {
        self.storage
            .lock()
            .expect("daemon log")
            .push((outcome.clone(), developer.to_owned()));
    }
}

#[test]
fn wal_h1_a_log_over_the_configured_limit_is_one_daemon_line_and_the_runtime_keeps_running() {
    let root = TempDir::new().expect("tempdir");
    let clock = SteppingScrubClock::new();
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        config(&root)
            .with_config_manifest(manifest())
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
