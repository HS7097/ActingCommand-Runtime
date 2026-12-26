// SPDX-License-Identifier: AGPL-3.0-only

// LAT-A (`contracts/scheduling/README.md`, "Before it projects a completed run"): a completed run
// is confirmed from the ledger once, with its outcome, and no projection reads the ledger for it
// again while the pair's latest completed run and its outcome in memory are the ones confirmed.
//
// Two instances, each with a producer whose outcome the catalog references (`fixture.observe` on
// A, `fixture.observe-b` on B), so every projection projects two completed runs. Each producer runs
// the mapped package once at the fixture's time and both runs settle before anything is projected
// again; what a projection confirmed is read from the host's own count, or from the member of the
// cycle's measurement the daemon's line prints. The times are given: nothing sleeps or reads a
// clock but the fixture's manual one.

use super::*;
use crate::PolicyCycle;

/// The outcome each producer's run produces: its designated effect completes.
const PRODUCED: &str = "confirmed-once";
const PRODUCER_A: &str = "fixture.observe";
const PRODUCER_B: &str = "fixture.observe-b";
/// Between two cycles that must both evaluate: past the cadence's cool-down.
const NEXT_CYCLE_MS: u64 = 60_000;

/// The mapped catalog, whose follow-up on A references the outcomes of A's producer, with a copy of
/// that producer on B whose own trigger references its outcome: due by the clock whatever its
/// outcome is.
fn two_producers() -> CatalogSources {
    let mut sources = mapped_policy_sources(1, PRODUCED);
    let mut tasks: serde_json::Value =
        serde_json::from_slice(&sources.tasks.bytes).expect("the mapped tasks");
    let mut producer_b = tasks["tasks"][0].clone();
    producer_b["id"] = serde_json::json!(PRODUCER_B);
    producer_b["scope"] =
        serde_json::json!({"kind": "instance", "instance_id": POLICY_INSTANCE_ALIAS_B});
    producer_b["procedure_ref"] = serde_json::json!("procedure.observe-b");
    producer_b["trigger"] = serde_json::json!({
        "kind": "any",
        "predicates": [
            producer_b["trigger"].clone(),
            {
                "kind": "outcome",
                "task_id": PRODUCER_B,
                "outcome_key": PRODUCED,
                "comparison": "eq",
                "value": {"type": "boolean", "value": true}
            }
        ]
    });
    producer_b["produces"] = serde_json::json!([]);
    producer_b["instance_overrides"] = serde_json::json!([]);
    tasks["tasks"]
        .as_array_mut()
        .expect("the mapped tasks array")
        .push(producer_b);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the mapped task bytes");
    sources
}

/// Both instances' facts observed at `unix_ms`, the follow-up stopped, so A's producer is what is
/// due on A.
fn facts_at(unix_ms: u64) -> EvaluationFacts {
    let mut facts = mapped_policy_facts_at(PRODUCED, unix_ms, true);
    facts.instances.push(InstanceSnapshot {
        instance_id: POLICY_INSTANCE_ALIAS_B.to_owned(),
        server_id: "fixture-server-b".to_owned(),
        game_id: "fixture-game-a".to_owned(),
        host_id: "fixture-host-b".to_owned(),
        available: true,
        capability_operation_ids: vec!["operation.observe".to_owned()],
        preferred_task_ids: Vec::new(),
    });
    facts
}

/// An instance of the fixture: its alias, its identifier and its device.
type Instance = (&'static str, InstanceId, Arc<FakeState>);

fn start_host(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    package: &[u8],
    instances: &[Instance; 2],
) -> RuntimeHost {
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_policy_inputs(PolicyInputSnapshot::new(
                facts_at(POLICY_NOW_UNIX_MS),
                pending_policy_resources(),
            ))
            .with_procedure_manifest(procedure_manifest_with_primary(
                package,
                vec!["after_observation".to_owned()],
            ))
            .with_frame_cleaner_held_for_test(),
        Arc::new(
            FakeProvider::from_entries(
                instances
                    .iter()
                    .map(|(alias, id, state)| ((*alias).to_owned(), *id, Arc::clone(state))),
            )
            .fixture_simulation(),
        ),
    )
    .expect("the two-instance host")
}

