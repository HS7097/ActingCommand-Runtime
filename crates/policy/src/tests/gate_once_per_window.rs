// SPDX-License-Identifier: AGPL-3.0-only

// The coordinator's ruling of 12-20 (contracts/scheduling/README.md, "Once per activity window";
// contracts/standard-pack-schedule.md, "`requires`" and "A task done once a day that the screen
// does not show"): `{"kind": "once_per_window"}` is true while the task's latest run on the instance
// has not settled as a success in the instance's current activity window, whatever its outcome
// key, and false once it has, waking at the window's end. It bounds the rule by itself.
// On the P-2a fixture (one task, one instance, its activity window open all day in UTC, so each
// window is one UTC day), no clock read; every instant is a fixed day and hour.
// - never run: due and dispatched, in V1 and V2 (t1);
// - a success on an end no stop names: not dispatched again in the window, the decision
//   `trigger_false`, waking at the window's end (t2); the next window dispatches it again (t3);
// - a failed or cancelled run leaves it due (t4);
// - under a `not` it is refused, `predicate_uncomputable` at the predicate (t5), and so it is in a
//   `feedback_stop`, at its root and through `any` and `all`, V1 and V2 alike (t10);
// - in an `all` beside a state condition both must hold (t6);
// - in an `any` after a reading that is true, a success does not keep it from the next window:
//   the no-progress guard holds it only while the reading alone makes it due (t7);
// - STOP-LINT counts it as a bound, TIME-LINT tells nothing of it (t8);
// - a `schedule.json` that writes one names `trigger_once_per_window` in `requires` (t9).

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

use actingcommand_contract::{
    STANDARD_PACK_SCHEDULE_FILE, StandardPackProblem, StandardPackRootBytes, StandardPackSchedule,
    parse_standard_pack_schedule, read_standard_pack_root,
};
use serde_json::{Value, json};

use super::gate_p2a::{
    FIRST, INSTANCE_A, SEED, at, catalog_of_version, decision, instance, last_reason, resources,
    task,
};
use crate::{
    BasisReading, CandidateEligibility, CatalogDiagnosticCode, CatalogDocumentSource,
    CatalogSources, ChainHandoverInputs, CompiledCatalog, CompletedActivityWindow, EvaluationFacts,
    FactRefreshInputs, FactRefreshReader, FactRefreshSettings, FactValue, InstanceHolds,
    NoProgressMemory, ObservedFact, ObservedOutcome, OwedReruns, PolicyEvaluation,
    PolicyEvaluationError, PredicateSpec, RemedyPlan, RunSlots, SCHEDULING_SCHEMA_VERSION,
    SCHEDULING_SCHEMA_VERSION_V2, SchedulingDecisionState, ScopeSelector, StandardPackBinding,
    StandardPackComposeFailure, StandardPackComposeInput, StandardPackComposition,
    StandardPackGameFiles, TRIGGER_ONCE_PER_WINDOW_SUBSYSTEM, TaskDecision, TaskRuntimeSnapshot,
    TaskTerminalState, compile_catalog, compose_standard_pack_rules, evaluate,
    evaluate_with_no_progress, standard_pack_ends_not_stopped, standard_pack_fixed_clocks,
};

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 86_400_000;
const GAME: &str = "game-a";
const SERVER: &str = "server-a";
const HOST: &str = "host.a";
const PACKAGE: &str = "fixture.daily";
const READER: &str = "fixture.reader";
// The fixture task's stop names its own outcome `completed`; its runs here end on another key.
const STOPPED_ON: &str = "completed";
// A count of the instance the state condition reads.
const COUNT: &str = "resource.neutral.count";
const TRIGGER_FALSE: &str = "trigger_false";
const FEEDBACK_STOP_TRUE: &str = "feedback_stop_true";
const NO_PROGRESS: &str = "policy_no_progress";

// Day one's window opens at DAY_ONE and ends at DAY_TWO, when day two's opens.
const DAY_ONE: u64 = 20_000 * DAY_MS;
const DAY_TWO: u64 = DAY_ONE + DAY_MS;
// A run dispatched on day one, its end two minutes later, an evaluation after it, an evaluation of
// day two.
const DISPATCHED: u64 = DAY_ONE + 10 * HOUR_MS;
const ENDED: u64 = DISPATCHED + 2 * MINUTE_MS;
const LATER: u64 = DAY_ONE + 12 * HOUR_MS;
const NEXT_DAY: u64 = DAY_TWO + 10 * HOUR_MS;
// The count's reading, before day one's first run.
const READ_AT: u64 = DAY_ONE + 9 * HOUR_MS;

