// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4a-3 (the owner's plan for v1.0.0; the coordinator's rulings of 12-26;
// `contracts/instance-fact-store.md`, "Projection into the evaluation"; `contracts/resource-readings.md`,
// "Bookings"): the host gives an evaluation, and the admission of its intents, the resource books of
// the instances whose `scheduling.resource_book.enabled` is on.
//
// - What a row says of its key (`crate::resource_booking`): the states the evaluation is given, and
//   which keys wait for a reading once a write failed or the switch was turned off.
// - End to end, on a manual Runtime clock and two instances: with the switch off (the default) no book
//   is read and nothing differs; with it on a run goes on without a reading, a booking since the
//   evaluation refuses that instance's intent alone, a stopped row is read once, a drifted one is
//   not, a write that failed counts as a stop, a book that cannot be read costs its own instance
//   alone, the views answer the records, and a restart reads each booked key once.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock but the
// manual one; the fake device's frames carry it too.

use super::gate_384_d2s4::{
    READ_KEY, TerminalReadings, admit_refresh, intent_of, recognition_package,
};
use super::gate_522_book_b2::{
    KEY_A, KEY_C, NOW_MS, START_MS, base, event_text, in_force, policy_package, policy_reading,
    stopped, stored_book, warnings_of, write_rows,
};
use super::*;
use crate::resource_booking::{BookBase, awaits_reading, row_state};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, ResourceBookEndReason,
    ResourceBookRow, ResourceBookState, RuntimeConfigManifest, SchedulingPauseMode,
    SchedulingPauseReason, SchedulingPauseScope,
};
use actingcommand_policy::{
    EligibilityState, FACT_REFRESH_TASK_ID, GivenBookState, PolicyEvaluation, TaskDecision,
};
use actingcommand_runtime_config::scheduling::RESOURCE_BOOK_ENABLED;
use serde_json::{Value, json};
use std::cell::Cell;

// Workflow #522 BOOK-B5-1: what a view of the pools says of the books, on this module's bench.
#[path = "gate_522_book_b5.rs"]
mod gate_522_book_b5;

// Workflow #522 BOOK-B5-3: which holdings of the goal page's needs came from the books, on it too.
#[path = "gate_goal_page_book.rs"]
mod gate_goal_page_book;

// Workflow #522 BOOK-B4b-4b: a row that stands for nothing any more since an instance was evaluated, on it
// too.
#[path = "gate_522_book_b4b4b_refusal.rs"]
mod gate_522_book_b4b4b_refusal;

const HOUR_MS: u64 = 3_600_000;
const A: &str = POLICY_INSTANCE_ALIAS;
const B: &str = POLICY_INSTANCE_ALIAS_B;
const TASK_A: &str = "fixture.observe";
const TASK_B: &str = "fixture.observe-b";
const UNWRITTEN: &str = "resource_book_unwritten";
/// The recognition maintenance package of A in a bench's root, for the bench that has one.
const READER: &str = "recognition.zip";

// ---- What a row says of its key. ----

// A row in force on the key's record gives its booked value, and to the gates what the record holds
// less the losses booked (95 read by an adjustment since the 100 it opened on, 50 lost, 20 gained: 70
// booked, 50 to spend). One that stopped and one whose record holds no amount give a key not known. A
// row on another record, one no run booked on, a held one and one that ended `drift` say nothing: the
// record is read as it is.
#[test]
fn book_b4a3_p1_what_a_row_says_of_its_key() {
    let based_at = START_MS + 10;
    let as_of = NOW_MS - 9;
    let live = in_force(
        "event-a",
        100,
        based_at,
        20,
        50,
        3,
        ("run-1", "run-3"),
        as_of,
    );
    let unbooked = in_force("event-a", 100, based_at, 0, 0, 0, ("", ""), as_of);
    let ended = |row: &ResourceBookRow, reason| {
        stopped(row, ResourceBookState::Ended, reason, Some("run-4"))
    };
    let held = stopped(
        &live,
        ResourceBookState::Held,
        ResourceBookEndReason::Drift,
        Some("event-r"),
    );
    let record = base("event-a", 95, based_at);
    let no_amount = BookBase {
        value: None,
        ..record.clone()
    };
    let booked = Some(GivenBookState::InForce {
        value: 70,
        spendable: 50,
        as_of_unix_ms: as_of,
    });
    let unknown = Some(GivenBookState::Stopped {
        as_of_unix_ms: as_of,
    });
    for (case, row, on, expected) in [
        ("in force", live.clone(), &record, booked),
        ("no amount", live.clone(), &no_amount, unknown),
        (
            "stopped",
            ended(&live, ResourceBookEndReason::RunUnbooked),
            &record,
            unknown,
        ),
        (
            "stopped by a start",
            ended(&live, ResourceBookEndReason::Restart),
            &record,
            unknown,
        ),
        (
            "drifted",
            ended(&live, ResourceBookEndReason::Drift),
            &record,
            None,
        ),
        ("held", held.clone(), &record, None),
        (
            "no run booked on it",
            ended(&unbooked, ResourceBookEndReason::RunUnbooked),
            &record,
            None,
        ),
        (
            "another record",
            live.clone(),
            &base("event-r", 95, based_at + 1),
            None,
        ),
    ] {
        assert_eq!(row_state(&row, on), expected, "{case}");
    }

    // A write of the book failed, or the switch was turned off, at `since`: the key waits while its
    // record is the one the row rests on, or a run's write the row did not follow, and has not
    // expired. A real reading ends the wait.
    let expires_at = based_at + HOUR_MS;
    let written = BookBase {
        reading: false,
        ..base("event-w", 90, based_at + 5)
    };
    for (case, row, on, since, now, waits) in [
        (
            "the row's record",
            live.clone(),
            &record,
            based_at,
            NOW_MS,
            true,
        ),
        (
            "at its record's expiry",
            live.clone(),
            &record,
            based_at,
            expires_at,
            true,
        ),
        (
            "past it",
            live.clone(),
            &record,
            based_at,
            expires_at + 1,
            false,
        ),
        (
            "based on a later reading",
            live.clone(),
            &record,
            based_at - 1,
            NOW_MS,
            false,
        ),
        ("held", held, &record, based_at, NOW_MS, false),
        (
            "a run's write",
            live.clone(),
            &written,
            based_at,
            NOW_MS,
            true,
        ),
        (
            "a reading since",
            live.clone(),
            &base("event-r", 90, based_at + 5),
            based_at,
            NOW_MS,
            false,
        ),
        (
            "drifted",
            ended(&live, ResourceBookEndReason::Drift),
            &record,
            based_at,
            NOW_MS,
            false,
        ),
    ] {
        assert_eq!(awaits_reading(&row, on, since, now), waits, "{case}");
    }
}

