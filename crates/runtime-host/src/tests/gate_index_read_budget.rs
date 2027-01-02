// SPDX-License-Identifier: AGPL-3.0-only

// A Runtime's start and the ledger's read budget, past the load of the facts (since 0.12.206;
// `contracts/ledger-observer.md` §11.5, "The read budget"; that load is `gate_fact_load_budget`'s, the
// index read by itself the ledger crate's `gate_index_read`).
// - (h1) With a value record each of more pairs than a read visits between two looks at its clock, a
//   start past the budget that takes the pairs' break-ins from them (it seeds: nothing else holds them)
//   and one that loads them both start, with the decision memory of a start within the budget; and in
//   none of the three does one command read as many records as there are pairs. (Red when one command
//   reads all rows: the starts past the budget fail with `ledger_read_budget_exceeded`, and where no
//   budget stops that command it reads them all.) The one that seeds also names the policy host as the
//   step of its largest read. (Red when a start counts that step's reads as another's. It says nothing
//   of the pairs: the largest read there is a full page of the look for planning signals, 256 records of
//   any type; no step before it reads as many.)
// - (h2) With history pages of more events than that (`ledger_observer.history_page_rows` 512), and as
//   many workbench facts to rebuild, a start within the budget reads at least as many events in one
//   command as there are facts (red when the setting does not reach the pages, which then have 256 at
//   most), and one past the budget starts and has the newest of them. (Red when a page the budget
//   stopped is not read again with half as many events: the start fails.)
//
// Past the budget is a clock that moves 1 ms each time it is read, under a budget of 1 ms, so that every
// look at it finds the budget spent; within it is a clock that stands. The Runtime's own clock is the
// test's. Nothing sleeps.

use super::gate_rl1c_fix2::Appender;
use super::*;
use crate::policy_control::PolicyValueRecord;
use crate::recovery_timing::RecoveryStep;
use actingcommand_contract::{
    AuditInput, ConfigParameter, ConfigParameterSource, EventLinksDraft, EventOrigin, FactScalar,
    PolicyBreakInRecord, PolicyControlStateRecord, PolicyPayloadDraft, RuntimeConfigManifest,
    RuntimeFactScope, StartReportTaggedState,
};
use actingcommand_ledger::LedgerMonotonicClock;
use std::cell::Cell;

/// More records than a read visits between two looks at its clock (`READ_BUDGET_CHECK_ROWS` of the
/// ledger, 256), and than any page of a start has unless it is set (256 at most): the pairs of (h1) and
/// the facts of (h2).
const PAIRS: usize = 300;
const FACTS: u64 = 300;
/// The history page of (h2): more events than [`FACTS`].
const PAGE_ROWS: i64 = 512;
const BUDGET: Duration = Duration::from_millis(1);
/// The workbench key of (h2): a neutral fixture word.
const FACT_KEY: &str = "task.fixture-filler.attempts";

fn past_the_budget(config: RuntimeHostConfig) -> RuntimeHostConfig {
    let now_ms = AtomicU64::new(0);
    let moving: LedgerMonotonicClock = Arc::new(move || now_ms.fetch_add(1, Ordering::SeqCst));
    config.with_ledger_read_budget_for_test(BUDGET, moving)
}

fn within_the_budget(config: RuntimeHostConfig) -> RuntimeHostConfig {
    config.with_ledger_read_budget_for_test(BUDGET, Arc::new(|| 0_u64))
}

/// A state root and the application its starts have.
struct Root {
    dir: TempDir,
    instance: InstanceId,
    now_unix_ms: Cell<u64>,
}

impl Root {
    /// A root whose first start is over: it wrote no marker of the seeding, so the next one seeds.
    fn new() -> Self {
        let root = Self {
            dir: TempDir::new().expect("the state root"),
            instance: instance_id(),
            now_unix_ms: Cell::new(POLICY_NOW_UNIX_MS),
        };
        root.start(|config| config)
            .close()
            .expect("close the first start");
        root
    }

    /// A start, a minute after the last one or the last record appended.
    fn start(&self, settings: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig) -> RuntimeHost {
        let clock = Arc::new(ManualRuntimeClock::new(self.tick(60_000), 0));
        let host = RuntimeHost::start(
            settings(config(&self.dir)).with_runtime_clock(clock),
            Arc::new(FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                self.instance,
                Arc::new(FakeState::default()),
            )),
        )
        .expect("the Runtime starts");
        assert!(host.fatal_error().expect("runtime health").is_none());
        host
    }

    fn tick(&self, by_ms: u64) -> u64 {
        let now = self.now_unix_ms.get() + by_ms;
        self.now_unix_ms.set(now);
        now
    }
}

/// How the start of `host` restored the decision memory, as its start report says.
fn tagged_start(host: &RuntimeHost) -> Option<StartReportTaggedState> {
    let mut client = TestClient::connect(host);
    let request = client.request(RuntimeOperation::start_report());
    let receipt = client.send(&request);
    let Some(RuntimeResult::StartReport { report }) = receipt.result() else {
        panic!("expected the start report: {receipt:?}");
    };
    report.tagged_state
}

fn decision_memory(host: &RuntimeHost) -> BTreeMap<String, PolicyValueRecord> {
    host.decision_memory_for_test()
        .expect("the decision memory")
        .0
}

