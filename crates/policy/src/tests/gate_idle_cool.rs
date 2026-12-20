// SPDX-License-Identifier: AGPL-3.0-only

// Idle plan first slice (0.12.181; the coordinator's ruling of 12-20; `contracts/runtime-config.md`,
// "What wakes an idle instance"): a decision its dispatch cooldown defers (`task_cooldown_active`)
// carries the cooldown's end beside its own wake, never serialized, for the host's idle plan alone;
// its own wake stays the earlier of that end and its trigger's next time, as before. A neutral
// catalog of one task X on instance A, its trigger either a regenerating pool's projection or a
// local clock, its cooldown ten minutes; the pair's latest dispatch 90 seconds before the round.
// Every expected value comes from the ruling and the contracts named here.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::selection_catalog::{DAY_MS, NOW, fact, instance};
use crate::{
    CandidateEligibility, CatalogDocumentSource, CatalogSources, CompiledCatalog, DecisionReason,
    EvaluationFacts, EvaluationResources, EvaluationTime, FactRefreshInputs, FactRefreshSettings,
    HostResourceSnapshot, ObservedFact, PolicyEvaluation, PolicyEvaluationError,
    SchedulingDecisionState, TaskDecision, TaskRuntimeSnapshot, TaskTerminalState, compile_catalog,
    evaluate_with_fact_refresh, project_fact_pools,
};

const A: &str = "instance-a";
const X: &str = "task.x";
const POOL: &str = "pool.stock";
const STOCK: &str = "resource.stock";
const CAPACITY: u64 = 100;
/// The pool regenerates one unit per complete period of six minutes.
const PERIOD_MS: u64 = 360_000;
/// The pool trigger: the pool's projected value is at least this.
const THRESHOLD: i64 = 38;
/// The clock trigger's interval: one minute.
const CLOCK_EVERY_MS: u64 = 60_000;
const COOLDOWN_MS: u64 = 600_000;
/// The round, fifteen seconds past NOW (no clock occurrence falls on it).
const AT: u64 = NOW + 15_000;
/// The pair's latest dispatch, 90 seconds before NOW: its cooldown ends at `COOLDOWN_END`.
const DISPATCHED: u64 = NOW - 90_000;
const COOLDOWN_END: u64 = DISPATCHED + COOLDOWN_MS;
/// The pool's reading, a minute before NOW: its next projection step is `POOL_STEP`.
const READ_AT: u64 = NOW - 60_000;
const POOL_STEP: u64 = READ_AT + PERIOD_MS;
/// The clock's next occurrence after `AT`.
const CLOCK_NEXT: u64 = NOW + CLOCK_EVERY_MS;
const COOLDOWN: &str = "task_cooldown_active";

// The pool's reading at or above the threshold makes the trigger true; the pair is in its cooldown.
// The decision is deferred with `task_cooldown_active`; its own wake is the earlier time, the pool's
// next projection step (five minutes after NOW, before the cooldown's end at eight and a half); its
// cooldown's end is carried apart and is not serialized.
#[test]
fn cool_t1_a_pool_trigger_in_its_cooldown_carries_the_cooldowns_end_beside_the_pools_step() {
    let evaluation = evaluate(
        &catalog(pool_trigger(), COOLDOWN_MS),
        vec![reading(50)],
        Some(DISPATCHED),
    );
    let cooling = decision(&evaluation);
    assert_eq!(
        cooling.state,
        SchedulingDecisionState::Deferred,
        "{cooling:?}"
    );
    assert_eq!(last_code(cooling), COOLDOWN, "{cooling:?}");
    assert_eq!(
        cooling.next_wake_unix_ms,
        Some(POOL_STEP),
        "the evaluator's own wake is unchanged: the pool's next step, the earlier"
    );
    assert_eq!(cooling.cooldown_until_unix_ms, Some(COOLDOWN_END));
    let written = serde_json::to_value(cooling).expect("the decision serializes");
    assert!(
        written.get("cooldown_until_unix_ms").is_none(),
        "never serialized: {written}"
    );
    let read_back: TaskDecision = serde_json::from_value(written).expect("the decision reads back");
    assert_eq!(read_back.cooldown_until_unix_ms, None);
}

// A local clock every minute, its latest occurrence unserved, so the trigger is true; the pair is in
// its cooldown. The decision's own wake is the clock's next occurrence (a minute after NOW), the
// earlier; its cooldown's end is carried apart.
#[test]
fn cool_t2_a_clock_trigger_in_its_cooldown_carries_the_cooldowns_end_beside_the_clocks_next_time() {
    let evaluation = evaluate(
        &catalog(clock_trigger(), COOLDOWN_MS),
        Vec::new(),
        Some(DISPATCHED),
    );
    let cooling = decision(&evaluation);
    assert_eq!(
        cooling.state,
        SchedulingDecisionState::Deferred,
        "{cooling:?}"
    );
    assert_eq!(last_code(cooling), COOLDOWN, "{cooling:?}");
    assert_eq!(cooling.next_wake_unix_ms, Some(CLOCK_NEXT));
    assert_eq!(cooling.cooldown_until_unix_ms, Some(COOLDOWN_END));
}