// ---- End to end. ----

// The fixture catalog of A's task and B's, each due while `key` of its own instance, read within the
// hour, compares so with 50. A's task produces A's pool of `key`, a `ledger_fact` that does not
// regenerate. The activity windows are open all day and pace nothing.
fn sources(key: &str, comparison: &str) -> CatalogSources {
    let mut sources = pending_policy_sources(1);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("tasks JSON");
    for (index, alias) in [A, B].into_iter().enumerate() {
        tasks["tasks"][index]["trigger"] = json!({
            "kind": "fact",
            "scope": {"kind": "instance", "instance_id": alias},
            "fact_key": key,
            "comparison": comparison,
            "value": {"type": "integer", "value": 50},
            "max_age_ms": HOUR_MS
        });
    }
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("tasks bytes");
    let mut pools: Value = serde_json::from_slice(&sources.pools.bytes).expect("pools JSON");
    pools["pools"][0]["observation"] = json!({"kind": "fact", "fact_key": key});
    pools["pools"][0]["value_source"] =
        json!({"kind": "ledger_fact", "minimum_confidence_milli": 900});
    pools["pools"][0]["projection"] = json!({"kind": "none"});
    sources.pools.bytes = serde_json::to_vec_pretty(&pools).expect("pools bytes");
    let mut activity: Value =
        serde_json::from_slice(&sources.activity.bytes).expect("activity JSON");
    activity["profiles"][0]["windows"] = json!([{
        "weekdays": [1, 2, 3, 4, 5, 6, 7],
        "utc_offset_minutes": 0,
        "start_minute_of_day": 0,
        "end_minute_of_day": 0
    }]);
    activity["profiles"][0]["minimum_interval_ms"] = json!(1);
    activity["profiles"][0]["maximum_interval_ms"] = json!(1);
    sources.activity.bytes = serde_json::to_vec_pretty(&activity).expect("activity bytes");
    sources
}

/// The two instances on one manual Runtime clock, A's fake device showing `home` (red) until its
/// input count passes `inputs`, then `done` (white), each capture a millisecond on.
struct Bench {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    ids: [InstanceId; 2],
    state: Arc<FakeState>,
    inputs: Arc<AtomicUsize>,
    approved: Cell<bool>,
    writes: Cell<u32>,
    on: Vec<&'static str>,
    /// Whether the instances are device fakes rather than the fixture simulation, which refuses a
    /// client's pause, lease and input (`fixture_execution_scope_forbidden`).
    physical: bool,
    host: RuntimeHost,
}