/// A host on which both producers ran once and settled, and nothing was projected since.
struct Fixture {
    root: TempDir,
    package: Vec<u8>,
    request: ContainedTaskRequest,
    instances: [Instance; 2],
    clock: Arc<ManualRuntimeClock>,
    host: RuntimeHost,
    /// The admission of A's run.
    context_a: Box<PolicyRunContext>,
    /// The outcome each run settled with, A's first.
    outcomes: [AuthoritativeSchedulingOutcome; 2],
}

/// Admits `cycle`'s dispatch of `task_id` and runs its package; the run is not settled.
fn admit_and_run(
    host: &RuntimeHost,
    request: &ContainedTaskRequest,
    cycle: &PolicyCycle,
    task_id: &str,
) -> (Box<PolicyRunContext>, RuntimeReceipt) {
    let evaluation = cycle.evaluation.as_ref().expect("an evaluated cycle");
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == task_id)
        .unwrap_or_else(|| panic!("{task_id} is dispatched: {evaluation:#?}"))
        .clone();
    let reasons = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the dispatch's reason chain")
        .clone();
    record_policy_approval(host, &intent);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("a capacity sample at the admission time");
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_policy_dispatch(&intent, &reasons, &policy_context(host, &intent))
        .unwrap_or_else(|error| panic!("{task_id} is admitted: {error:?}"))
    else {
        panic!("expected a granted dispatch of {task_id}")
    };
    let receipt = host
        .run_scheduled_contained_task(&context, request)
        .unwrap_or_else(|error| panic!("{task_id} runs: {error:?}"));
    (context, receipt)
}

/// Settles the run and gives the outcome it settled with.
fn settle(
    host: &RuntimeHost,
    context: &PolicyRunContext,
    receipt: &RuntimeReceipt,
) -> AuthoritativeSchedulingOutcome {
    let (_, projection) = host
        .complete_scheduled_policy_run(context, receipt)
        .expect("the run settles");
    projection
        .expect("the catalog references the run's outcome")
        .scheduling_result()
        .clone()
}

/// The evaluated cycle at `at`, the Runtime clock moved there first.
fn evaluated_cycle(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    at: u64,
    seed: u64,
    trigger: PolicyTrigger,
) -> PolicyCycle {
    advance_manual_clock_to(clock, at);
    let cycle = host
        .evaluate_policy_cycle_with_test_inputs(
            &facts_at(at),
            &pending_policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: at,
            },
            seed,
            trigger,
        )
        .unwrap_or_else(|error| panic!("the cycle at {at}: {} ({error})", error.code()));
    assert!(
        cycle.evaluation.is_some(),
        "the cycle at {at} evaluates: {:?}",
        cycle.directive
    );
    cycle
}

/// What the cycle's measurement says its projection confirmed: the runs, and their microseconds.
fn outcome_reads(cycle: &PolicyCycle) -> (u64, u64) {
    let measurement = cycle
        .measurement
        .expect("an evaluated cycle carries its measurement");
    let stretches = measurement.stretches;
    assert!(
        stretches.projection_outcome_reads_micros <= measurement.projection_micros,
        "a part of the projection's time"
    );
    (
        stretches.projection_outcome_reads,
        stretches.projection_outcome_reads_micros,
    )
}

/// When `task_id`'s run completed, as `facts` give its outcome.
fn completed_at(facts: &EvaluationFacts, task_id: &str) -> Option<u64> {
    facts
        .outcomes
        .iter()
        .find(|outcome| outcome.task_id == task_id && outcome.outcome_key == PRODUCED)
        .map(|outcome| outcome.observed_at_unix_ms)
}

