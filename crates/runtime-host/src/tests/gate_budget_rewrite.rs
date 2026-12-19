// SPDX-License-Identifier: AGPL-3.0-only

// A scheduled run whose task succeeded but whose settlement found it over its runtime budget is
// recorded as the policy's rewrite, `policy_runtime_budget_exceeded` (severe): a failed run, which
// projects no outcome. Its settlement leaves its pair no outcome while the Runtime runs, as a start
// of the host leaves none, so the next policy cycle evaluates and nothing is fatal (no
// `policy_outcome_failed_run_residual`): the consumer reads the producer's outcome as unknown and
// the producer's pair is paused (`runtime_budget_exceeded`), live and after a restart on the same
// root alike. The same run settled within its budget keeps its outcome: the consumer is
// dispatched, live and after the restart alike.
//
// The producer `fixture.observe` (the fixture catalog's 300 s `loop_budget.max_runtime_ms`) runs
// the mapped package on a manual clock, which is moved on after the run's terminal and before its
// settlement, so the run's runtime is the time moved. Nothing here sleeps or reads another clock.

use super::*;
use crate::codes::{HostCode, PauseCause};

/// The outcome the producer's run produces: its designated effect completes.
const PRODUCED: &str = "budget-rewrite-produced";
/// The producer's runtime budget: the fixture catalog's `loop_budget.max_runtime_ms`.
const RUNTIME_BUDGET_MS: u64 = 300_000;
/// How long after its admission a run within its budget is settled.
const WITHIN_BUDGET_MS: u64 = 75_000;
/// How long after its admission a run over its budget is settled.
const OVER_BUDGET_MS: u64 = 400_000;

/// What a policy cycle reads of the producer's settled run.
#[derive(Debug, PartialEq, Eq)]
struct Reading {
    /// The consumer reads the producer's outcome as unknown (`outcome_missing`).
    outcome_unknown: bool,
    /// The consumer, which waits for the producer's outcome, is dispatched.
    consumer_dispatched: bool,
    /// The `pause_cause` of the producer's pair when it is paused.
    pause_cause: Option<String>,
}