impl Bench {
    // A bench of `catalog` whose switch is on for the instances `on`, written in the configuration.
    fn new(catalog: &CatalogSources, on: &[&'static str]) -> Self {
        Self::of(catalog, on, None, false)
    }

    // [`Self::new`] on device fakes, for what a client does to an instance outside a run.
    fn physical(catalog: &CatalogSources, on: &[&'static str]) -> Self {
        Self::of(catalog, on, None, true)
    }

    // [`Self::new`] with `reader` A's recognition maintenance package, on device fakes if `physical`.
    fn of(
        catalog: &CatalogSources,
        on: &[&'static str],
        reader: Option<&[u8]>,
        physical: bool,
    ) -> Self {
        let root = TempDir::new().expect("tempdir");
        if let Some(reader) = reader {
            fs::write(root.path().join(READER), reader).expect("write the recognition package");
        }
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let state = Arc::new(FakeState::default());
        *state.capture_clock.lock().expect("capture clock") = Some(Arc::clone(&clock));
        let inputs = Arc::new(AtomicUsize::new(0));
        let (seen, captures) = (Arc::clone(&inputs), Arc::clone(&clock));
        *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
            move |_capture: usize, count: usize| -> Vec<(usize, [u8; 3])> {
                captures.advance(1);
                let home = count <= seen.load(Ordering::Acquire);
                vec![(0, if home { [255, 0, 0] } else { [255, 255, 255] })]
            },
        ));
        let ids = [instance_id(), instance_id()];
        let host = Self::start(&root, &clock, ids, &state, on, physical);
        host.activate_policy_catalog(catalog)
            .expect("the fixture catalog");
        Self {
            root,
            clock,
            ids,
            state,
            inputs,
            approved: Cell::new(false),
            writes: Cell::new(0),
            on: on.to_vec(),
            physical,
            host,
        }
    }

    fn start(
        root: &TempDir,
        clock: &Arc<ManualRuntimeClock>,
        ids: [InstanceId; 2],
        state: &Arc<FakeState>,
        on: &[&'static str],
        physical: bool,
    ) -> RuntimeHost {
        // Workflow #522 BOOK-B4b-4b: with each instance's second switch, off: a start's configuration
        // names every key, and an instruction sets none it lacks.
        let mut parameters = [A, B]
            .into_iter()
            .zip(ids)
            .flat_map(|(alias, id)| {
                let of = crate::failure_identity::identifier_text(&id);
                let spending = actingcommand_runtime_config::scheduling::RESOURCE_BOOK_SPENDING;
                [
                    (switch_of(id), on.contains(&alias)),
                    (
                        actingcommand_runtime_config::instance_key(&of, spending),
                        false,
                    ),
                ]
            })
            .map(|(key, on)| ConfigParameter {
                key,
                value: FactScalar::Boolean(on),
                source: ConfigParameterSource::Explicit,
                settable: false,
            })
            .collect::<Vec<_>>();
        actingcommand_runtime_config::annotate_settable(&mut parameters)
            .expect("the switch is in the key table");
        let mut configured = config(root)
            .with_policy_inputs(PolicyInputSnapshot::new(
                pending_policy_facts(),
                Self::resources(),
            ))
            .with_runtime_clock(clock.clone())
            .with_config_manifest(RuntimeConfigManifest {
                subsystems: Vec::new(),
                parameters,
            })
            // No tick of the wall clock records anything here: `book_b5_e4` holds what two hosts
            // recorded equal, however long a busy machine takes over either.
            .with_performance_ticks_held_for_test();
        let reader = root.path().join(READER);
        if reader.exists() {
            configured =
                configured.with_recognition_packages(BTreeMap::from([(A.to_owned(), reader)]));
        }
        let provider = FakeProvider::from_entries([
            (A.to_owned(), ids[0], Arc::clone(state)),
            (B.to_owned(), ids[1], Arc::new(FakeState::default())),
        ])
        .with_vision_provider(Arc::new(TerminalReadings));
        let provider = if physical {
            provider
        } else {
            provider.fixture_simulation()
        };
        RuntimeHost::start(configured, Arc::new(provider)).expect("the two-instance host")
    }

    // The same root, instances and clock under another start of the Runtime.
    fn restarted(self) -> Self {
        let Self {
            root,
            clock,
            ids,
            state,
            inputs,
            approved,
            writes,
            on,
            physical,
            host,
        } = self;
        host.close().expect("close the first host");
        clock.advance(1_000);
        let host = Self::start(&root, &clock, ids, &state, &on, physical);
        Self {
            root,
            clock,
            ids,
            state,
            inputs,
            approved,
            writes,
            on,
            physical,
            host,
        }
    }

    // The configured resources: the hosts alone, since the pool reads a `ledger_fact`.
    fn resources() -> EvaluationResources {
        EvaluationResources {
            pools: Vec::new(),
            ..pending_policy_resources()
        }
    }

    fn now(&self) -> u64 {
        self.clock.sample().expect("the manual clock").unix_ms
    }

    fn advance(&self, ms: u64) -> u64 {
        self.clock.advance(ms);
        self.now()
    }

    // `policy_package` in the bench's root: with `books`, a gain of 5 of `resource.neutral_a` a run.
    fn package(&self, name: &str, books: bool) -> PathBuf {
        let path = self.root.path().join(format!("{name}.zip"));
        fs::write(
            &path,
            policy_package(&format!("neutral.book.{name}"), false, books),
        )
        .expect("write the package");
        path
    }

    // A real reading of `key` of `alias` holding `value`, published now: its event's text.
    fn read(&self, alias: &str, key: &str, value: i64) -> String {
        let at = self.now();
        let of = if alias == A { "a" } else { "b" };
        let event = self
            .host
            .publish_fact(FactRecord {
                scope: FactScope::Instance {
                    instance_id: alias.to_owned(),
                },
                source_snapshot_id: format!(
                    "run:run_fixture/frame:frm_fixture/{of}_{}_at_{at}",
                    key.replace('.', "_")
                ),
                ..policy_reading(key, value, at)
            })
            .expect("a reading is published");
        event_text(&event)
    }

    // The Runtime's write of `row` as `key`'s on `alias`'s book.
    fn book(&self, alias: &str, key: &str, row: &ResourceBookRow) {
        self.writes.set(self.writes.get() + 1);
        write_rows(
            &self.host,
            alias,
            &format!("run-w{}", self.writes.get()),
            &[(key, row.clone())],
        );
    }

    fn row(&self, alias: &str, key: &str) -> ResourceBookRow {
        stored_book(&self.host, alias)
            .row(key)
            .cloned()
            .expect("the key's row")
    }

    // What A's record of `key` holds.
    fn record(&self, key: &str) -> Option<i64> {
        self.host
            .instance_fact_snapshot(InstanceFactContext {
                instance_id: A.to_owned(),
                server_id: "fixture-server-a".to_owned(),
                game_id: "fixture-game-a".to_owned(),
            })
            .expect("the instance's facts")
            .records
            .into_iter()
            .find(|record| record.key == key)
            .and_then(|record| match record.content {
                FactContent::Inline {
                    value: ContractFactValue::Integer(value),
                } => Some(value),
                _ => None,
            })
    }

    fn book_reads(&self) -> usize {
        self.host
            .given_book_reads_for_test()
            .expect("the reads of the books")
    }

    // One policy cycle now.
    fn evaluate(&self) -> PolicyEvaluation {
        let at = self.now();
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &pending_policy_facts(),
                &Self::resources(),
                EvaluationTime {
                    unix_ms: at,
                    monotonic_ms: at,
                },
                7,
                PolicyTrigger::Recovery,
            )
            .unwrap_or_else(|error| panic!("the cycle at {at}: {error}"))
            .evaluation
            .expect("an evaluated cycle")
    }

    // What the admission of `intent` reads besides its inputs: the capacity now and the catalog's
    // approval.
    fn ready(&self, intent: &DispatchIntent) {
        self.host
            .capacity_sampler_for_test()
            .expect("capacity owner")()
        .expect("capacity sample at the admission time");
        if !self.approved.replace(true) {
            record_policy_approval(&self.host, intent);
        }
    }

    fn admit(
        &self,
        (intent, chain): &(DispatchIntent, DecisionReasonChain),
    ) -> crate::RuntimeHostResult<PolicyDispatchAdmission> {
        self.ready(intent);
        self.host
            .admit_policy_dispatch(intent, chain, &policy_context(&self.host, intent))
    }

    // Evaluates now, then admits and runs A's dispatch with the package at `package` as the
    // scheduler does.
    fn run(&self, package: &Path) {
        let (intent, chain) = intent_of(&self.evaluate(), TASK_A);
        self.inputs.store(
            self.state.input_count.load(Ordering::Acquire),
            Ordering::Release,
        );
        self.ready(&intent);
        let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
            .expect("contained task request");
        let PolicyDispatchAdmission::Granted { context } = self
            .host
            .admit_scheduled_policy_dispatch(
                &intent,
                &chain,
                &policy_context(&self.host, &intent),
                &request,
            )
            .expect("policy admission")
        else {
            panic!("expected one policy run context")
        };
        self.settle(&context, &request);
    }

    fn settle(&self, context: &PolicyRunContext, request: &ContainedTaskRequest) {
        let receipt = self
            .host
            .run_scheduled_contained_task(context, request)
            .expect("the scheduled run");
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        self.host
            .complete_scheduled_policy_run(context, &receipt)
            .expect("the run settles");
    }

    fn send(&self, operation: RuntimeOperation) -> RuntimeReceipt {
        let mut client = TestClient::connect(&self.host);
        client.set_receipt_read_timeout();
        let request = client.request(operation);
        let receipt = client.send(&request);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        receipt
    }

    // The instruction that turns A's switch.
    fn switch(&self, on: bool) {
        self.send(RuntimeOperation::ConfigureSettings {
            expected_version: None,
            changes: vec![ConfigSettingChange {
                key: switch_of(self.ids[0]),
                value: Some(json!(on)),
            }],
        });
    }

    // A client's pause of A, and its resume.
    fn pause_and_resume(&self) {
        let scope = || SchedulingPauseScope::Instance {
            instance_alias: A.to_owned(),
        };
        self.send(RuntimeOperation::PauseScheduling {
            scope: scope(),
            pause_reason: SchedulingPauseReason::new("book_b4a3_takeover").expect("pause reason"),
            drain_timeout_ms: 1_000,
            pause_mode: SchedulingPauseMode::Stand,
            expires_at_unix_ms: None,
        });
        self.send(RuntimeOperation::ResumeScheduling {
            scope: scope(),
            expected: None,
            person_dealt_with: false,
        });
    }

    // An input on A that no run sent, under a client's lease, released after it.
    fn input(&self) {
        let mut client = TestClient::connect(&self.host);
        client.set_receipt_read_timeout();
        let (_, token) = client.acquire(A);
        for operation in [
            RuntimeOperation::Input {
                frame: None,
                token: token.clone(),
                action: InputAction::Tap { x: 10, y: 20 },
            },
            RuntimeOperation::ReleaseLease { token },
        ] {
            let request = client.request(operation);
            assert_eq!(
                client.send(&request).state(),
                RuntimeReceiptState::Completed
            );
        }
    }

    // A's pool view and its targetable pools, as JSON.
    fn views(&self) -> (Value, Value) {
        let pools = self.send(RuntimeOperation::PoolView {
            instance_alias: A.to_owned(),
            with_book: false,
        });
        let Some(RuntimeResult::PoolViewed { view: pools }) = pools.result() else {
            panic!("a pool view: {pools:?}");
        };
        let targets = self.send(RuntimeOperation::ResourceTargetView {
            instance_alias: A.to_owned(),
        });
        let Some(RuntimeResult::ResourceTargetView { view: targets }) = targets.result() else {
            panic!("a resource target view: {targets:?}");
        };
        (
            serde_json::to_value(&pools.pools).expect("the pools' rows"),
            serde_json::to_value(&targets.targetable).expect("the targetable pools"),
        )
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the host");
    }
}

// The instance's own switch, by its registry id.
fn switch_of(id: InstanceId) -> String {
    actingcommand_runtime_config::instance_key(
        &crate::failure_identity::identifier_text(&id),
        RESOURCE_BOOK_ENABLED,
    )
}

// A row in force on the reading `event` of 100 at `at`, `spent` of it booked by two runs.
fn booked(event: &str, at: u64, spent: i64) -> ResourceBookRow {
    in_force(event, 100, at, 0, spent, 2, ("run-0", "run-1"), at)
}

fn decision<'a>(evaluation: &'a PolicyEvaluation, task_id: &str) -> &'a TaskDecision {
    evaluation
        .decisions
        .iter()
        .find(|decision| decision.task_id == task_id)
        .unwrap_or_else(|| panic!("a decision of {task_id}: {evaluation:#?}"))
}

