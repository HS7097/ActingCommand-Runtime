// SPDX-License-Identifier: AGPL-3.0-only

//! How far the ledger's background check is (since 0.12.196, `contracts/ledger-observer.md` §15), the
//! host's part: a host opens its ledger with the scrub's progress, by
//! `ledger_observer.scrub_progress_interval_ms`; each start says in the daemon's log that it looks for
//! the scrub's newest record, then where the scrub stands; a restart goes on counting from the first
//! start; and the performance status shows it, to a request that asks for it alone (h1). Since 0.12.205
//! the scrub's check of a table takes its limits, its estimate and its warning from
//! `ledger_observer.scrub_table_check_*`, whose defaults are the scrub's own (h2).
//!
//! The scrub runs on a stepping clock whose Unix time the test chooses for each start, so nothing reads
//! the time or waits for it. `GATE_WAIT` only bounds a broken run.

use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, FactScalar, LedgerCheckPhase, RuntimeConfigManifest,
    RuntimePerformanceStatus,
};
use actingcommand_ledger::{
    LedgerCode, LedgerLocation, LedgerScrubClock, LedgerTableCheckLimits, SteppingScrubClock,
};
use actingcommand_runtime_database::{DatabaseCode, DatabaseLocation, RuntimeDatabase};
use std::sync::Mutex;

const GATE_WAIT: Duration = Duration::from_secs(60);
/// The Unix time of the first start.
const AT_MS: u64 = 1_752_147_200_000;
const HOUR_MS: u64 = 3_600_000;
/// `ledger_observer.scrub_progress_interval_ms`, its least value and not its default.
const RECORD_MS: u64 = 60_000;