// t1: a rule never run is due and dispatched, in a V2 and a V1 catalog alike.
#[test]
fn opw_t1_a_rule_never_run_is_due_and_dispatched() {
    for version in [SCHEDULING_SCHEMA_VERSION_V2, SCHEDULING_SCHEMA_VERSION] {
        let catalog = catalog_with(version, once());
        let round = evaluate_at(
            &catalog,
            facts_of(Vec::new(), Vec::new(), Vec::new()),
            LATER,
        );
        assert!(selected(&round), "{version}: {round:#?}");
    }
}

// t2: the run dispatched on day one succeeded on an end the rule's stop does not name (the
// Runtime projects the stop's key `false` for it): later that day the rule is not dispatched, its
// decision is `trigger_false`, not a stop, and the decision and the round wake at the window's end,
// the start of day two, not before.
#[test]
fn opw_t2_a_success_on_an_end_no_stop_names_holds_it_until_the_window_ends() {
    let catalog = catalog_with(SCHEDULING_SCHEMA_VERSION_V2, once());
    let round = evaluate_at(&catalog, after_run(TaskTerminalState::Succeeded), LATER);
    assert!(!selected(&round), "{round:#?}");
    let held = decision(&round, FIRST, INSTANCE_A);
    assert_eq!(held.state, SchedulingDecisionState::Blocked);
    assert_eq!(last_reason(held), TRIGGER_FALSE);
    assert!(
        !codes(held).contains(&FEEDBACK_STOP_TRUE),
        "{:?}",
        codes(held)
    );
    assert_eq!(held.next_wake_unix_ms, Some(DAY_TWO));
    assert_eq!(round.next_wake_unix_ms, Some(DAY_TWO));
}

// t3: the same run, evaluated on day two, past the window's boundary: the rule is due again and
// dispatched.
#[test]
fn opw_t3_the_next_window_dispatches_it_again() {
    let catalog = catalog_with(SCHEDULING_SCHEMA_VERSION_V2, once());
    let round = evaluate_at(&catalog, after_run(TaskTerminalState::Succeeded), NEXT_DAY);
    assert!(selected(&round), "{round:#?}");
}

// t4: a run that failed, or was cancelled, on day one is no success: later that day the rule is
// still due and dispatched (its retry and pacing are the Runtime's, as for every failure).
#[test]
fn opw_t4_a_failed_or_cancelled_run_leaves_it_due() {
    let catalog = catalog_with(SCHEDULING_SCHEMA_VERSION_V2, once());
    for terminal in [TaskTerminalState::Failed, TaskTerminalState::Cancelled] {
        let facts = facts_of(Vec::new(), Vec::new(), vec![ran(DISPATCHED, terminal)]);
        let round = evaluate_at(&catalog, facts, LATER);
        assert!(selected(&round), "{terminal:?}: {round:#?}");
        let due = decision(&round, FIRST, INSTANCE_A);
        assert!(!codes(due).contains(&TRIGGER_FALSE), "{terminal:?}");
    }
}

// t5: under a `not`, directly or below an `all` under it, the predicate is refused,
// `predicate_uncomputable` at the predicate, the only refusal.
#[test]
fn opw_t5_under_not_it_is_refused() {
    assert_eq!(
        refusals(not(once())),
        [(
            CatalogDiagnosticCode::PredicateUncomputable,
            "/tasks/0/trigger/predicate".to_owned()
        )]
    );
    assert_eq!(
        refusals(all(vec![once(), not(all(vec![once()]))])),
        [(
            CatalogDiagnosticCode::PredicateUncomputable,
            "/tasks/0/trigger/predicates/1/predicate/predicates/0".to_owned()
        )]
    );
}