// Whether `task_id` is due by what its key reads: at least 50 (or below it), or not known.
#[track_caller]
fn assert_due(evaluation: &PolicyEvaluation, task_id: &str, due: EligibilityState, case: &str) {
    let found = decision(evaluation, task_id);
    assert_eq!(found.eligibility, due, "{case}: {found:#?}");
    // A key not known is one whose reading is asked for, for that reason.
    let asked = found
        .detection_suggestions
        .iter()
        .any(|suggestion| suggestion.reason == "fact_stale");
    assert_eq!(
        asked,
        due == EligibilityState::Unknown,
        "{case}: {found:#?}"
    );
}

fn dispatches(evaluation: &PolicyEvaluation, task_id: &str) -> bool {
    evaluation
        .dispatch_intents
        .iter()
        .any(|intent| intent.task_id == task_id)
}

// The outcome of the reason of `code` that `decision` gives.
#[track_caller]
fn said<'a>(decision: &'a TaskDecision, code: &str) -> &'a Outcome {
    decision
        .reasons
        .iter()
        .map(|reason| &reason.outcome)
        .find(|outcome| outcome.code().as_str() == code)
        .unwrap_or_else(|| panic!("{code}: {decision:#?}"))
}

// Everything the evaluation decided: each decision's state and eligibility with its reasons whole, and
// each dispatch with the identity of the inputs it was judged by.
fn decided(evaluation: &PolicyEvaluation) -> (Vec<String>, Vec<(String, String)>) {
    (
        evaluation
            .decisions
            .iter()
            .map(|decision| {
                let reasons = decision
                    .reasons
                    .iter()
                    .map(|reason| &reason.outcome)
                    .collect::<Vec<_>>();
                format!(
                    "{} {:?} {:?} {:?} {reasons:?}",
                    decision.task_id, decision.instance_id, decision.state, decision.eligibility
                )
            })
            .collect(),
        evaluation
            .dispatch_intents
            .iter()
            .map(|intent| (intent.task_id.clone(), intent.fact_snapshot_id.clone()))
            .collect(),
    )
}