/// A host whose producer `fixture.observe` is bound to `package`, on `clock`; started again on the
/// same root after a close, it is the restart.
fn start_host(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    package: &[u8],
    state: &Arc<FakeState>,
    instance: InstanceId,
) -> RuntimeHost {
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_policy_inputs(PolicyInputSnapshot::new(
                mapped_policy_facts_at(PRODUCED, POLICY_NOW_UNIX_MS, false),
                policy_resources(),
            ))
            .with_procedure_manifest(procedure_manifest_with_primary(
                package,
                vec!["after_observation".to_owned()],
            )),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance, Arc::clone(state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host")
}

/// A policy cycle at `at` (the clock is there) on `host`: it evaluates, nothing is fatal, and what
/// it reads of the producer's run.
fn read_cycle(
    case: &str,
    host: &RuntimeHost,
    at: u64,
    seed: u64,
    trigger: PolicyTrigger,
) -> Reading {
    let cycle = host
        .evaluate_policy_cycle_with_test_inputs(
            &mapped_policy_facts_at(PRODUCED, at, false),
            &policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: at,
            },
            seed,
            trigger,
        )
        .unwrap_or_else(|error| panic!("{case}: the policy cycle: {} ({error})", error.code()));
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "{case}: nothing is fatal"
    );
    let (kind, reason) = (cycle.directive.kind, cycle.directive.reason);
    let evaluation = cycle
        .evaluation
        .unwrap_or_else(|| panic!("{case}: no evaluation; directive {kind:?} {reason:?}"));
    let outcome_fact = format!("outcome.fixture.observe.{PRODUCED}");
    let consumer = evaluation
        .decisions
        .iter()
        .find(|decision| {
            decision.task_id == "fixture.followup"
                && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
        })
        .unwrap_or_else(|| panic!("{case}: the consumer's decision: {evaluation:#?}"));
    Reading {
        outcome_unknown: consumer.detection_suggestions.iter().any(|suggestion| {
            suggestion.fact_key == outcome_fact && suggestion.reason == "outcome_missing"
        }),
        consumer_dispatched: evaluation.dispatch_intents.iter().any(|intent| {
            intent.task_id == "fixture.followup" && intent.instance_id == POLICY_INSTANCE_ALIAS
        }),
        pause_cause: evaluation
            .decisions
            .iter()
            .filter(|decision| {
                decision.task_id == "fixture.observe"
                    && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
            })
            .flat_map(|decision| decision.reasons.iter())
            .find(|reason| reason.outcome.is(HostCode::PolicyTaskPaused))
            .and_then(|reason| reason.outcome.value("pause_cause"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
    }
}

/// The producer's run, its task successful, settled `settled_after_ms` after its admission; the
/// next cycle on the running host and the first on a restart of it read the same. Returns it.
fn settle_and_read(case: &str, settled_after_ms: u64) -> Reading {
    let root = TempDir::new().expect("tempdir");
    let package = neutral_mapped_contained_task_package(PRODUCED, "designated_effect_completed");
    let package_path = root.path().join("budget-rewrite-producer.zip");
    fs::write(&package_path, &package).expect("write the producer package");
    let request = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .expect("producer request");
    let state = Arc::new(FakeState::default());
    state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    let instance = instance_id();
    let clock = Arc::new(ManualRuntimeClock::new(
        POLICY_NOW_UNIX_MS,
        POLICY_NOW_UNIX_MS,
    ));
    let host = start_host(&root, &clock, &package, &state, instance);
    host.activate_policy_catalog(&mapped_policy_sources(1, PRODUCED))
        .unwrap_or_else(|error| panic!("{case}: activate the catalog: {error}"));
    let (context, _) = admit_mapped_run_at(&host, PRODUCED, POLICY_NOW_UNIX_MS, 52_001);
    let receipt = host
        .run_scheduled_contained_task(&context, &request)
        .unwrap_or_else(|error| panic!("{case}: the producer's run: {} ({error})", error.code()));
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{case}: the task succeeded"
    );

    // The run's runtime, from its admission to its settlement.
    advance_manual_clock_to(&clock, POLICY_NOW_UNIX_MS + settled_after_ms);
    let (execution, _) = host
        .complete_scheduled_policy_run(&context, &receipt)
        .unwrap_or_else(|error| panic!("{case}: the settlement: {} ({error})", error.code()));
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "{case}: the settlement is not fatal"
    );
    match &execution.outcome {
        PolicyExecutionOutcome::Failed { failure } if settled_after_ms > RUNTIME_BUDGET_MS => {
            assert!(
                failure
                    .outcome
                    .is(actingcommand_contract::POLICY_RUNTIME_BUDGET_EXCEEDED),
                "{case}: {failure:?}"
            );
            assert!(failure.reported_success, "{case}: {failure:?}");
            assert_eq!(
                failure.disposition,
                PolicyFailureDisposition::PausedTask,
                "{case}"
            );
        }
        PolicyExecutionOutcome::Succeeded { runtime_ms }
            if settled_after_ms <= RUNTIME_BUDGET_MS =>
        {
            assert!(*runtime_ms <= RUNTIME_BUDGET_MS, "{case}: {runtime_ms}");
        }
        outcome => panic!("{case}: the run's record: {outcome:?}"),
    }

    // The next cycle on the running host.
    let settled_at = clock
        .sample()
        .expect("sample the settlement's time")
        .unix_ms;
    let live_at = (settled_at + 1_000).max(context.admission().activity.next_eligible_unix_ms);
    advance_manual_clock_to(&clock, live_at);
    let live = read_cycle(
        &format!("{case}, live"),
        &host,
        live_at,
        52_002,
        PolicyTrigger::FactsChanged,
    );
    host.close()
        .unwrap_or_else(|error| panic!("{case}: close the host: {error}"));

    // The first cycle on a restart of the host on the same root.
    let restart_at = live_at + 1_000;
    advance_manual_clock_to(&clock, restart_at);
    let restarted = start_host(&root, &clock, &package, &state, instance);
    let after_restart = read_cycle(
        &format!("{case}, after a restart"),
        &restarted,
        restart_at,
        52_003,
        PolicyTrigger::Recovery,
    );
    restarted
        .close()
        .unwrap_or_else(|error| panic!("{case}: close the restarted host: {error}"));
    assert_eq!(
        live, after_restart,
        "{case}: the running host reads what a restart of it reads"
    );
    live
}

// A success over its runtime budget is recorded as `policy_runtime_budget_exceeded`; its pair has
// no outcome (the consumer reads it as unknown and is not dispatched) and is paused, and the next
// cycle evaluates with nothing fatal, live and after a restart alike.
#[test]
fn a_success_over_its_runtime_budget_leaves_no_outcome_and_the_runtime_running() {
    assert_eq!(
        settle_and_read("over its budget", OVER_BUDGET_MS),
        Reading {
            outcome_unknown: true,
            consumer_dispatched: false,
            pause_cause: Some(PauseCause::RuntimeBudgetExceeded.as_str().to_owned()),
        }
    );
}

// The control: the same success within its runtime budget keeps its outcome (the consumer is
// dispatched) and its pair is not paused, live and after a restart alike.
#[test]
fn the_same_success_within_its_runtime_budget_keeps_its_outcome() {
    assert_eq!(
        settle_and_read("within its budget", WITHIN_BUDGET_MS),
        Reading {
            outcome_unknown: false,
            consumer_dispatched: true,
            pause_cause: None,
        }
    );
}