// t10 (the coordinator's answer of 12-20): in a `feedback_stop` the predicate is refused,
// `predicate_uncomputable` at the predicate, the only refusal, at the stop's root and through an
// `any` and an `all`, in a V2 and a V1 catalog alike; one under a `not` there is refused once, by
// the `not`.
#[test]
fn opw_t10_in_a_feedback_stop_it_is_refused() {
    let own_end = || {
        json!({
            "kind": "outcome",
            "task_id": FIRST,
            "outcome_key": STOPPED_ON,
            "comparison": "eq",
            "value": {"type": "boolean", "value": true}
        })
    };
    for version in [SCHEDULING_SCHEMA_VERSION_V2, SCHEDULING_SCHEMA_VERSION] {
        for (stop, pointer) in [
            (once(), "/tasks/0/feedback_stop"),
            (
                any(vec![own_end(), once()]),
                "/tasks/0/feedback_stop/predicates/1",
            ),
            (
                all(vec![once(), own_end()]),
                "/tasks/0/feedback_stop/predicates/0",
            ),
            (
                any(vec![own_end(), not(once())]),
                "/tasks/0/feedback_stop/predicates/1/predicate",
            ),
        ] {
            assert_eq!(
                stop_refusals(version, stop.clone()),
                [(
                    CatalogDiagnosticCode::PredicateUncomputable,
                    pointer.to_owned()
                )],
                "{version}: {stop}"
            );
        }
    }
}

// t6: in an `all` beside a count of at least 1, both must hold: never run with the count 0 it is
// not due, with 1 it is; after a success on day one it is not due that day with the count 1; on day
// two it is again.
#[test]
fn opw_t6_in_an_all_the_state_condition_must_hold_too() {
    let catalog = catalog_with(
        SCHEDULING_SCHEMA_VERSION_V2,
        all(vec![once(), at_least_one(COUNT)]),
    );
    let none = evaluate_at(
        &catalog,
        facts_of(vec![count(0)], Vec::new(), Vec::new()),
        LATER,
    );
    assert!(!selected(&none), "{none:#?}");
    assert_eq!(
        last_reason(decision(&none, FIRST, INSTANCE_A)),
        TRIGGER_FALSE
    );
    let one = evaluate_at(
        &catalog,
        facts_of(vec![count(1)], Vec::new(), Vec::new()),
        LATER,
    );
    assert!(selected(&one), "{one:#?}");

    let done = |readings: Vec<ObservedFact>| {
        facts_of(
            readings,
            vec![stop_key_not_produced()],
            vec![ran(DISPATCHED, TaskTerminalState::Succeeded)],
        )
    };
    let same_day = evaluate_at(&catalog, done(vec![count(1)]), LATER);
    assert!(!selected(&same_day), "{same_day:#?}");
    assert_eq!(
        last_reason(decision(&same_day, FIRST, INSTANCE_A)),
        TRIGGER_FALSE
    );
    let next_day = evaluate_at(&catalog, done(vec![count(1)]), NEXT_DAY);
    assert!(selected(&next_day), "{next_day:#?}");
}