// With the switch off, the default, a row in force that says 40 where the record says 100 is not read:
// the evaluation decides what it decided before there was a book, by inputs of the same identity, and
// admits the intent, and no book was read for either. Turned on, the same row is read: 40, not due.
#[test]
fn book_b4a3_e1_switched_off_no_book_is_read_and_the_inputs_are_the_same() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[]);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    bench.read(B, KEY_A, 100);
    bench.evaluate();
    let before = decided(&bench.evaluate());
    assert_eq!(before.1.len(), 2, "both tasks are dispatched: {before:#?}");

    bench.book(A, KEY_A, &booked(&event, at, 60));
    let evaluation = bench.evaluate();
    assert_eq!(decided(&evaluation), before);
    assert!(matches!(
        bench
            .admit(&intent_of(&evaluation, TASK_A))
            .expect("the admission"),
        PolicyDispatchAdmission::Granted { .. }
    ));
    assert_eq!(bench.book_reads(), 0, "no book is read");

    bench.switch(true);
    let evaluation = bench.evaluate();
    assert_due(&evaluation, TASK_A, EligibilityState::False, "turned on");
    assert_due(&evaluation, TASK_B, EligibilityState::True, "still off");
    assert_eq!(bench.book_reads(), 1, "A's alone");
    bench.close();
}