// No cooldown defers the decision: past its cooldown, never dispatched, or its trigger false while
// its cooldown runs. None carries a cooldown's end; the false trigger's wake is the pool's step.
#[test]
fn cool_t3_a_decision_its_cooldown_does_not_defer_carries_none() {
    let past = evaluate(
        &catalog(pool_trigger(), COOLDOWN_MS),
        vec![reading(50)],
        Some(AT - 2 * COOLDOWN_MS),
    );
    let never = evaluate(&catalog(clock_trigger(), COOLDOWN_MS), Vec::new(), None);
    for (case, evaluation) in [("past its cooldown", &past), ("never dispatched", &never)] {
        let decided = decision(evaluation);
        assert!(!codes(decided).contains(&COOLDOWN), "{case}: {decided:?}");
        assert_eq!(decided.cooldown_until_unix_ms, None, "{case}");
    }

    let below = evaluate(
        &catalog(pool_trigger(), COOLDOWN_MS),
        vec![reading(20)],
        Some(DISPATCHED),
    );
    let blocked = decision(&below);
    assert_eq!(
        blocked.state,
        SchedulingDecisionState::Blocked,
        "{blocked:?}"
    );
    assert_eq!(last_code(blocked), "trigger_false", "{blocked:?}");
    assert_eq!(blocked.next_wake_unix_ms, Some(POOL_STEP));
    assert_eq!(blocked.cooldown_until_unix_ms, None);
}

// The pool's reading of `value` at `READ_AT`, fresh for a day, at a confidence above the pool's
// minimum.
fn reading(value: i64) -> ObservedFact {
    let mut reading = fact(A, STOCK, value, READ_AT, Some(READ_AT + DAY_MS));
    reading.confidence_milli = 990;
    reading
}

fn pool_trigger() -> Value {
    json!({
        "kind": "resource_projection",
        "pool_id": POOL,
        "comparison": "greater_than_or_equal",
        "value": THRESHOLD
    })
}

fn clock_trigger() -> Value {
    json!({
        "kind": "clock",
        "schedule": {
            "kind": "interval",
            "clock_source": {"kind": "local"},
            "every_ms": CLOCK_EVERY_MS,
            "anchor_ms": 0
        }
    })
}

// Task X with `trigger` and `cooldown_ms`, producing the pool; the pool observes STOCK in A's scope
// as a `ledger_fact` pool and regenerates one unit per `PERIOD_MS`.
fn catalog(trigger: Value, cooldown_ms: u64) -> CompiledCatalog {
    let header = json!({
        "catalog_id": "fixture.idle-cool",
        "catalog_version": 1,
        "approval_refs": ["approval:fixture-idle-cool"]
    });
    let document = |member: &str, entries: Value| {
        let mut document = json!({
            "schema_version": crate::SCHEDULING_SCHEMA_VERSION,
            "catalog": header,
        });
        document[member] = entries;
        document
    };
    let task = json!({
        "id": X,
        "scope": {"kind": "game", "game_id": "game-a"},
        "entrypoint": {"operation_id": "operation.run"},
        "procedure_ref": "procedure.x",
        "priority": 100,
        "trigger": trigger,
        "feedback_stop": {
            "kind": "outcome",
            "task_id": X,
            "outcome_key": "completed",
            "comparison": "eq",
            "value": {"type": "boolean", "value": true}
        },
        "consumes": [],
        "produces": [{
            "pool_id": POOL,
            "direction": "produce",
            "amount": 1,
            "observation_source": "scan_verified",
            "confidence_milli": 1000
        }],
        "on_failure": {
            "action": "continue",
            "retry_limit": 2,
            "retry_backoff_ms": 30000,
            "escalation_threshold": 3
        },
        "sensitive": false,
        "next_run_clamp_ms": DAY_MS,
        "yield_points": [],
        "expected_duration_ms": 60000,
        "cooldown_ms": cooldown_ms,
        "load_profile": {"kind": "weighted", "cpu_milli": 200, "gpu_milli": 100, "io_milli": 300},
        "loop_budget": {"daily_limit": 24, "window_iteration_limit": 4, "max_runtime_ms": 300000},
        "strategic_weight_milli": 1000,
        "instance_overrides": []
    });
    let pool = json!({
        "id": POOL,
        "scope": {"kind": "instance", "instance_id": A},
        "capacity": CAPACITY,
        "projection": {"amount": 1, "per_ms": PERIOD_MS},
        "observation": {"kind": "fact", "fact_key": STOCK},
        "group_delay": {"minimum_delay_ms": 60000, "maximum_delay_ms": 300000},
        "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 900}
    });
    let profile = json!({
        "id": "fixture-activity",
        "scope": {"kind": "game", "game_id": "game-a"},
        "windows": [{
            "weekdays": [1, 2, 3, 4, 5, 6, 7],
            "utc_offset_minutes": 0,
            "start_minute_of_day": 0,
            "end_minute_of_day": 0
        }],
        "daily_budget": 24,
        "max_window_iterations": 4,
        "session_max_ms": 7200000,
        "detection_budget": {
            "window_dispatch_limit": 4,
            "window_runtime_ms": 300000,
            "expected_duration_ms": 60000
        },
        "minimum_interval_ms": 60000,
        "maximum_interval_ms": 300000,
        "seed_source": "ledger",
        "resample_policy": "same_round_stable",
        "importance_milli": 1000,
        "goals": []
    });
    let source = |name: &str, document: &Value| {
        CatalogDocumentSource::new(
            format!("memory://fixture/{name}.json"),
            serde_json::to_vec(document).expect("fixture document bytes"),
        )
    };
    compile_catalog(&CatalogSources {
        tasks: source("tasks", &document("tasks", json!([task]))),
        pools: source("pools", &document("pools", json!([pool]))),
        activity: source("activity", &document("profiles", json!([profile]))),
        timeline: source("timeline", &document("events", json!([]))),
        selection: None,
    })
    .unwrap_or_else(|failure| panic!("the catalog compiles: {:?}", failure.diagnostics()))
}