impl Fixture {
    fn new() -> Self {
        let root = TempDir::new().expect("tempdir");
        let package =
            neutral_mapped_contained_task_package(PRODUCED, "designated_effect_completed");
        let package_path = root.path().join("confirmed-once-producer.zip");
        fs::write(&package_path, &package).expect("write the producers' package");
        let request = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
            .expect("the producers' request");
        let instances = [POLICY_INSTANCE_ALIAS, POLICY_INSTANCE_ALIAS_B].map(|alias| {
            let state = Arc::new(FakeState::default());
            state
                .transition_capture_after_input
                .store(true, Ordering::Release);
            (alias, instance_id(), state)
        });
        let clock = Arc::new(ManualRuntimeClock::new(
            POLICY_NOW_UNIX_MS,
            POLICY_NOW_UNIX_MS,
        ));
        let host = start_host(&root, &clock, &package, &instances);
        host.activate_policy_catalog(&two_producers())
            .expect("activate the catalog");
        let cycle = evaluated_cycle(
            &host,
            &clock,
            POLICY_NOW_UNIX_MS,
            61_001,
            PolicyTrigger::FactsChanged,
        );
        let (context_a, receipt_a) = admit_and_run(&host, &request, &cycle, PRODUCER_A);
        let (context_b, receipt_b) = admit_and_run(&host, &request, &cycle, PRODUCER_B);
        let outcomes = [
            settle(&host, &context_a, &receipt_a),
            settle(&host, &context_b, &receipt_b),
        ];
        let fixture = Self {
            root,
            package,
            request,
            instances,
            clock,
            host,
            context_a,
            outcomes,
        };
        assert_eq!(
            fixture.confirmed(),
            0,
            "no projection since the runs settled"
        );
        fixture
    }

    /// The host closed and started again on the same root.
    fn restart(self) -> Self {
        let Self {
            root,
            package,
            request,
            instances,
            clock,
            host,
            context_a,
            outcomes,
        } = self;
        host.close().expect("close the host");
        let host = start_host(&root, &clock, &package, &instances);
        Self {
            root,
            package,
            request,
            instances,
            clock,
            host,
            context_a,
            outcomes,
        }
    }

    /// How many completed runs the host's projections confirmed from the ledger so far.
    fn confirmed(&self) -> u64 {
        self.host
            .confirmed_policy_runs_for_test()
            .expect("the confirmed runs")
    }

    /// The facts as the one projection of a cycle, an admission and a read gives them now.
    fn projected(&self) -> EvaluationFacts {
        self.host
            .projected_policy_facts_for_test()
            .unwrap_or_else(|error| panic!("the projection: {} ({error})", error.code()))
    }

    /// The failure of the same projection, which must fail now.
    fn projection_failure(&self, case: &str) -> RuntimeHostError {
        match self.host.projected_policy_facts_for_test() {
            Ok(facts) => panic!("{case}: the projection must fail: {:?}", facts.outcomes),
            Err(error) => error,
        }
    }

    /// The outcome of A's run held in memory replaced by `outcome`.
    fn hold_in_memory(&self, outcome: &AuthoritativeSchedulingOutcome) {
        assert!(
            self.host
                .replace_policy_outcome_in_memory_for_test(outcome.clone())
                .expect("the outcome in memory")
                .is_some(),
            "the pair held an outcome"
        );
    }

    /// The time of the next cycle.
    fn next_cycle_at(&self) -> u64 {
        self.clock.sample().expect("sample the clock").unix_ms + NEXT_CYCLE_MS
    }
}