// 40 read once; each run gains 5, booked, and the task is due below 50. With the switch on the task
// runs again on the 45 the book holds, and stops at 50, naming the key it read from the book, though
// the record still says 40 and was read once. With it off the second run waits for a reading: the
// record says what the first one was admitted on (`policy_no_progress`).
#[test]
fn book_b4a3_e2_switched_on_a_run_goes_on_without_a_reading() {
    for on in [true, false] {
        let switched = if on { vec![A] } else { Vec::new() };
        let bench = Bench::new(&sources(KEY_A, "less_than"), &switched);
        let gains = bench.package("gains", true);
        let at = bench.advance(1_000);
        let event = bench.read(A, KEY_A, 40);
        bench.book(
            A,
            KEY_A,
            &in_force(&event, 40, at, 0, 0, 1, ("run-0", "run-0"), at),
        );
        bench.run(&gains);
        assert_eq!(bench.row(A, KEY_A).value, 45, "booked whatever the switch");
        bench.advance(300_000);

        let second = bench.evaluate();
        assert_eq!(
            dispatches(&second, TASK_A),
            on,
            "on: {on}: {:#?}",
            decision(&second, TASK_A)
        );
        if on {
            bench.run(&gains);
            assert_eq!(bench.row(A, KEY_A).value, 50);
            bench.advance(300_000);
            let third = bench.evaluate();
            assert_due(&third, TASK_A, EligibilityState::False, "at 50");
            assert_eq!(
                said(decision(&third, TASK_A), "trigger_false").value("fact_keys"),
                Some(&json!([KEY_A]))
            );
        } else {
            said(decision(&second, TASK_A), "policy_no_progress");
        }
        assert_eq!(bench.record(KEY_A), Some(40), "the one reading");
        assert!(warnings_of(&bench.host, UNWRITTEN).is_empty());
        bench.close();
    }
}

// Both instances' intents are judged in one evaluation, both switches on. Then a run books 10 more of
// A's key, which stays above the task's threshold: A's intent was judged by an amount that is no
// longer there and is refused `policy_facts_stale`; B's, judged by nothing of A's book, is admitted.
// Evaluated again, A's is admitted.
#[test]
fn book_b4a3_e3_a_booking_between_evaluation_and_admission_refuses_that_instance_alone() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[A, B]);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    bench.read(B, KEY_A, 100);
    bench.book(A, KEY_A, &booked(&event, at, 30));
    let evaluation = bench.evaluate();
    let [of_a, of_b] = [TASK_A, TASK_B].map(|task_id| intent_of(&evaluation, task_id));

    bench.book(A, KEY_A, &booked(&event, at, 40));
    assert_eq!(
        bench
            .admit(&of_a)
            .expect_err("A's book moved since the evaluation")
            .code(),
        "policy_facts_stale"
    );
    assert!(matches!(
        bench.admit(&of_b).expect("B's admission"),
        PolicyDispatchAdmission::Granted { .. }
    ));
    let again = intent_of(&bench.evaluate(), TASK_A);
    assert!(matches!(
        bench.admit(&again).expect("A's admission"),
        PolicyDispatchAdmission::Granted { .. }
    ));
    bench.close();
}