// t7: in an `any` whose first member, a count of at least 1, is true, beside the predicate. Each
// round runs the Runtime's memory as the host does. Day one's first dispatch is decided by the
// predicate (true, and the `any` holds by it alone): it arms no guard. Its success leaves the count
// at 5, so the count alone makes the rule due again that day: it is dispatched once more, decided by
// the count, which arms a guard on it; after that run, also without progress, it is held with
// `policy_no_progress`. On day two the predicate is true again and decides the `any`: the rule is
// not held but dispatched, and its guard is gone.
#[test]
fn opw_t7_an_any_with_a_reading_first_runs_again_in_the_next_window() {
    let catalog = catalog_with(
        SCHEDULING_SCHEMA_VERSION_V2,
        any(vec![at_least_one(COUNT), once()]),
    );
    let mut memory = NoProgressMemory::default();
    let first_at = DISPATCHED;
    let first_admitted = first_at + MINUTE_MS;
    let round = cycle(
        &catalog,
        &mut memory,
        &facts_of(vec![count(5)], Vec::new(), Vec::new()),
        first_at,
    );
    assert_eq!(dispatched(&round), [FIRST], "round 1: {round:#?}");
    admit(&mut memory, &round, first_admitted);
    assert!(
        memory.armed(FIRST, INSTANCE_A).is_none(),
        "a dispatch the predicate decided arms no guard"
    );

    let second_at = DAY_ONE + 11 * HOUR_MS;
    let second_admitted = second_at + MINUTE_MS;
    let after = |admitted: u64| {
        facts_of(
            vec![count(5)],
            vec![outcome_not_produced(admitted + 2 * MINUTE_MS)],
            vec![ran_at(
                admitted,
                admitted + 2 * MINUTE_MS,
                TaskTerminalState::Succeeded,
            )],
        )
    };
    let round = cycle(&catalog, &mut memory, &after(first_admitted), second_at);
    assert_eq!(dispatched(&round), [FIRST], "round 2: {round:#?}");
    admit(&mut memory, &round, second_admitted);
    let guard = memory
        .armed(FIRST, INSTANCE_A)
        .expect("a dispatch the count decided arms a guard");
    assert_eq!(
        guard.basis.readings,
        [BasisReading {
            scope: instance_scope(),
            fact_key: COUNT.to_owned(),
            value: Some(FactValue::Integer(5)),
            observed_at_unix_ms: Some(READ_AT),
            booked: false,
            stopped_on: None,
        }]
    );

    let round = cycle(
        &catalog,
        &mut memory,
        &after(second_admitted),
        DAY_ONE + 12 * HOUR_MS,
    );
    assert!(dispatched(&round).is_empty(), "round 3: {round:#?}");
    assert_eq!(
        last_reason(decision(&round, FIRST, INSTANCE_A)),
        NO_PROGRESS
    );
    assert!(memory.armed(FIRST, INSTANCE_A).is_some(), "the guard stays");

    let round = cycle(&catalog, &mut memory, &after(second_admitted), NEXT_DAY);
    assert_eq!(dispatched(&round), [FIRST], "day two: {round:#?}");
    assert!(
        !codes(decision(&round, FIRST, INSTANCE_A)).contains(&NO_PROGRESS),
        "day two"
    );
    assert!(
        memory.armed(FIRST, INSTANCE_A).is_none(),
        "day two releases the guard"
    );
}

// t8: STOP-LINT counts the predicate as a bound of the rule's own: a rule whose trigger is the
// predicate, holds it in an `all`, or is an `any` each of whose members bounds it, is told of no
// end and its package is not asked; an `any` beside an event's window is told. TIME-LINT tells
// nothing of it.
#[test]
fn opw_t8_stop_lint_counts_it_as_a_bound_and_time_lint_tells_nothing() {
    const RULE: &str = "fixture.rule";
    const NOTHING: &str = "nothing";
    let rule = |trigger: Value| {
        json!({
            "id": RULE,
            "package_id": format!("{RULE}.package"),
            "trigger": trigger,
            "feedback_stop": {
                "kind": "outcome",
                "task_id": RULE,
                "outcome_key": "done",
                "comparison": "eq",
                "value": {"type": "boolean", "value": true}
            }
        })
    };
    let window = json!({"kind": "timeline_active", "event_id": "fixture.window"});
    let reading = json!({
        "kind": "fact",
        "fact_key": "resource.neutral.points",
        "comparison": "eq",
        "value": {"type": "boolean", "value": true},
        "max_age_ms": null
    });
    for trigger in [
        once(),
        all(vec![window.clone(), once()]),
        any(vec![once(), reading]),
    ] {
        let schedule = read(rule(trigger.clone()));
        let mut asked = Vec::new();
        let found = standard_pack_ends_not_stopped(&schedule, |package_id| {
            asked.push(package_id.to_owned());
            Ok::<_, Infallible>(Some(vec![NOTHING.to_owned()]))
        })
        .unwrap_or_else(|never| match never {});
        assert!(found.is_empty(), "{trigger}: {found:?}");
        assert!(asked.is_empty(), "{trigger}: {asked:?}");
        assert!(
            standard_pack_fixed_clocks(&schedule).is_empty(),
            "{trigger}"
        );
    }
    let schedule = read(rule(any(vec![once(), window])));
    let found = standard_pack_ends_not_stopped(&schedule, |_| {
        Ok::<_, Infallible>(Some(vec![NOTHING.to_owned()]))
    })
    .unwrap_or_else(|never| match never {});
    assert_eq!(
        found
            .iter()
            .map(|end| (end.task_id.as_str(), end.outcome_key.as_str()))
            .collect::<Vec<_>>(),
        [(RULE, NOTHING)]
    );
}