/// `outcome` changed in memory in one member that is neither its identity nor its terminal's
/// sequence: its terminal's time, and the key it produced (the package's other key, which the
/// catalog references too).
fn changed_in_memory(
    outcome: &AuthoritativeSchedulingOutcome,
) -> [(&'static str, AuthoritativeSchedulingOutcome); 2] {
    let later = AuthoritativeSchedulingOutcome::new(
        outcome.identity().clone(),
        outcome.disposition().clone(),
        outcome.terminal_timestamp_unix_ms() + 1,
    )
    .expect("the outcome a millisecond later");
    let other_key = AuthoritativeSchedulingOutcome::new(
        outcome.identity().clone(),
        SchedulingDisposition::new(
            complementary_outcome_key(PRODUCED),
            outcome.disposition().effect().clone(),
        )
        .expect("the other key's disposition"),
        outcome.terminal_timestamp_unix_ms(),
    )
    .expect("the outcome of the other key");
    [("its time", later), ("its key", other_key)]
}

// The first projection confirms both runs; the second reads the ledger for neither and gives the
// same outcome records and the same snapshot; the next cycle's measurement names none.
#[test]
fn lat_a_a_confirmed_run_is_not_read_again_and_projects_the_same() {
    let fixture = Fixture::new();

    let first = fixture.projected();
    assert_eq!(fixture.confirmed(), 2, "each run confirmed once");
    let [outcome_a, outcome_b] = &fixture.outcomes;
    assert_eq!(
        (
            completed_at(&first, PRODUCER_A),
            completed_at(&first, PRODUCER_B)
        ),
        (
            Some(outcome_a.terminal_timestamp_unix_ms()),
            Some(outcome_b.terminal_timestamp_unix_ms())
        ),
        "both runs' outcomes are projected"
    );

    let second = fixture.projected();
    assert_eq!(fixture.confirmed(), 2, "neither is read again");
    assert_eq!(second.outcomes, first.outcomes);
    assert_eq!(second.fact_snapshot_id, first.fact_snapshot_id);

    let cycle = evaluated_cycle(
        &fixture.host,
        &fixture.clock,
        fixture.next_cycle_at(),
        61_002,
        PolicyTrigger::FactsChanged,
    );
    assert_eq!(outcome_reads(&cycle), (0, 0), "the cycle reads neither");
    assert_eq!(fixture.confirmed(), 2);
    fixture.host.close().expect("close the host");
}

// A's producer runs again: the cycle that dispatches it confirms both first runs, its admission's
// projection none, the cycle after it settled A's new run alone, once, and the one after that none;
// A's outcome is then the new run's, B's the one it had.
#[test]
fn lat_a_a_pairs_new_run_is_confirmed_alone_and_once() {
    let fixture = Fixture::new();
    let timeline = prepare_second_mapped_policy_time(&fixture.context_a, &fixture.clock);
    let dispatching = evaluated_cycle(
        &fixture.host,
        &fixture.clock,
        timeline.second_policy_unix_ms,
        61_011,
        PolicyTrigger::Reconciliation,
    );
    assert_eq!(outcome_reads(&dispatching).0, 2, "both first runs");
    assert_eq!(fixture.confirmed(), 2);

    let (_, _, state_a) = &fixture.instances[0];
    state_a.input_count.store(0, Ordering::Release);
    let (context, receipt) =
        admit_and_run(&fixture.host, &fixture.request, &dispatching, PRODUCER_A);
    assert_eq!(
        fixture.confirmed(),
        2,
        "the admission's projection reads neither again"
    );
    let second_a = settle(&fixture.host, &context, &receipt);
    let [first_a, only_b] = &fixture.outcomes;
    assert_ne!(
        second_a.terminal_timestamp_unix_ms(),
        first_a.terminal_timestamp_unix_ms()
    );

    let after_settlement = evaluated_cycle(
        &fixture.host,
        &fixture.clock,
        fixture.next_cycle_at(),
        61_012,
        PolicyTrigger::FactsChanged,
    );
    assert_eq!(outcome_reads(&after_settlement).0, 1, "A's new run alone");
    assert_eq!(fixture.confirmed(), 3);

    let unchanged = evaluated_cycle(
        &fixture.host,
        &fixture.clock,
        fixture.next_cycle_at(),
        61_013,
        PolicyTrigger::FactsChanged,
    );
    assert_eq!(outcome_reads(&unchanged), (0, 0), "once");
    let facts = fixture.projected();
    assert_eq!(fixture.confirmed(), 3);
    assert_eq!(
        (
            completed_at(&facts, PRODUCER_A),
            completed_at(&facts, PRODUCER_B)
        ),
        (
            Some(second_a.terminal_timestamp_unix_ms()),
            Some(only_b.terminal_timestamp_unix_ms())
        ),
        "A's new outcome, B's as it was"
    );
    fixture.host.close().expect("close the host");
}

// Both runs confirmed, A's outcome in memory then changed in one member that is neither its
// identity nor its terminal's sequence: every projection reads it again and reports the mismatch,
// which stops the Runtime, while the outcome stays changed; put back, it is the confirmed one.
#[test]
fn lat_a_an_outcome_changed_in_memory_is_read_again_and_reported() {
    let fixture = Fixture::new();
    fixture.projected();
    assert_eq!(fixture.confirmed(), 2);
    let confirmed = fixture.outcomes[0].clone();
    for (case, changed) in changed_in_memory(&confirmed) {
        fixture.hold_in_memory(&changed);
        for attempt in 1..=2 {
            let error = fixture.projection_failure(case);
            assert_eq!(
                error.code(),
                "policy_outcome_projection_mismatch",
                "{case}, projection {attempt}"
            );
            assert!(error.halts_runtime(), "{case}: {error:?}");
        }
        fixture.hold_in_memory(&confirmed);
        fixture.projected();
        assert_eq!(
            fixture.confirmed(),
            2,
            "{case}: put back, it is the outcome confirmed before"
        );
    }
    fixture.host.close().expect("close the host");
}

// A's outcome in memory is wrong before its run was ever confirmed: the projection fails, and the
// next one fails alike, so the failure left nothing confirmed; the outcome put right, the next
// projection confirms both runs, the one after it none.
#[test]
fn lat_a_a_failed_confirmation_is_not_kept() {
    let fixture = Fixture::new();
    let settled = fixture.outcomes[0].clone();
    for (case, changed) in changed_in_memory(&settled) {
        fixture.hold_in_memory(&changed);
        for attempt in 1..=2 {
            assert_eq!(
                fixture.projection_failure(case).code(),
                "policy_outcome_projection_mismatch",
                "{case}, projection {attempt}"
            );
            assert_eq!(fixture.confirmed(), 0, "{case}, projection {attempt}");
        }
    }
    fixture.hold_in_memory(&settled);
    fixture.projected();
    assert_eq!(fixture.confirmed(), 2, "both runs, for the first time");
    fixture.projected();
    assert_eq!(fixture.confirmed(), 2);
    fixture.host.close().expect("close the host");
}

// A restarted host starts with nothing confirmed: its first projection confirms both runs again and
// gives the outcome records the host before it gave; its second none.
#[test]
fn lat_a_a_restarted_host_confirms_again() {
    let fixture = Fixture::new();
    let before = fixture.projected();
    assert_eq!(fixture.confirmed(), 2);

    let fixture = fixture.restart();
    let after = fixture.projected();
    assert_eq!(fixture.confirmed(), 2, "confirmed by the new host");
    assert_eq!(after.outcomes, before.outcomes);
    fixture.projected();
    assert_eq!(fixture.confirmed(), 2);
    fixture.host.close().expect("close the restarted host");
}

// Both runs confirmed, a projection at a position before A's terminal still answers
// `outcome_projection_not_ready` and reads nothing; the next, at the head, projects both.
#[test]
fn lat_a_a_position_before_the_terminal_is_not_ready_though_the_run_is_confirmed() {
    let fixture = Fixture::new();
    let first = fixture.projected();
    assert_eq!(fixture.confirmed(), 2);
    let terminal = fixture.outcomes[0].identity().terminal_sequence();
    fixture
        .host
        .override_next_policy_outcome_projection_position_for_test(terminal - 1)
        .expect("a position before A's terminal");
    let error = fixture.projection_failure("before A's terminal");
    assert_eq!(error.code(), "outcome_projection_not_ready");
    assert!(!error.is_fatal(), "{error:?}");
    assert_eq!(fixture.confirmed(), 2);

    assert_eq!(fixture.projected().outcomes, first.outcomes);
    assert_eq!(fixture.confirmed(), 2);
    fixture.host.close().expect("close the host");
}