// A row that stopped after it booked: A's task, due below 50 by a record that says 40, waits, and the
// recognition maintenance package is dispatched for the key, `fact_stale`. It reads 35: the task is
// dispatched, and nothing asks for the key again.
#[test]
fn book_b4a3_e4_a_stopped_row_is_read_once_and_then_known() {
    let bench = Bench::of(
        &sources(READ_KEY, "less_than"),
        &[A],
        Some(&recognition_package(false)),
        false,
    );
    let at = bench.advance(1_000);
    let event = bench.read(A, READ_KEY, 40);
    let live = in_force(&event, 40, at, 5, 0, 1, ("run-1", "run-1"), at);
    bench.book(
        A,
        READ_KEY,
        &stopped(
            &live,
            ResourceBookState::Ended,
            ResourceBookEndReason::RunUnbooked,
            Some("run-2"),
        ),
    );
    let waiting = bench.evaluate();
    assert_due(
        &waiting,
        TASK_A,
        EligibilityState::Unknown,
        "the row stopped",
    );
    let (refresh, chain) = intent_of(&waiting, FACT_REFRESH_TASK_ID);
    let requested = chain
        .reasons
        .iter()
        .find(|reason| reason.outcome.code().as_str() == "fact_refresh_requested")
        .expect("the requested key");
    assert_eq!(
        (
            requested.outcome.value("fact_key"),
            requested.outcome.value("unknown_reason"),
        ),
        (Some(&json!(READ_KEY)), Some(&json!("fact_stale")))
    );

    // The device shows the maintenance package's own pages: its home page until its tap, then its
    // terminal page, each capture a millisecond on.
    let captures = Arc::clone(&bench.clock);
    *bench.state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, _inputs: usize| -> Vec<(usize, [u8; 3])> {
            captures.advance(1);
            Vec::new()
        },
    ));
    bench
        .state
        .transition_capture_after_inputs
        .store(1, Ordering::Release);
    bench.ready(&refresh);
    let (context, request) = admit_refresh(&bench.host, &refresh, &chain);
    bench.settle(&context, &request);
    assert_eq!(bench.record(READ_KEY), Some(35));

    bench.advance(1_000);
    let read = bench.evaluate();
    assert_due(&read, TASK_A, EligibilityState::True, "read");
    assert!(dispatches(&read, TASK_A), "{read:#?}");
    assert!(!dispatches(&read, FACT_REFRESH_TASK_ID), "{read:#?}");
    bench.close();
}

// The record says 100 and the task is due at 50. A row that ended `drift` rests on the real reading that
// did not match it, and a row no run booked on only keeps other runs from opening one: either
// record is read as it is, and so is one another row rests beside. The same row stopped by a run
// is unknown, and in force says 40.
#[test]
fn book_b4a3_e5_a_drifted_row_reads_its_reading() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[A]);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    let live = booked(&event, at, 60);
    let ended = |row: &ResourceBookRow, reason| {
        stopped(row, ResourceBookState::Ended, reason, Some("run-2"))
    };
    let empty = in_force(&event, 100, at, 0, 0, 0, ("", ""), at);
    for (case, row, due) in [
        ("in force", live.clone(), EligibilityState::False),
        (
            "stopped",
            ended(&live, ResourceBookEndReason::RunUnbooked),
            EligibilityState::Unknown,
        ),
        (
            "drifted",
            ended(&live, ResourceBookEndReason::Drift),
            EligibilityState::True,
        ),
        (
            "no run booked on it",
            ended(&empty, ResourceBookEndReason::RunUnbooked),
            EligibilityState::True,
        ),
        (
            "on another record",
            ResourceBookRow {
                base_event: "event-other".to_owned(),
                ..live.clone()
            },
            EligibilityState::True,
        ),
    ] {
        bench.book(A, KEY_A, &row);
        bench.advance(1_000);
        assert_due(&bench.evaluate(), TASK_A, due, case);
    }
    bench.close();
}

// Both switches on, 70 booked on each instance's key. A's run changes the key and books none of it, and
// the write that would stop the row is refused: the stored row still says 70 in force, one
// `resource_book_unwritten`. No evaluation takes it: A's key is unknown until it is read again. Then a
// book of A the format cannot read: which keys it had booked is not known, so A's key is unknown,
// through the write that puts a readable book in its place too, until a reading taken since. B is
// evaluated each time as before.
#[test]
fn book_b4a3_e6_a_stop_that_could_not_be_written_counts_as_a_stop() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[A, B]);
    let unbooked = bench.package("unbooked", false);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    let event_b = bench.read(B, KEY_A, 100);
    bench.book(A, KEY_A, &booked(&event, at, 30));
    bench.book(B, KEY_A, &booked(&event_b, at, 30));
    bench
        .host
        .refuse_book_write_for_test()
        .expect("refuse the next write");
    bench.run(&unbooked);
    let left = bench.row(A, KEY_A);
    assert_eq!(
        (left.state, left.value),
        (ResourceBookState::InForce, 70),
        "the stop was not written"
    );
    assert_eq!(warnings_of(&bench.host, UNWRITTEN).len(), 1);

    let evaluated = |due: EligibilityState, case: &str| {
        bench.advance(1_000);
        let evaluation = bench.evaluate();
        assert_due(&evaluation, TASK_A, due, case);
        assert_due(&evaluation, TASK_B, EligibilityState::True, case);
    };
    evaluated(EligibilityState::Unknown, "the stop refused");
    bench.read(A, KEY_A, 90);
    evaluated(EligibilityState::True, "read again");

    bench.advance(1_000);
    bench
        .host
        .publish_resource_book_value_for_test(
            A,
            ContractFactValue::RecordList(vec![BTreeMap::from([(
                "neutral".to_owned(),
                FactScalar::Integer(1),
            )])]),
            "stored",
        )
        .expect("a record another writer made");
    assert!(matches!(
        bench.host.resource_book_for_test(A).expect("A's book"),
        Some(Err(_))
    ));
    evaluated(EligibilityState::Unknown, "a book it cannot read");
    bench.book(
        A,
        KEY_C,
        &in_force("event-c", 10, at, 0, 1, 1, ("run-c", "run-c"), bench.now()),
    );
    evaluated(EligibilityState::Unknown, "another book in its place");
    bench.read(A, KEY_A, 90);
    evaluated(EligibilityState::True, "read since");
    bench.close();
}