// t9: a `schedule.json` whose rule's trigger holds the predicate (here in an `any`, beside a
// weekly clock) names `trigger_once_per_window` in `requires`. Without it the composer refuses the
// file `schedule_invalid` at the predicate, with no manifest as with a Runtime's. With it the file
// composes and the composed trigger holds the predicate. A Runtime whose manifest does not name the
// subsystem refuses the file at its `requires` entry (`schedule_requires_missing`); one that names
// it composes it.
#[test]
fn opw_t9_a_schedule_that_writes_it_names_trigger_once_per_window() {
    let weekly = json!({
        "kind": "clock",
        "schedule": {
            "kind": "weekly",
            "clock_source": {
                "kind": "server",
                "timezone_id": "etc/utc",
                "utc_offset_minutes": 0,
                "dst_offset_minutes": 0,
                "maintenance_drift_ms": 0
            },
            "weekday": 2,
            "minute_of_day": 420
        }
    });
    let trigger = any(vec![weekly, once()]);
    assert_eq!(
        refused(compose_file(&schedule_file(trigger.clone(), &[]), None)),
        (
            StandardPackProblem::ScheduleInvalid,
            "/rules/0/trigger/predicates/1".to_owned()
        )
    );

    let named = schedule_file(trigger, &[TRIGGER_ONCE_PER_WINDOW_SUBSYSTEM]);
    let composed = compose_file(&named, None)
        .unwrap_or_else(|failure| panic!("the file names the subsystem: {failure}"));
    assert_eq!(
        composed.games()[0].requires,
        [TRIGGER_ONCE_PER_WINDOW_SUBSYSTEM]
    );
    let catalog = composed.compiled().catalog();
    let PredicateSpec::Any { predicates } = &catalog.tasks.tasks[0].trigger else {
        panic!("the composed trigger: {:?}", catalog.tasks.tasks[0].trigger);
    };
    assert_eq!(predicates[1], PredicateSpec::OncePerWindow {});

    let older = BTreeSet::from(["standard_pack_schedule".to_owned()]);
    assert_eq!(
        refused(compose_file(&named, Some(&older))),
        (
            StandardPackProblem::ScheduleRequiresMissing,
            "/requires/0".to_owned()
        )
    );
    let this_build = BTreeSet::from([
        "standard_pack_schedule".to_owned(),
        TRIGGER_ONCE_PER_WINDOW_SUBSYSTEM.to_owned(),
    ]);
    let accepted = compose_file(&named, Some(&this_build))
        .unwrap_or_else(|failure| panic!("a Runtime that names it composes it: {failure}"));
    assert_eq!(
        accepted.games()[0].requires,
        [TRIGGER_ONCE_PER_WINDOW_SUBSYSTEM]
    );
}

// ---- Fixtures ----

fn once() -> Value {
    json!({"kind": "once_per_window"})
}

fn not(predicate: Value) -> Value {
    json!({"kind": "not", "predicate": predicate})
}

fn all(predicates: Vec<Value>) -> Value {
    json!({"kind": "all", "predicates": predicates})
}

fn any(predicates: Vec<Value>) -> Value {
    json!({"kind": "any", "predicates": predicates})
}

// Due while instance A's `key` is at least 1.
fn at_least_one(key: &str) -> Value {
    json!({
        "kind": "fact",
        "scope": {"kind": "instance", "instance_id": INSTANCE_A},
        "fact_key": key,
        "comparison": "greater_than_or_equal",
        "value": {"type": "integer", "value": 1},
        "max_age_ms": null
    })
}

fn instance_scope() -> ScopeSelector {
    ScopeSelector::Instance {
        instance_id: INSTANCE_A.to_owned(),
    }
}

// Instance A's count, read before day one's first run.
fn count(value: i64) -> ObservedFact {
    ObservedFact {
        scope: instance_scope(),
        fact_key: COUNT.to_owned(),
        value: FactValue::Integer(value),
        observed_at_unix_ms: READ_AT,
        expires_at_unix_ms: None,
        confidence_milli: 1_000,
    }
}

// The id of the activity window of the day `at` lies in (the fixture profile's one window).
fn window_of(at: u64) -> String {
    format!("fixture-activity:{}:0", at / DAY_MS)
}