// The pair's state: its latest dispatch at `dispatched` settled a success; none: never dispatched.
fn task_state(dispatched: u64) -> TaskRuntimeSnapshot {
    TaskRuntimeSnapshot {
        task_id: X.to_owned(),
        instance_id: A.to_owned(),
        last_dispatched_unix_ms: Some(dispatched),
        eligible_since_unix_ms: Some(dispatched),
        terminal_state: Some(TaskTerminalState::Succeeded),
        completed_window: None,
        last_duration_ms: None,
        failure_streak: None,
        expected_runtime_ms: None,
        expected_runtime_runs: None,
        clock_owed: false,
    }
}

// One round at `AT` over `observed` and the pair's latest dispatch; the pool values are those the
// Runtime derives from the facts, A has its own host, no reader, and the Runtime admits every
// candidate.
fn evaluate(
    catalog: &CompiledCatalog,
    observed: Vec<ObservedFact>,
    dispatched: Option<u64>,
) -> PolicyEvaluation {
    let facts = EvaluationFacts {
        ledger_position: 7,
        fact_snapshot_id: "snapshot:fixture-idle-cool".to_owned(),
        facts: observed,
        outcomes: Vec::new(),
        tasks: dispatched.map(task_state).into_iter().collect(),
        instances: vec![instance(A, &[])],
        priority_offsets: Vec::new(),
    };
    let resources = project_fact_pools(
        catalog,
        &facts,
        &EvaluationResources {
            pools: Vec::new(),
            hosts: vec![HostResourceSnapshot {
                host_id: instance(A, &[]).host_id,
                cpu_available_milli: 1_000,
                gpu_available_milli: 1_000,
                io_available_milli: 1_000,
                host_responsiveness_basis_points: 10_000,
                third_party_pressure_basis_points: 0,
                heavy_dispatch_limit: 1,
                active_heavy_dispatches: 0,
                heavy_threshold_milli: crate::DEFAULT_HEAVY_THRESHOLD_MILLI,
            }],
        },
    );
    let inputs = FactRefreshInputs {
        settings: FactRefreshSettings {
            enabled: true,
            min_interval_ms: 300_000,
            daily_limit: 96,
            failure_backoff_ms: 600_000,
            max_consecutive_failures: 3,
            expected_duration_ms: crate::FACT_REFRESH_EXPECTED_DURATION_MS,
        },
        readers: Vec::new(),
        instance_facts_loaded_at_unix_ms: Some(NOW - DAY_MS),
        instance_holds: BTreeMap::new(),
        idle_closed: BTreeMap::new(),
    };
    evaluate_with_fact_refresh::<PolicyEvaluationError>(
        catalog,
        &facts,
        &resources,
        EvaluationTime {
            unix_ms: AT,
            monotonic_ms: AT,
        },
        11,
        &BTreeSet::new(),
        &inputs,
        |_| Ok(CandidateEligibility::Eligible),
    )
    .unwrap_or_else(|error| panic!("the round never fails: {error}"))
}

// Task X's decision on A.
fn decision(evaluation: &PolicyEvaluation) -> &TaskDecision {
    evaluation
        .decisions
        .iter()
        .find(|decision| decision.task_id == X && decision.instance_id.as_deref() == Some(A))
        .unwrap_or_else(|| panic!("a decision for {X} on {A}: {evaluation:#?}"))
}

fn code_of(reason: &DecisionReason) -> &str {
    reason.outcome.code().as_str()
}

fn codes(decision: &TaskDecision) -> Vec<&str> {
    decision.reasons.iter().map(code_of).collect()
}

fn last_code(decision: &TaskDecision) -> &str {
    decision.reasons.last().map_or("", code_of)
}