// The stop of A's book outside a run, at a client's pause and at an input no run sent, whose write is
// refused: the stored row still says 70 in force, one `resource_book_unwritten`. No evaluation takes it:
// A's key is unknown until it is read again, and B's is as before. What could not be written is noted
// against the row in the hold of the gate the write was refused in (an evaluation projects its facts
// in the same gate), so none reads the row between the two: noted only as the warning is recorded, the
// gate would be free by then.
#[test]
fn book_b4a3_e10_a_stop_outside_a_run_that_could_not_be_written_counts_as_a_stop() {
    for case in ["a pause", "an input"] {
        let bench = Bench::physical(&sources(KEY_A, "greater_than_or_equal"), &[A, B]);
        let at = bench.advance(1_000);
        let event = bench.read(A, KEY_A, 100);
        bench.read(B, KEY_A, 100);
        bench.book(A, KEY_A, &booked(&event, at, 30));
        bench.advance(1_000);
        bench
            .host
            .refuse_book_write_for_test()
            .expect("refuse the next write");
        if case == "a pause" {
            bench.pause_and_resume();
        } else {
            bench.input();
        }
        let left = bench.row(A, KEY_A);
        assert_eq!(
            (left.state, left.value),
            (ResourceBookState::InForce, 70),
            "{case}: the stop was not written"
        );
        assert_eq!(warnings_of(&bench.host, UNWRITTEN).len(), 1, "{case}");
        assert_eq!(
            bench
                .host
                .late_book_doubts_for_test()
                .expect("the late notes"),
            0,
            "{case}: noted before the gate was released"
        );

        bench.advance(1_000);
        let evaluation = bench.evaluate();
        assert_due(&evaluation, TASK_A, EligibilityState::Unknown, case);
        assert_due(&evaluation, TASK_B, EligibilityState::True, case);
        bench.read(A, KEY_A, 90);
        bench.advance(1_000);
        assert_due(&bench.evaluate(), TASK_A, EligibilityState::True, case);
        bench.close();
    }
}

// 60 of the 100 read is booked when the switch is turned off: the record alone would let the task spend
// it again. The key stays unknown, whatever the evaluations, until it is read; the evaluation that
// finds it read forgets the book, and no later one reads it.
#[test]
fn book_b4a3_e7_switching_off_keeps_the_booked_keys_unknown_until_read() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[A]);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    bench.book(A, KEY_A, &booked(&event, at, 60));
    assert_due(&bench.evaluate(), TASK_A, EligibilityState::False, "on");

    bench.switch(false);
    for (case, reads) in [("turned off", 2), ("not read yet", 3)] {
        bench.advance(1_000);
        assert_due(&bench.evaluate(), TASK_A, EligibilityState::Unknown, case);
        assert_eq!(bench.book_reads(), reads, "{case}");
    }
    bench.read(A, KEY_A, 90);
    for case in ["read", "read before"] {
        bench.advance(1_000);
        assert_due(&bench.evaluate(), TASK_A, EligibilityState::True, case);
        assert_eq!(bench.book_reads(), 4, "{case}");
    }
    bench.close();
}

// The scheduler reads 40 of A's key and the views the record's 100, with the switch on as with it off:
// the pools' view and the targetable pools answer the same, member for member.
#[test]
fn book_b4a3_e8_the_views_answer_the_records_with_the_switch_on() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[]);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    bench.book(A, KEY_A, &booked(&event, at, 60));
    assert_due(&bench.evaluate(), TASK_A, EligibilityState::True, "off");
    let off = bench.views();

    bench.switch(true);
    assert_due(&bench.evaluate(), TASK_A, EligibilityState::False, "on");
    assert_eq!(bench.views(), off);
    bench.close();
}

// The coordinator's rulings of 12-20, ruling 11: what a run cut off by a stop did is not known, so the
// start ends every row in force, and with the switch on each booked key is read once: unknown on the
// record the row rests on, known by the next reading and from then on.
#[test]
fn book_b4a3_e9_a_restart_reads_each_booked_key_once() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[A]);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    bench.book(A, KEY_A, &booked(&event, at, 30));
    assert_due(&bench.evaluate(), TASK_A, EligibilityState::True, "booked");

    let bench = bench.restarted();
    assert_eq!(
        bench.row(A, KEY_A).end.map(|end| end.reason),
        Some(ResourceBookEndReason::Restart)
    );
    bench.advance(1_000);
    let started = bench.evaluate();
    assert_due(&started, TASK_A, EligibilityState::Unknown, "restarted");
    bench.read(A, KEY_A, 90);
    for case in ["read", "read before"] {
        bench.advance(1_000);
        assert_due(&bench.evaluate(), TASK_A, EligibilityState::True, case);
    }
    bench.close();
}