// The pair's latest run, dispatched at `dispatched`, settled two minutes later as `terminal`.
fn ran(dispatched: u64, terminal: TaskTerminalState) -> TaskRuntimeSnapshot {
    ran_at(dispatched, dispatched + 2 * MINUTE_MS, terminal)
}

// The pair's latest run, dispatched at `dispatched` and settled at `ended` as `terminal`, in the
// window of `dispatched`'s day, as the Runtime projects it.
fn ran_at(dispatched: u64, ended: u64, terminal: TaskTerminalState) -> TaskRuntimeSnapshot {
    TaskRuntimeSnapshot {
        task_id: FIRST.to_owned(),
        instance_id: INSTANCE_A.to_owned(),
        last_dispatched_unix_ms: Some(dispatched),
        eligible_since_unix_ms: None,
        terminal_state: Some(terminal),
        completed_window: Some(CompletedActivityWindow {
            window_id: window_of(dispatched),
            completed_at_unix_ms: ended,
        }),
        last_duration_ms: None,
        failure_streak: None,
        expected_runtime_ms: None,
        expected_runtime_runs: None,
        clock_owed: false,
    }
}

// The record the Runtime projects for the stop's key a successful run settled at `ended` did not
// produce: `false`, in that run's window.
fn outcome_not_produced(ended: u64) -> ObservedOutcome {
    ObservedOutcome {
        task_id: FIRST.to_owned(),
        instance_id: INSTANCE_A.to_owned(),
        outcome_key: STOPPED_ON.to_owned(),
        value: FactValue::Boolean(false),
        observed_at_unix_ms: ended,
        expires_at_unix_ms: None,
        activity_window_id: Some(window_of(ended)),
    }
}

// The same record for the run of `ran(DISPATCHED, …)`.
fn stop_key_not_produced() -> ObservedOutcome {
    outcome_not_produced(ENDED)
}

// The facts after day one's run settled as `terminal`; a success projects the stop's key `false`.
fn after_run(terminal: TaskTerminalState) -> EvaluationFacts {
    let outcomes = if terminal == TaskTerminalState::Succeeded {
        vec![stop_key_not_produced()]
    } else {
        Vec::new()
    };
    facts_of(Vec::new(), outcomes, vec![ran(DISPATCHED, terminal)])
}

fn facts_of(
    readings: Vec<ObservedFact>,
    outcomes: Vec<ObservedOutcome>,
    tasks: Vec<TaskRuntimeSnapshot>,
) -> EvaluationFacts {
    EvaluationFacts {
        ledger_position: 7,
        fact_snapshot_id: "snapshot:fixture-once-per-window".to_owned(),
        facts: readings,
        outcomes,
        tasks,
        instances: vec![instance(INSTANCE_A, HOST)],
        priority_offsets: Vec::new(),
    }
}

// P-2a's catalog of `version` with its one task `FIRST` due by `trigger`, its activity window open
// all day.
fn catalog_with(version: &str, trigger: Value) -> CompiledCatalog {
    catalog_of_version(version, vec![task(FIRST, trigger, 4, json!([]))], 0, 0)
}

// What the compiler refuses of a V2 catalog whose task's trigger is `trigger`: each diagnostic's
// code and pointer.
fn refusals(trigger: Value) -> Vec<(CatalogDiagnosticCode, String)> {
    refusals_of(
        SCHEDULING_SCHEMA_VERSION_V2,
        task(FIRST, trigger, 4, json!([])),
    )
}

// What the compiler refuses of a catalog of `version` whose task, due by the predicate, stops by
// `feedback_stop`: each diagnostic's code and pointer.
fn stop_refusals(version: &str, feedback_stop: Value) -> Vec<(CatalogDiagnosticCode, String)> {
    let mut entry = task(FIRST, once(), 4, json!([]));
    entry["feedback_stop"] = feedback_stop;
    refusals_of(version, entry)
}