/// No command of the writer read as many records as there are pairs while the start of `host` recovered:
/// the pairs' records came in batches, whatever the budget would have let one command read.
fn assert_read_in_batches(host: &RuntimeHost) {
    let recovery = host.startup_recovery_for_test();
    assert!(
        recovery.writer.largest_read_events < PAIRS as u64,
        "{recovery}"
    );
}

/// The value record of the pair `pair`, whose break-in alone it holds: a start that seeds replays the
/// dispatch records, which hold none, and takes it from here.
fn value_record(pair: usize) -> PolicyControlStateRecord {
    PolicyControlStateRecord {
        instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        task_id: format!("fixture.pair.{pair:03}"),
        daily_counts: Vec::new(),
        window_counts: 0,
        window_runtime_ms: 0,
        active_window: None,
        failure_streak: None,
        retry_round: None,
        dispatch_clock: None,
        condition_reruns: None,
        failure_settled: None,
        dispatches: Vec::new(),
        break_in: Some(PolicyBreakInRecord {
            content_hash: format!("{pair:012x}"),
            runs: 1,
            first_settled_at_unix_ms: POLICY_NOW_UNIX_MS,
        }),
    }
}

#[test]
fn ir_h1_a_runtime_seeds_and_loads_more_pairs_than_one_read_visits_past_the_read_budget() {
    let root = Root::new();
    let appender = Appender::open(&root.dir);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    for pair in 0..PAIRS {
        appender.append(
            root.tick(1),
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default()
                .with_request_id(ids.mint_request_id().expect("request id"))
                .with_correlation_id(ids.mint_correlation_id().expect("correlation id"))
                .with_action_id(ids.mint_action_id().expect("action id")),
            PolicyPayloadDraft::control_state_recorded(value_record(pair), AuditInput::new())
                .into(),
        );
    }
    appender.close();

    // It takes the break-ins from the records the rows name, and writes each pair's record again.
    let seeding = root.start(past_the_budget);
    let seeded = decision_memory(&seeding);
    assert_read_in_batches(&seeding);
    assert_eq!(
        seeding.startup_recovery_for_test().largest_read_step,
        Some(RecoveryStep::PolicyHost)
    );
    seeding.close().expect("close the seeding start");

    let loading = root.start(within_the_budget);
    assert_eq!(
        tagged_start(&loading),
        Some(StartReportTaggedState::Load),
        "the start before it seeded"
    );
    let within = decision_memory(&loading);
    assert_read_in_batches(&loading);
    loading.close().expect("close the start within the budget");
    let expected = (0..PAIRS)
        .map(|pair| {
            let record = PolicyValueRecord::Control(Box::new(value_record(pair)));
            (record.index_key(), record)
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(within, expected);
    assert_eq!(seeded, within);

    let loading = root.start(past_the_budget);
    assert_eq!(decision_memory(&loading), within);
    assert_read_in_batches(&loading);
    loading.close().expect("close the start past the budget");
}

/// A start as actingd makes one, with `ledger_observer.history_page_rows` set.
fn with_long_pages(config: RuntimeHostConfig) -> RuntimeHostConfig {
    let parameter = |key: &str, value: i64, source: ConfigParameterSource| ConfigParameter {
        key: key.to_owned(),
        value: FactScalar::Integer(value),
        source,
        settable: false,
    };
    let mut parameters = vec![
        parameter("bind_port", 0, ConfigParameterSource::Default),
        parameter(
            "ledger_observer.history_page_rows",
            PAGE_ROWS,
            ConfigParameterSource::Explicit,
        ),
    ];
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    config.with_config_manifest(RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    })
}

#[test]
fn ir_h2_a_runtime_with_long_history_pages_starts_past_the_read_budget() {
    let root = Root::new();
    let appender = Appender::open(&root.dir);
    for count in 1..=FACTS {
        let count = i64::try_from(count).expect("a count");
        appender.fact(root.tick(1), FACT_KEY, ContractFactValue::Integer(count));
    }
    appender.close();

    // Within the budget no page is cut, so the first page of the facts has at least as many events as
    // there are facts. A page the setting did not reach has 256 at most.
    let uncut = root.start(|config| within_the_budget(with_long_pages(config)));
    let recovery = uncut.startup_recovery_for_test();
    assert!(
        recovery.writer.largest_read_events >= FACTS,
        "no page of more than 256 events: {recovery}"
    );
    uncut.close().expect("close the start within the budget");

    let _ = RuntimeHost::take_last_runtime_fact_replay_for_test();
    let host = root.start(|config| past_the_budget(with_long_pages(config)));
    let (_, read) =
        RuntimeHost::take_last_runtime_fact_replay_for_test().expect("the start read the facts");
    assert!(
        read as u64 >= FACTS,
        "setup: {read} events in all its pages together"
    );
    let newest = host
        .runtime_fact_snapshot()
        .expect("the workbench facts")
        .records
        .into_iter()
        .find(|record| record.scope == RuntimeFactScope::Runtime && record.key == FACT_KEY)
        .map(|record| record.value);
    assert_eq!(
        newest,
        Some(ContractFactValue::Integer(
            i64::try_from(FACTS).expect("a count")
        ))
    );
    host.close().expect("close the Runtime");
}