/// A start as actingd makes one, with the scrub's record interval set and what `more` sets of the
/// `ledger_observer` section beside it.
fn manifest(more: Vec<(&str, FactScalar)>) -> RuntimeConfigManifest {
    let explicit = |(key, value): (&str, FactScalar)| ConfigParameter {
        key: format!("ledger_observer.{key}"),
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
        explicit((
            "scrub_progress_interval_ms",
            FactScalar::DurationMs(RECORD_MS),
        )),
    ];
    parameters.extend(more.into_iter().map(explicit));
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

/// A start whose scrub has read where it stands, with the line it said about that.
fn start(root: &TempDir, clock: &Arc<SteppingScrubClock>) -> (RuntimeHost, String) {
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        config(root)
            .with_config_manifest(manifest(Vec::new()))
            .with_daemon_reporter(log.clone())
            .with_ledger_wal_clock_for_test(SteppingScrubClock::new())
            .with_ledger_scrub_clock_for_test(Arc::clone(clock) as Arc<dyn LedgerScrubClock>),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    assert!(clock.wait_idle(GATE_WAIT), "the scrub waits for its pass");
    for _ in 0..2 {
        assert!(
            host.fatal_error().expect("health").is_none(),
            "nothing is latched"
        );
    }
    let said = log.storage.lock().expect("daemon log").clone();
    let [(searching, search), (outcome, developer)] = said.as_slice() else {
        panic!("two daemon lines for the open: {said:?}");
    };
    assert!(
        searching.is(LedgerCode::LedgerCheckProgress),
        "{searching:?}"
    );
    assert!(search.starts_with("at=search "), "{search}");
    assert!(outcome.is(LedgerCode::LedgerCheckProgress), "{outcome:?}");
    (host, developer.clone())
}

fn status(host: &RuntimeHost, operation: RuntimeOperation) -> RuntimePerformanceStatus {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let receipt = host
        .process_request_for_test(
            &runtime_request(&ids, operation),
            ConnectionId::new(1).expect("connection"),
        )
        .expect("a receipt");
    let Some(RuntimeResult::PerformanceStatus { status }) = receipt.result() else {
        panic!("a performance status: {receipt:?}");
    };
    status.validate().expect("the status keeps its shape rules");
    (**status).clone()
}

#[test]
fn scrub_h2_the_table_checks_keys_reach_the_scrub_and_their_defaults_are_its_own() {
    const MIB: u64 = 1_048_576;
    /// The default of `ledger_observer.scrub_pass_interval_ms`; a check due after an hour is due at the
    /// end of the third pass.
    const PASS_MS: u64 = 2_400_000;
    let limits = |manifest: &RuntimeConfigManifest| {
        let section = actingcommand_runtime_config::EffectiveConfig::from_manifest(manifest)
            .expect("every key is in the key table")
            .ledger_observer()
            .expect("the section in effect");
        crate::host::table_check_limits(&section)
    };
    assert_eq!(
        limits(&manifest(Vec::new())),
        LedgerTableCheckLimits::default()
    );

    let bytes = |mib: u64| FactScalar::Integer(i64::try_from(mib * MIB).expect("a size"));
    let set = manifest(vec![
        ("scrub_table_check_bytes_per_second", bytes(64)),
        ("scrub_table_check_burst_bytes", bytes(8)),
        (
            "scrub_table_check_memory_yield_milli",
            FactScalar::Integer(250),
        ),
        ("scrub_table_check_memory_yield_min_bytes", bytes(1_024)),
        ("scrub_table_check_memory_yield_max_bytes", bytes(4_096)),
        (
            "scrub_table_check_memory_resume_milli",
            FactScalar::Integer(1_500),
        ),
        (
            "scrub_table_check_estimate_window_ms",
            FactScalar::DurationMs(60_000),
        ),
        ("scrub_table_check_deferrals_warn", FactScalar::Integer(2)),
        (
            "scrub_whole_file_check_interval_ms",
            FactScalar::DurationMs(HOUR_MS),
        ),
    ]);
    assert_eq!(
        limits(&set),
        LedgerTableCheckLimits {
            bytes_per_second: 64 * MIB,
            burst_bytes: 8 * MIB,
            memory_yield_milli: 250,
            memory_yield_min_bytes: 1_024 * MIB,
            memory_yield_max_bytes: 4_096 * MIB,
            memory_resume_milli: 1_500,
        }
    );

    // A quarter of 8 GiB is available: the check yields at two passes' ends, which is a warning then.
    // No round of the log's copy runs, so its growth is not known, and the table would be begun.
    let root = TempDir::new().expect("tempdir");
    let clock = SteppingScrubClock::starting_at(AT_MS);
    clock.set_whole_file_memory(Ok((8_192 * MIB, 2_048 * MIB)));
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        config(&root)
            .with_config_manifest(set)
            .with_daemon_reporter(log.clone())
            .with_ledger_wal_clock_for_test(SteppingScrubClock::new())
            .with_ledger_scrub_clock_for_test(Arc::clone(&clock) as Arc<dyn LedgerScrubClock>),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    clock.run_until(4 * PASS_MS - 1);
    assert!(
        clock.wait_idle(GATE_WAIT),
        "the scrub waits for its fifth pass"
    );
    assert!(!clock.has_ended(), "the scrub goes on");
    for _ in 0..2 {
        assert!(
            host.fatal_error().expect("health").is_none(),
            "nothing is latched"
        );
    }
    let said = log.storage.lock().expect("daemon log").clone();
    let values = |code: LedgerCode, key: &str| -> Vec<Option<u64>> {
        said.iter()
            .filter(|(outcome, _)| outcome.is(code))
            .map(|(outcome, _)| outcome.value(key).and_then(serde_json::Value::as_u64))
            .collect()
    };
    assert_eq!(
        values(LedgerCode::LedgerCheckMemoryLow, "limit_bytes"),
        [Some(2_048 * MIB), Some(3_072 * MIB)],
        "the line it yields at, and the one it goes on at: {said:?}"
    );
    assert_eq!(
        values(LedgerCode::LedgerCheckTableDeferred, "count"),
        [Some(2)],
        "{said:?}"
    );
    assert_eq!(
        said.iter()
            .filter(|(_, developer)| developer
                == "at=estimate table=sqlite_schema estimate=unknown wal_growth=unmeasured")
            .count(),
        2,
        "{said:?}"
    );
    host.close().expect("the Runtime closes as usual");
}

#[test]
fn scrub_h1_a_restart_goes_on_counting_and_the_status_shows_it_to_a_request_that_asks() {
    let root = TempDir::new().expect("tempdir");
    let clock = SteppingScrubClock::starting_at(AT_MS);
    let (host, line) = start(&root, &clock);
    let never = format!("at=open checked_at_unix_ms=never unchecked_since_unix_ms={AT_MS} ");
    assert!(line.starts_with(&never), "{line}");
    assert_eq!(
        status(&host, RuntimeOperation::performance_status()).ledger_check,
        None,
        "a reader that did not ask gets the answer it knows"
    );
    let asking = RuntimeOperation::performance_status_with_ledger_check;
    let check = status(&host, asking())
        .ledger_check
        .expect("the check's status");
    assert_eq!(check.unchecked_since_unix_ms, Some(AT_MS));
    assert_eq!((check.checked_at_unix_ms, check.interrupted), (None, None));

    // The first pass ends; the progress is recorded once the configured interval is over.
    clock.run_until(RECORD_MS);
    assert!(clock.wait_idle(GATE_WAIT), "the scrub waits again");
    let check = status(&host, asking())
        .ledger_check
        .expect("the check's status");
    assert_eq!(check.phase, LedgerCheckPhase::Waiting);
    assert_eq!(check.rows_checked, check.rows_total);
    host.close().expect("the Runtime closes as usual");

    let clock = SteppingScrubClock::starting_at(AT_MS + HOUR_MS);
    let (host, line) = start(&root, &clock);
    assert!(line.starts_with(&never), "{line}");
    let check = status(&host, asking())
        .ledger_check
        .expect("the check's status");
    assert_eq!(
        check.unchecked_since_unix_ms,
        Some(AT_MS),
        "counted from the first start"
    );
    host.close().expect("the Runtime closes as usual");

    // The saved start is now more than a day ago. The first pass checks the tables.
    // As in wal_t7, introduce a NULL that only the structural check will find. The
    // final health poll in start() has already returned, and no poll follows it.
    let clock = SteppingScrubClock::starting_at(AT_MS + 25 * HOUR_MS);
    let (host, _) = start(&root, &clock);
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("state database");
    database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("fixture connection")
        .execute_batch(
            "CREATE TABLE fixture_checked (v INTEGER);
             INSERT INTO fixture_checked (v) VALUES (NULL);
             PRAGMA writable_schema = ON;
             UPDATE sqlite_schema SET sql = 'CREATE TABLE fixture_checked (v INTEGER NOT NULL)'
                 WHERE type = 'table' AND name = 'fixture_checked';
             PRAGMA writable_schema = OFF;",
        )
        .expect("damage the last table");
    drop(database);
    clock.run_until(HOUR_MS);
    assert!(clock.wait_idle(GATE_WAIT) && clock.has_ended());
    let error = host
        .close()
        .expect_err("the close delivers the missed finding");
    assert!(error.is_fatal());
    assert_eq!(
        error.operation(),
        crate::HostLocation::CloseGlobalLedger.as_str()
    );
    let outcome = error.daemon_outcome();
    assert!(outcome.is(RuntimeErrorCode::LedgerFailure));
    let [cause] = outcome.causes() else {
        panic!("the original cause behind the close: {outcome:?}");
    };
    assert!(*cause.relation() == actingcommand_contract::outcome::CauseRelation::CausedBy);
    let cause = cause.outcome();
    assert!(cause.is(DatabaseCode::StateDatabaseCorrupt));
    assert_eq!(
        cause.value("operation").and_then(serde_json::Value::as_str),
        Some(LedgerLocation::LedgerScrub.as_str())
    );
    let [native] = cause.causes() else {
        panic!("the table behind the finding: {cause:?}");
    };
    assert_eq!(
        native
            .outcome()
            .value("raw_text")
            .and_then(serde_json::Value::as_str),
        Some("table=fixture_checked; phase=scrub")
    );
}
