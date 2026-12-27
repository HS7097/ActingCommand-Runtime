// SPDX-License-Identifier: AGPL-3.0-only

//! How far the ledger's background check is (since 0.12.196, `contracts/ledger-observer.md` §15), the
//! host's part: a host opens its ledger with the scrub's progress, by
//! `ledger_observer.scrub_progress_interval_ms`; each start says in the daemon's log that it looks for
//! the scrub's newest record, then where the scrub stands; a restart goes on counting from the first
//! start; and the performance status shows it, to a request that asks for it alone.
//!
//! The scrub runs on a stepping clock whose Unix time the test chooses for each start, so nothing reads
//! the time or waits for it. `GATE_WAIT` only bounds a broken run.

use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, FactScalar, LedgerCheckPhase, RuntimeConfigManifest,
    RuntimePerformanceStatus,
};
use actingcommand_ledger::{LedgerCode, LedgerScrubClock, SteppingScrubClock};
use std::sync::Mutex;

const GATE_WAIT: Duration = Duration::from_secs(60);
/// The Unix time of the first start.
const AT_MS: u64 = 1_752_147_200_000;
const HOUR_MS: u64 = 3_600_000;
/// `ledger_observer.scrub_progress_interval_ms`, its least value and not its default.
const RECORD_MS: u64 = 60_000;

/// A start as actingd makes one, with the scrub's record interval set.
fn manifest() -> RuntimeConfigManifest {
    let mut parameters = vec![
        ConfigParameter {
            key: "bind_port".to_owned(),
            value: FactScalar::Integer(0),
            source: ConfigParameterSource::Default,
            settable: false,
        },
        ConfigParameter {
            key: "ledger_observer.scrub_progress_interval_ms".to_owned(),
            value: FactScalar::DurationMs(RECORD_MS),
            source: ConfigParameterSource::Explicit,
            settable: false,
        },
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

/// A start whose scrub has read where it stands, with the line it said about that.
fn start(root: &TempDir, clock: &Arc<SteppingScrubClock>) -> (RuntimeHost, String) {
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        config(root)
            .with_config_manifest(manifest())
            .with_daemon_reporter(log.clone())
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
}