// What the compiler refuses of a catalog of `version` whose one task is `entry`: each
// diagnostic's code and pointer.
fn refusals_of(version: &str, entry: Value) -> Vec<(CatalogDiagnosticCode, String)> {
    let header = json!({
        "catalog_id": "fixture.once-per-window",
        "catalog_version": 1,
        "approval_refs": ["approval:fixture-once-per-window"]
    });
    let document = |member: &str, entries: Value| {
        let mut document = json!({"schema_version": version, "catalog": header});
        document[member] = entries;
        document
    };
    let source = |name: &str, document: &Value| {
        CatalogDocumentSource::new(
            format!("memory://fixture-once-per-window/{name}.json"),
            serde_json::to_vec(document).expect("fixture document bytes"),
        )
    };
    let profile = json!({
        "id": "fixture-activity",
        "scope": {"kind": "game", "game_id": GAME},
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
    compile_catalog(&CatalogSources {
        tasks: source("tasks", &document("tasks", json!([entry]))),
        pools: source("pools", &document("pools", json!([]))),
        activity: source("activity", &document("profiles", json!([profile]))),
        timeline: source("timeline", &document("events", json!([]))),
        selection: None,
    })
    .expect_err("the predicate is refused")
    .diagnostics()
    .iter()
    .map(|diagnostic| (diagnostic.code, diagnostic.json_path.clone()))
    .collect()
}

fn evaluate_at(catalog: &CompiledCatalog, facts: EvaluationFacts, now: u64) -> PolicyEvaluation {
    let hosts = resources(&facts.instances);
    evaluate(catalog, &facts, &hosts, at(now), SEED)
        .unwrap_or_else(|error| panic!("at {now}: the fixture evaluates: {error:?}"))
}

// Whether the evaluation dispatches the pair.
fn selected(evaluation: &PolicyEvaluation) -> bool {
    evaluation
        .dispatch_intents
        .iter()
        .any(|intent| intent.task_id == FIRST && intent.instance_id == INSTANCE_A)
}

fn dispatched(evaluation: &PolicyEvaluation) -> Vec<&str> {
    evaluation
        .dispatch_intents
        .iter()
        .map(|intent| intent.task_id.as_str())
        .collect()
}

fn codes(decision: &TaskDecision) -> Vec<&str> {
    decision
        .reasons
        .iter()
        .map(|reason| reason.outcome.code().as_str())
        .collect()
}

// The fact refresh at its starting defaults, A's maintenance package marking the count.
fn refresh_inputs() -> FactRefreshInputs {
    FactRefreshInputs {
        settings: FactRefreshSettings {
            enabled: true,
            min_interval_ms: 300_000,
            daily_limit: 96,
            failure_backoff_ms: 600_000,
            max_consecutive_failures: 3,
            expected_duration_ms: crate::FACT_REFRESH_EXPECTED_DURATION_MS,
        },
        readers: vec![FactRefreshReader {
            instance_id: INSTANCE_A.to_owned(),
            package_id: READER.to_owned(),
            marked_keys: BTreeSet::from([COUNT.to_owned()]),
            dispatched_today: 0,
            last_failure_code: None,
            problem: None,
            runs: Vec::new(),
        }],
        instance_facts_loaded_at_unix_ms: Some(DAY_ONE - DAY_MS),
        instance_holds: BTreeMap::new(),
        idle_closed: BTreeMap::new(),
    }
}

// One evaluated cycle at `at`, as the host runs it: the memory observes `facts`, the round
// evaluates with the armed guards, the memory forgets the guards the round released and captures
// the basis of each new intent; the Runtime admits every candidate.
fn cycle(
    catalog: &CompiledCatalog,
    memory: &mut NoProgressMemory,
    facts: &EvaluationFacts,
    at_ms: u64,
) -> PolicyEvaluation {
    let hosts = resources(&facts.instances);
    memory
        .observe(catalog, facts, at(at_ms), |alias| alias == INSTANCE_A)
        .unwrap_or_else(|error| panic!("the memory observes: {error}"));
    let guards = memory.guards();
    let round = evaluate_with_no_progress::<PolicyEvaluationError>(
        catalog,
        facts,
        &hosts,
        at(at_ms),
        SEED,
        &BTreeSet::new(),
        &refresh_inputs(),
        &RemedyPlan::default(),
        &ChainHandoverInputs::default(),
        &RunSlots::default(),
        &OwedReruns::default(),
        &InstanceHolds::default(),
        &guards,
        |_, _, _| Ok(false),
        |_| Ok(CandidateEligibility::Eligible),
    )
    .unwrap_or_else(|error| panic!("the round evaluates: {error}"));
    memory.forget_released(&guards);
    memory
        .capture(
            catalog,
            facts,
            &hosts,
            at(at_ms),
            &round.dispatch_intents,
            |alias| alias == INSTANCE_A,
        )
        .unwrap_or_else(|error| panic!("the memory captures: {error}"));
    round
}

// The admission of the pair's intent of `round` at `at_ms`, which arms its guard when its basis
// was captured.
fn admit(memory: &mut NoProgressMemory, round: &PolicyEvaluation, at_ms: u64) {
    let intent = round
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == FIRST)
        .unwrap_or_else(|| panic!("{FIRST} has an intent"));
    memory.admit(FIRST, INSTANCE_A, &intent.decision_id, at_ms);
}

fn read(rule: Value) -> StandardPackSchedule {
    let document = json!({"schema_version": "actingcommand.schedule.v1", "rules": [rule]});
    parse_standard_pack_schedule(&serde_json::to_vec(&document).expect("schedule bytes"))
        .unwrap_or_else(|issue| panic!("the schedule reads: {issue}"))
}

// A `schedule.json` rule running [`PACKAGE`]: P-2a's task without scope, entrypoint, procedure
// and instance overrides, with `package_id`, triggered by `trigger`.
fn schedule_rule(trigger: Value) -> Value {
    let mut rule = task(PACKAGE, trigger, 4, json!([]));
    let members = rule.as_object_mut().expect("a task object");
    for member in ["scope", "entrypoint", "procedure_ref", "instance_overrides"] {
        members.shift_remove(member);
    }
    members.insert("package_id".to_owned(), json!(PACKAGE));
    rule
}

// The game root's `schedule.json`: the one rule triggered by `trigger`, and `requires`.
fn schedule_file(trigger: Value, requires: &[&str]) -> Value {
    json!({
        "schema_version": "actingcommand.schedule.v1",
        "requires": requires,
        "rules": [schedule_rule(trigger)]
    })
}

// Composes `file` in the fixture game root (its bundle lists the one package) for the one bound
// instance; with `subsystems`, a Runtime manifest checks `requires`.
fn compose_file(
    file: &Value,
    subsystems: Option<&BTreeSet<String>>,
) -> Result<StandardPackComposition, StandardPackComposeFailure> {
    let bundle = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": [{
            "package_id": PACKAGE,
            "server": SERVER,
            "entry_task_id": "task",
            "path": format!("packs/{PACKAGE}"),
            "file_count": 1,
            "byte_count": 64
        }]
    }))
    .expect("bundle bytes");
    let root = read_standard_pack_root(
        StandardPackRootBytes {
            bundle: Some(bundle.as_slice()),
            ..StandardPackRootBytes::default()
        },
        GAME,
    )
    .unwrap_or_else(|issue| panic!("the root reads: {issue}"))
    .expect("the root holds bundle.json");
    let bytes = serde_json::to_vec(file).expect("schedule bytes");
    let irreversible = super::readable_root(&root);
    let games = BTreeMap::from([(
        GAME.to_owned(),
        StandardPackGameFiles {
            schedule: &bytes,
            root: &root,
            maintenance: &[],
            irreversible: &irreversible,
            catalog: None,
        },
    )]);
    let instances = BTreeMap::from([(
        INSTANCE_A.to_owned(),
        StandardPackBinding {
            game_id: GAME.to_owned(),
            server_id: SERVER.to_owned(),
        },
    )]);
    compose_standard_pack_rules(&StandardPackComposeInput {
        instances: &instances,
        games: &games,
        subsystems,
        catalog_version: 1,
    })
}

// The one refusal of a composition that must fail: its problem and pointer in the game's file.
fn refused(
    composed: Result<StandardPackComposition, StandardPackComposeFailure>,
) -> (StandardPackProblem, String) {
    let failure = match composed {
        Ok(_) => panic!("the schedule is refused"),
        Err(failure) => failure,
    };
    assert_eq!(failure.issues().len(), 1, "one refusal: {failure}");
    let issue = &failure.issues()[0];
    assert_eq!(issue.game_id.as_deref(), Some(GAME));
    assert_eq!(issue.issue.file, STANDARD_PACK_SCHEDULE_FILE);
    (issue.issue.problem, issue.issue.pointer.clone())
}
