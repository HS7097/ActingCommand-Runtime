// SPDX-License-Identifier: AGPL-3.0-only

// D2-S4 gate tests (Workflow #384; `rd-1009/d2/model-d2-fact-refresh.md` v1.4.2 §8, rows T18 to
// T28; policy gate key 46): the scheduler's fact refresh. A candidate that reads an unknown
// realistic instance fact is deferred under one registered reason per key, and the instance's
// recognition maintenance package R_I is requested for the keys its marks write, through the
// same allocation as every candidate. Each affected candidate takes the first row of the table
// of model §3.7 that matches. Every expected value comes from the model row named on each test.
//
// T29 (a blackout period) and T30 (the schedulable-pack state) need the gates of the
// scheduling-rules slices that bring them (SR-4b, SR-11); neither gate is on main, so neither row
// has a test here.

use std::collections::{BTreeMap, BTreeSet};

use actingcommand_contract::outcome::{Category, Code, Outcome};
use serde_json::{Map, Value, json};

use super::selection_catalog::{
    DAY_MS, HOUR_MS, NOW, at_least, catalog, drop_candidate, fact, fact_ref, field_ref, gate,
    instance, integer_fact, selection,
};
use crate::{
    CandidateEligibility, CatalogDocumentSource, CatalogSources, CompiledCatalog,
    CompletedActivityWindow, DecisionReason, DecisionReasonChain, DispatchIntent, EvaluationFacts,
    EvaluationResources, EvaluationTime, FACT_REFRESH_OPERATION_ID, FACT_REFRESH_PROCEDURE_REF,
    FACT_REFRESH_TASK_ID, FactRefreshInputs, FactRefreshReader, FactRefreshSettings, FactValue,
    HostResourceSnapshot, IdleClosed, InstanceHold, InstanceSnapshot, ObservedFact,
    PolicyEvaluation, PolicyEvaluationError, SchedulingDecisionState, TaskDecision,
    TaskRuntimeSnapshot, TaskTerminalState, compile_catalog, evaluate_with_fact_refresh,
};
// Workflow #411 ruling 77 A (P18): the suggestion that names the key, and the limit of a paused
// reader.
use crate::{DetectionSuggestion, RefreshLimit, ScopeSelector};
// Workflow #427-B: T28 runs with the shared run limits.
use crate::{ChainHandoverInputs, RemedyPlan, RunSlots, evaluate_with_run_slots};
// #503 REFRESH-MISS: the reader's settled runs.
use crate::RefreshRun;

const ALPHA: &str = "task.alpha";
const X: &str = "task.x";
const Y: &str = "task.y";
const A: &str = "instance-a";
const B: &str = "instance-b";
// A realistic key: an instance fact recognition writes (model §3.1).
const STOCK: &str = "resource.stock";
// An instruction key nobody gave for A.
const MANUAL: &str = "session.manual_request";
// A's recognition maintenance package R_I; its marks write STOCK.
const READER: &str = "package.reader-a";
const REQUESTED: &str = "fact_refresh_requested";
const PENDING: &str = "fact_refresh_pending";
const UNRESOLVED: &str = "fact_refresh_unresolved";
const EXHAUSTED: &str = "fact_refresh_exhausted";
const COOLDOWN: &str = "task_cooldown_active";
const ALREADY_SELECTED: &str = "instance_already_selected";
// Workflow #427-B: the shared limit T28 meets (`host_budget_deferred` is retired).
const CONCURRENT_RUNS: &str = "policy_concurrent_runs_deferred";
const TRIGGER_UNKNOWN: &str = "trigger_unknown";
// The closure's positions 1-2, registered by runtime-host (model-369-queue.md W-1; Workflow
// #191 ps1).
const HELD: &str = "dispatch_instance_held";
const PAUSED: &str = "dispatch_paused_instance";
// IDLE-1P (#405): the reason and gate of an instance the idle action closed, registered by
// runtime-host.
const IDLE: &str = "instance_idle_action";
// A failure a navigation package's run ends with (the contract's registered code).
const NAVIGATION_FAILED: &str = "navigation_arrival_failed";
// The starting defaults of `scheduling.fact_refresh.*` (model §3.4).
const MIN_INTERVAL_MS: u64 = 300_000;
const DAILY_LIMIT: u32 = 96;
const BACKOFF_MS: u64 = 600_000;
const MAX_FAILURES: u32 = 3;
// The fixture's activity profile is open all day at UTC+0: the next activity day starts at the
// next midnight after NOW.
const NEXT_DAY: u64 = (NOW / DAY_MS + 1) * DAY_MS;

// T18 (D2M:598; §3.4; 簿 L704): A's K has expired, A's reader is bound and A is free. A's one
// intent this round is R_I, requested for {K} with `fact_refresh_requested` in its reason chain
// (with the document rule that read K, §7.1); A's candidate that reads K waits under
// `fact_refresh_pending` naming R_I; B runs as usual.
#[test]
fn gate_d2_t18_an_unknown_key_dispatches_the_reader_and_its_candidate_waits_for_it() {
    let evaluation = evaluate_stock(&inputs(vec![reader(0, None)]), Vec::new(), NOW);

    let on_a = intents_on(&evaluation, A);
    assert_eq!(on_a.len(), 1, "{:#?}", evaluation.dispatch_intents);
    let refresh = on_a[0];
    assert_eq!(refresh.task_id, FACT_REFRESH_TASK_ID);
    assert_eq!(refresh.procedure_ref, FACT_REFRESH_PROCEDURE_REF);
    assert_eq!(refresh.operation_id, FACT_REFRESH_OPERATION_ID);
    let requested = chain_of(&evaluation, refresh)
        .reasons
        .iter()
        .filter(|reason| code_of(reason) == REQUESTED)
        .collect::<Vec<_>>();
    assert_eq!(requested.len(), 1, "the key set is {{K}}");
    assert_values(
        requested[0],
        &[
            ("instance_id", json!(A)),
            ("fact_key", json!(STOCK)),
            ("unknown_reason", json!("fact_expired")),
            ("rule_id", json!("gate-stock")),
        ],
    );

    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(waiting.state, SchedulingDecisionState::Deferred);
    assert_eq!(refresh_codes(waiting), [PENDING]);
    assert_values(coded(waiting, PENDING)[0], &pending(None, None, None));
    assert!(has_intent(&evaluation, ALPHA, B), "B runs as usual");
    assert!(refresh_codes(decision(&evaluation, ALPHA, B)).is_empty());
}

// T19 (D2M:599; §3.8): the round after R_I's reading landed (A's K fresh again, R_I settled just
// before) scores A's candidate as usual and dispatches it; no reason of the fact refresh is left.
#[test]
fn gate_d2_t19_the_round_after_the_reading_scores_and_dispatches_the_candidate() {
    let catalog = catalog(&[(ALPHA, 100)], Some(&stock_document()));
    let evaluation = evaluate(
        &catalog,
        &[instance(A, &[]), instance(B, &[])],
        vec![fresh_stock(A, NOW - 30_000), fresh_stock(B, NOW - 60_000)],
        vec![refresh_state(
            NOW - 90_000,
            TaskTerminalState::Succeeded,
            Some(NOW - 60_000),
            0,
        )],
        &inputs(vec![reader(1, None)]),
        NOW,
    );
    assert!(has_intent(&evaluation, ALPHA, A));
    assert!(refresh_codes(decision(&evaluation, ALPHA, A)).is_empty());
    assert!(
        evaluation
            .decisions
            .iter()
            .all(|decision| decision.task_id != FACT_REFRESH_TASK_ID),
        "nothing requests the reader"
    );
}

// T20 (D2M:600; §3.4; #369 W-1; 调 §5.2, v1.3 核 18): A is held by a ladder rung or a direct run:
// A's candidate carries only `dispatch_instance_held`, no reason of the fact refresh, and no R_I
// is planned or dispatched. The round the key returns dispatches R_I. A paused instance alike.
#[test]
fn gate_d2_t20_a_held_or_paused_instance_raises_no_demand_until_its_key_returns() {
    for hold in [HELD, PAUSED] {
        let mut held = inputs(vec![reader(0, None)]);
        held.instance_holds
            .insert(A.to_owned(), instance_hold(hold));
        let evaluation = evaluate_stock(&held, Vec::new(), NOW);
        let waiting = decision(&evaluation, ALPHA, A);
        assert_eq!(waiting.state, SchedulingDecisionState::Deferred);
        assert_eq!(last_code(waiting), hold, "{hold}");
        assert!(refresh_codes(waiting).is_empty(), "{hold}");
        assert!(intents_on(&evaluation, A).is_empty(), "{hold}");
        assert!(
            refresh_decision(&evaluation, A).is_none(),
            "{hold}: no R_I candidate"
        );
        assert!(has_intent(&evaluation, ALPHA, B), "{hold}");
    }

    let released = evaluate_stock(&inputs(vec![reader(0, None)]), Vec::new(), NOW);
    assert_eq!(refresh_intents_on(&released, A), 1);
}

// T21 (D2M:601; §3.9 item 5; D1): within `min_interval_ms` of R_I's last dispatch (which read K;
// K has since expired) A's candidate waits, `fact_refresh_pending` with the interval's gate and its
// end as the wake. Rounds the interval does not end (B's facts changing) dispatch nothing on A;
// the round at its end dispatches exactly one R_I.
#[test]
fn gate_d2_t21_the_minimum_interval_holds_the_reader_back_until_it_ends() {
    let dispatched = NOW - 60_000;
    let interval_end = dispatched + MIN_INTERVAL_MS;
    let tasks = || {
        vec![refresh_state(
            dispatched,
            TaskTerminalState::Succeeded,
            Some(dispatched + 10_000),
            0,
        )]
    };
    // K was written by that run and has expired since.
    let read_then_expired = || fact(A, STOCK, 5, dispatched + 20_000, Some(NOW - 1_000));

    let evaluation = evaluate(
        &stock_catalog(),
        &[instance(A, &[]), instance(B, &[])],
        vec![read_then_expired(), fresh_stock(B, NOW - 60_000)],
        tasks(),
        &inputs(vec![reader(1, None)]),
        NOW,
    );
    assert!(intents_on(&evaluation, A).is_empty());
    assert_eq!(
        last_code(refresh_decision(&evaluation, A).expect("R_I's decision")),
        COOLDOWN
    );
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [PENDING]);
    assert_values(
        coded(waiting, PENDING)[0],
        &pending(Some(COOLDOWN), None, Some(interval_end)),
    );
    assert!(
        evaluation
            .next_wake_unix_ms
            .is_some_and(|wake| wake <= interval_end)
    );

    for (round, at) in [NOW + 60_000, NOW + 120_000, NOW + 180_000]
        .into_iter()
        .enumerate()
    {
        let mut changed = fresh_stock(B, at - 1_000);
        changed.value = FactValue::Integer(10 + i64::try_from(round).expect("round"));
        let evaluation = evaluate(
            &stock_catalog(),
            &[instance(A, &[]), instance(B, &[])],
            vec![read_then_expired(), changed],
            tasks(),
            &inputs(vec![reader(1, None)]),
            at,
        );
        assert!(intents_on(&evaluation, A).is_empty(), "round at {at}");
    }

    let evaluation = evaluate(
        &stock_catalog(),
        &[instance(A, &[]), instance(B, &[])],
        vec![read_then_expired(), fresh_stock(B, NOW - 60_000)],
        tasks(),
        &inputs(vec![reader(1, None)]),
        interval_end,
    );
    assert_eq!(intents_on(&evaluation, A).len(), 1);
    assert_eq!(refresh_intents_on(&evaluation, A), 1);
}

// T22 (D2M:602; §3.7 row 4): R_I's dispatches today reached `daily_limit`: A's candidate is
// `fact_refresh_exhausted(refresh_limit=daily_limit)`, waking the next day; B is unaffected. With
// the limit raised the next round dispatches R_I, without a restart.
#[test]
fn gate_d2_t22_the_daily_limit_exhausts_the_reader_until_the_next_day_or_a_higher_limit() {
    let tasks = vec![refresh_state(
        NOW - HOUR_MS,
        TaskTerminalState::Succeeded,
        Some(NOW - HOUR_MS + 30_000),
        0,
    )];
    let evaluation = evaluate_stock(&inputs(vec![reader(DAILY_LIMIT, None)]), tasks.clone(), NOW);
    assert!(intents_on(&evaluation, A).is_empty());
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [EXHAUSTED]);
    assert_values(
        coded(waiting, EXHAUSTED)[0],
        &exhausted("daily_limit", Some(NEXT_DAY)),
    );
    assert!(has_intent(&evaluation, ALPHA, B));

    let mut raised = inputs(vec![reader(DAILY_LIMIT, None)]);
    raised.settings.daily_limit = DAILY_LIMIT + 1;
    let evaluation = evaluate_stock(&raised, tasks, NOW);
    assert_eq!(refresh_intents_on(&evaluation, A), 1);
}

// T23 (D2M:603; §3.7 row 5): R_I's latest dispatch settled successfully after L. (a) K missing, or
// its record older than that dispatch: `fact_refresh_unresolved`, waking when the interval ends;
// the round the interval ends selects R_I again: `fact_refresh_pending`. (b) K read after the
// dispatch but below the document's confidence floor: unresolved. A record R_I wrote that merely
// expired: pending.
#[test]
fn gate_d2_t23_a_successful_reader_that_left_the_key_unknown_is_unresolved() {
    let dispatched = NOW - 60_000;
    let interval_end = dispatched + MIN_INTERVAL_MS;
    let tasks = || {
        vec![refresh_state(
            dispatched,
            TaskTerminalState::Succeeded,
            Some(dispatched + 10_000),
            0,
        )]
    };
    let round = |a_stock: Option<ObservedFact>, at: u64| {
        let mut facts = vec![fresh_stock(B, NOW - 60_000)];
        facts.extend(a_stock);
        evaluate(
            &stock_catalog(),
            &[instance(A, &[]), instance(B, &[])],
            facts,
            tasks(),
            &inputs(vec![reader(1, None)]),
            at,
        )
    };

    for (case, a_stock, unknown_reason) in [
        ("missing", None, "fact_missing"),
        (
            "older than the dispatch",
            Some(fact(
                A,
                STOCK,
                5,
                dispatched - 60_000,
                Some(dispatched - 30_000),
            )),
            "fact_expired",
        ),
        (
            "below the floor",
            Some(ObservedFact {
                confidence_milli: 100,
                ..fact(A, STOCK, 5, dispatched + 30_000, Some(NOW + HOUR_MS))
            }),
            "fact_low_confidence",
        ),
    ] {
        let evaluation = round(a_stock, NOW);
        let waiting = decision(&evaluation, ALPHA, A);
        assert_eq!(refresh_codes(waiting), [UNRESOLVED], "{case}");
        assert_values(
            coded(waiting, UNRESOLVED)[0],
            &[
                ("instance_id", json!(A)),
                ("fact_key", json!(STOCK)),
                ("unknown_reason", json!(unknown_reason)),
                ("package_id", json!(READER)),
                ("next_eligible_unix_ms", json!(interval_end)),
            ],
        );
    }

    let evaluation = round(None, interval_end);
    assert_eq!(refresh_intents_on(&evaluation, A), 1);
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [PENDING]);
    assert_values(
        coded(waiting, PENDING)[0],
        &[
            ("instance_id", json!(A)),
            ("fact_key", json!(STOCK)),
            ("unknown_reason", json!("fact_missing")),
            ("package_id", json!(READER)),
        ],
    );

    let expired = round(
        Some(fact(A, STOCK, 5, dispatched + 20_000, Some(NOW - 1_000))),
        NOW,
    );
    assert_eq!(refresh_codes(decision(&expired, ALPHA, A)), [PENDING]);
}

// T24 (D2M:604; §3.9 item 1): R_I's navigation failed: it backs off for `failure_backoff_ms` and
// A's candidate waits, `fact_refresh_pending` with the failure's code; failures in a row up to
// `max_consecutive_failures` today exhaust it, `refresh_limit=failure_pause`. The evaluation
// never fails. Workflow #490 FR-1 (0.12.81, register §1.517, rule 1) changed the wake it pins:
// the rest after the third failure in a row ends twice `failure_backoff_ms` after the latest
// failed dispatch, no longer at the activity day's end.
#[test]
fn gate_d2_t24_a_failed_reader_backs_off_then_rests_after_its_failures_in_a_row() {
    let failure = Code::relayed(NAVIGATION_FAILED).expect("a registered code");
    let dispatched = NOW - 120_000;
    let failed_at = NOW - 100_000;
    let failed = |streak| {
        vec![refresh_state(
            dispatched,
            TaskTerminalState::Failed,
            Some(failed_at),
            streak,
        )]
    };

    let evaluation = evaluate_stock(&inputs(vec![reader(1, Some(failure))]), failed(1), NOW);
    assert!(intents_on(&evaluation, A).is_empty());
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [PENDING]);
    assert_values(
        coded(waiting, PENDING)[0],
        &pending(
            Some(COOLDOWN),
            Some(NAVIGATION_FAILED),
            Some(failed_at + BACKOFF_MS),
        ),
    );

    let streak = u16::try_from(MAX_FAILURES).expect("streak");
    let evaluation = evaluate_stock(&inputs(vec![reader(3, Some(failure))]), failed(streak), NOW);
    assert!(intents_on(&evaluation, A).is_empty());
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [EXHAUSTED]);
    assert_values(
        coded(waiting, EXHAUSTED)[0],
        &exhausted("failure_pause", Some(dispatched + 2 * BACKOFF_MS)),
    );
}

// Workflow #429 R-6b2 (register §1.314 "What a stopped run leaves, per trigger", the fact refresh
// row, §1.316): R_I's read was stopped after `max_consecutive_failures` failures in a row. The
// Runtime projects the stopped run `cancelled`, keeping the failure streak of the failures before
// it. A stop is no failure: R_I is not exhausted (`failure_pause` holds only after a failed run),
// it takes no failure backoff and its pending reason names no failure, only its minimum interval
// from the stopped dispatch; at that interval's end it reads again.
#[test]
fn r6b2_a_stopped_reader_is_no_failure_in_a_row() {
    let failure = Code::relayed(NAVIGATION_FAILED).expect("a registered code");
    let dispatched = NOW - 120_000;
    let stopped_at = NOW - 100_000;
    let streak = u16::try_from(MAX_FAILURES).expect("streak");
    let stopped = || {
        vec![refresh_state(
            dispatched,
            TaskTerminalState::Cancelled,
            Some(stopped_at),
            streak,
        )]
    };
    let interval_end = dispatched + MIN_INTERVAL_MS;

    let evaluation = evaluate_stock(&inputs(vec![reader(3, Some(failure))]), stopped(), NOW);
    assert!(intents_on(&evaluation, A).is_empty());
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [PENDING], "not exhausted");
    assert_values(
        coded(waiting, PENDING)[0],
        &pending(Some(COOLDOWN), None, Some(interval_end)),
    );

    let evaluation = evaluate_stock(
        &inputs(vec![reader(3, Some(failure))]),
        stopped(),
        interval_end,
    );
    assert_eq!(refresh_intents_on(&evaluation, A), 1);
}

// T25 (D2M:605; §3.3, catalog predicates): task X's trigger reads realistic key K in A's own scope
// and K is past its bound: X waits under `fact_refresh_pending` and R_I is dispatched. A trigger
// that reads a missing `session.` manual request keeps only `trigger_unknown`: no demand, no
// warning, no dispatch. One that reads K in a server's scope stays as today.
#[test]
fn gate_d2_t25_a_catalog_predicate_on_an_unknown_key_of_its_instance_requests_the_reader() {
    let stale = fact(A, STOCK, 5, NOW - 2 * HOUR_MS, None);
    let instance_stock = trigger_fact(json!({"kind": "instance", "instance_id": A}), STOCK);
    let evaluation = evaluate(
        &predicate_catalog(instance_stock),
        &[instance(A, &[])],
        vec![stale.clone()],
        Vec::new(),
        &inputs(vec![reader(0, None)]),
        NOW,
    );
    let waiting = decision(&evaluation, X, A);
    assert_eq!(waiting.state, SchedulingDecisionState::Deferred);
    assert!(codes(waiting).contains(&TRIGGER_UNKNOWN));
    assert_eq!(refresh_codes(waiting), [PENDING]);
    assert_values(
        coded(waiting, PENDING)[0],
        &[
            ("instance_id", json!(A)),
            ("fact_key", json!(STOCK)),
            ("unknown_reason", json!("fact_stale")),
            ("package_id", json!(READER)),
        ],
    );
    assert_eq!(refresh_intents_on(&evaluation, A), 1);

    for (case, trigger) in [
        (
            "an instruction key",
            trigger_fact(json!({"kind": "instance", "instance_id": A}), MANUAL),
        ),
        (
            "a server's scope",
            trigger_fact(json!({"kind": "server", "server_id": "server-a"}), STOCK),
        ),
    ] {
        let evaluation = evaluate(
            &predicate_catalog(trigger),
            &[instance(A, &[])],
            vec![stale.clone()],
            Vec::new(),
            &inputs(vec![reader(0, None)]),
            NOW,
        );
        let waiting = decision(&evaluation, X, A);
        assert_eq!(codes(waiting), [TRIGGER_UNKNOWN], "{case}");
        assert!(evaluation.dispatch_intents.is_empty(), "{case}");
        assert!(refresh_decision(&evaluation, A).is_none(), "{case}");
    }
}

// T26 (D2M:606; §3.4, rank): on A, task X reads K (unknown) and task Y does not. With Y ranked
// higher Y is dispatched and X waits for R_I; with X ranked higher R_I, which inherits X's rank, is
// dispatched. Neither order is fixed in advance.
#[test]
fn gate_d2_t26_the_reader_competes_with_the_rank_of_the_candidate_it_unlocks() {
    // Y is A's preferred task, so its affinity decides the gate without reading K.
    let document = selection(
        vec![json!({"name": "instance.affinity", "value_type": {"type": "boolean"}})],
        vec![integer_fact(STOCK, DAY_MS)],
        vec![gate(
            "gate-stock",
            json!({"kind": "any", "of": [
                {"kind": "boolean_equals", "value": field_ref("instance.affinity"), "expected": true},
                at_least(fact_ref(STOCK), 1)
            ]}),
            drop_candidate(),
        )],
        Vec::new(),
    );
    let round = |x_priority: i16, y_priority: i16| {
        evaluate(
            &catalog(&[(X, x_priority), (Y, y_priority)], Some(&document)),
            &[instance(A, &[Y])],
            vec![expired_stock(A)],
            Vec::new(),
            &inputs(vec![reader(0, None)]),
            NOW,
        )
    };

    let evaluation = round(100, 200);
    let on_a = intents_on(&evaluation, A);
    assert_eq!(on_a.len(), 1);
    assert_eq!(on_a[0].task_id, Y);
    assert_eq!(
        last_code(refresh_decision(&evaluation, A).expect("R_I's decision")),
        ALREADY_SELECTED
    );
    assert_values(
        coded(decision(&evaluation, X, A), PENDING)[0],
        &pending(Some(ALREADY_SELECTED), None, None),
    );

    let evaluation = round(200, 100);
    let on_a = intents_on(&evaluation, A);
    assert_eq!(on_a.len(), 1);
    assert_eq!(on_a[0].task_id, FACT_REFRESH_TASK_ID);
    assert_eq!(last_code(decision(&evaluation, Y, A)), ALREADY_SELECTED);
    assert_values(
        coded(decision(&evaluation, X, A), PENDING)[0],
        &pending(None, None, None),
    );
}

// T27 (D2M:607; §3.11; 调 §5.2, v1.3 核 18): after a restart (L later than R_I's last success) K is
// missing and A is held by its startup package: A's candidate carries only
// `dispatch_instance_held`: no demand, no `fact_refresh_unresolved`, no warning. The round its key
// returns dispatches R_I.
#[test]
fn gate_d2_t27_a_restart_held_by_the_startup_package_waits_quietly_then_reads() {
    let tasks = || {
        vec![refresh_state(
            NOW - 3 * HOUR_MS,
            TaskTerminalState::Succeeded,
            Some(NOW - 3 * HOUR_MS + 30_000),
            0,
        )]
    };
    let restarted = |held: bool| {
        let mut inputs = inputs(vec![reader(0, None)]);
        inputs.instance_facts_loaded_at_unix_ms = Some(NOW - 10_000);
        if held {
            inputs
                .instance_holds
                .insert(A.to_owned(), instance_hold(HELD));
        }
        evaluate(
            &stock_catalog(),
            &[instance(A, &[]), instance(B, &[])],
            vec![fresh_stock(B, NOW - 60_000)],
            tasks(),
            &inputs,
            NOW,
        )
    };

    let evaluation = restarted(true);
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(last_code(waiting), HELD);
    assert!(refresh_codes(waiting).is_empty());
    assert!(
        waiting
            .reasons
            .iter()
            .all(|reason| reason.outcome.category() != Category::Warning)
    );
    assert!(refresh_decision(&evaluation, A).is_none());

    let evaluation = restarted(false);
    assert_eq!(refresh_intents_on(&evaluation, A), 1);
    assert_eq!(refresh_codes(decision(&evaluation, ALPHA, A)), [PENDING]);
}

// T28 (D2M:608; §3.7 row 6): A and B share a limit with room for one run. Workflow #427-B (Alice
// 10-28, #427 approved whole): the round deducts no CPU, GPU or IO any more, so the host's cpu 250
// (the task's 200 and R_I's 100 each fit alone, not together) no longer holds R_I back; the
// shared limit is `performance.pacing.max_concurrent_runs`, here 1. B's candidate ranks ahead and
// takes it: R_I is `policy_concurrent_runs_deferred` and A's candidate waits under
// `fact_refresh_pending` with that gate, without a warning.
#[test]
fn gate_d2_t28_a_reader_the_host_budget_defers_leaves_its_candidate_pending() {
    let shared = |id: &str, preferred: &[&str]| InstanceSnapshot {
        host_id: "host.shared".to_owned(),
        ..instance(id, preferred)
    };
    let facts = EvaluationFacts {
        ledger_position: 7,
        fact_snapshot_id: "snapshot:fixture-fact-refresh".to_owned(),
        facts: vec![expired_stock(A), fresh_stock(B, NOW - 60_000)],
        outcomes: Vec::new(),
        tasks: Vec::new(),
        instances: vec![shared(A, &[]), shared(B, &[ALPHA])],
        priority_offsets: Vec::new(),
    };
    let resources = EvaluationResources {
        pools: Vec::new(),
        hosts: vec![host("host.shared", 250)],
    };
    let evaluation = evaluate_with_run_slots::<PolicyEvaluationError>(
        &stock_catalog(),
        &facts,
        &resources,
        EvaluationTime {
            unix_ms: NOW,
            monotonic_ms: NOW,
        },
        11,
        &BTreeSet::new(),
        &inputs(vec![reader(0, None)]),
        &RemedyPlan::default(),
        &ChainHandoverInputs::default(),
        &RunSlots {
            admitted_load_profiles: Vec::new(),
            max_concurrent_runs: Some(1),
        },
        |_, _, _| Ok(false),
        |_| Ok(CandidateEligibility::Eligible),
    )
    .unwrap_or_else(|error| panic!("a fact refresh never fails the evaluation: {error}"));
    assert!(has_intent(&evaluation, ALPHA, B));
    assert!(intents_on(&evaluation, A).is_empty());
    assert_eq!(
        last_code(refresh_decision(&evaluation, A).expect("R_I's decision")),
        CONCURRENT_RUNS
    );
    let waiting = decision(&evaluation, ALPHA, A);
    assert_values(
        coded(waiting, PENDING)[0],
        &pending(Some(CONCURRENT_RUNS), None, None),
    );
    assert!(
        waiting
            .reasons
            .iter()
            .all(|reason| reason.outcome.category() != Category::Warning)
    );
}

// The fact refresh settings at their starting defaults (model §3.4).
fn settings() -> FactRefreshSettings {
    FactRefreshSettings {
        enabled: true,
        min_interval_ms: MIN_INTERVAL_MS,
        daily_limit: DAILY_LIMIT,
        failure_backoff_ms: BACKOFF_MS,
        max_consecutive_failures: MAX_FAILURES,
        expected_duration_ms: crate::FACT_REFRESH_EXPECTED_DURATION_MS,
    }
}

// A's reader, with its dispatches today and the code of its latest failure.
fn reader(dispatched_today: u32, last_failure_code: Option<Code>) -> FactRefreshReader {
    FactRefreshReader {
        instance_id: A.to_owned(),
        package_id: READER.to_owned(),
        marked_keys: BTreeSet::from([STOCK.to_owned()]),
        dispatched_today,
        last_failure_code,
        problem: None,
        runs: Vec::new(),
    }
}

// The readers with the default settings; the facts were loaded a day before NOW.
fn inputs(readers: Vec<FactRefreshReader>) -> FactRefreshInputs {
    FactRefreshInputs {
        settings: settings(),
        readers,
        instance_facts_loaded_at_unix_ms: Some(NOW - DAY_MS),
        instance_holds: BTreeMap::new(),
        idle_closed: BTreeMap::new(),
    }
}

// What the closure's positions 1-2 hold an instance with, under the code they would give.
fn instance_hold(spelling: &str) -> InstanceHold {
    InstanceHold {
        reason: DecisionReason {
            outcome: Outcome::relayed(spelling),
            detail: "held as the cycle starts".to_owned(),
        },
        next_wake_unix_ms: None,
    }
}

// R_I's clocks on A: its latest dispatch, how it settled and when, and its failures in a row.
fn refresh_state(
    dispatched_at: u64,
    terminal: TaskTerminalState,
    completed_at: Option<u64>,
    failure_streak: u16,
) -> TaskRuntimeSnapshot {
    TaskRuntimeSnapshot {
        task_id: FACT_REFRESH_TASK_ID.to_owned(),
        instance_id: A.to_owned(),
        last_dispatched_unix_ms: Some(dispatched_at),
        eligible_since_unix_ms: None,
        terminal_state: Some(terminal),
        completed_window: completed_at.map(|completed_at_unix_ms| CompletedActivityWindow {
            window_id: "fixture-activity:window".to_owned(),
            completed_at_unix_ms,
        }),
        last_duration_ms: None,
        failure_streak: Some(failure_streak),
        expected_runtime_ms: None,
        expected_runtime_runs: None,
        clock_owed: false,
    }
}

// One gate on the realistic key K through a `fact` source.
fn stock_document() -> Value {
    selection(
        Vec::new(),
        vec![integer_fact(STOCK, DAY_MS)],
        vec![gate(
            "gate-stock",
            at_least(fact_ref(STOCK), 1),
            drop_candidate(),
        )],
        Vec::new(),
    )
}

fn stock_catalog() -> CompiledCatalog {
    catalog(&[(ALPHA, 100)], Some(&stock_document()))
}

// A's K has expired.
fn expired_stock(instance_id: &str) -> ObservedFact {
    fact(
        instance_id,
        STOCK,
        5,
        NOW - 2 * HOUR_MS,
        Some(NOW - HOUR_MS),
    )
}

fn fresh_stock(instance_id: &str, observed_at: u64) -> ObservedFact {
    fact(
        instance_id,
        STOCK,
        5,
        observed_at,
        Some(observed_at + HOUR_MS),
    )
}

// Instances A (K expired) and B (K fresh) under the stock document, with R_I's clocks `tasks`.
fn evaluate_stock(
    inputs: &FactRefreshInputs,
    tasks: Vec<TaskRuntimeSnapshot>,
    now: u64,
) -> PolicyEvaluation {
    evaluate(
        &stock_catalog(),
        &[instance(A, &[]), instance(B, &[])],
        vec![expired_stock(A), fresh_stock(B, NOW - 60_000)],
        tasks,
        inputs,
        now,
    )
}

// Every instance on its own host; the Runtime admits every candidate.
fn evaluate(
    catalog: &CompiledCatalog,
    instances: &[InstanceSnapshot],
    facts: Vec<ObservedFact>,
    tasks: Vec<TaskRuntimeSnapshot>,
    inputs: &FactRefreshInputs,
    now: u64,
) -> PolicyEvaluation {
    let hosts = instances
        .iter()
        .map(|instance| host(&instance.host_id, 1_000))
        .collect();
    evaluate_on(catalog, instances, facts, tasks, inputs, now, hosts)
}

fn evaluate_on(
    catalog: &CompiledCatalog,
    instances: &[InstanceSnapshot],
    facts: Vec<ObservedFact>,
    tasks: Vec<TaskRuntimeSnapshot>,
    inputs: &FactRefreshInputs,
    now: u64,
    hosts: Vec<HostResourceSnapshot>,
) -> PolicyEvaluation {
    let facts = EvaluationFacts {
        ledger_position: 7,
        fact_snapshot_id: "snapshot:fixture-fact-refresh".to_owned(),
        facts,
        outcomes: Vec::new(),
        tasks,
        instances: instances.to_vec(),
        priority_offsets: Vec::new(),
    };
    let resources = EvaluationResources {
        pools: Vec::new(),
        hosts,
    };
    let time = EvaluationTime {
        unix_ms: now,
        monotonic_ms: now,
    };
    evaluate_with_fact_refresh::<PolicyEvaluationError>(
        catalog,
        &facts,
        &resources,
        time,
        11,
        &BTreeSet::new(),
        inputs,
        |_| Ok(CandidateEligibility::Eligible),
    )
    .unwrap_or_else(|error| panic!("a fact refresh never fails the evaluation: {error}"))
}

fn host(host_id: &str, cpu_available_milli: u16) -> HostResourceSnapshot {
    HostResourceSnapshot {
        host_id: host_id.to_owned(),
        cpu_available_milli,
        gpu_available_milli: 1_000,
        io_available_milli: 1_000,
        host_responsiveness_basis_points: 10_000,
        third_party_pressure_basis_points: 0,
        heavy_dispatch_limit: 1,
        active_heavy_dispatches: 0,
        heavy_threshold_milli: crate::DEFAULT_HEAVY_THRESHOLD_MILLI,
    }
}

// A catalog of task X alone, triggered by `trigger`, with the fixture's activity profile.
fn predicate_catalog(trigger: Value) -> CompiledCatalog {
    predicate_catalog_loaded(
        trigger,
        json!({"kind": "weighted", "cpu_milli": 200, "gpu_milli": 100, "io_milli": 300}),
    )
}

// `predicate_catalog` with task X's load profile `load_profile`.
fn predicate_catalog_loaded(trigger: Value, load_profile: Value) -> CompiledCatalog {
    let header = json!({
        "catalog_id": "fixture.fact-refresh-predicates",
        "catalog_version": 1,
        "approval_refs": ["approval:fixture-refresh"]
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
        "produces": [],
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
        "cooldown_ms": 1000,
        "load_profile": load_profile,
        "loop_budget": {"daily_limit": 24, "window_iteration_limit": 4, "max_runtime_ms": 300000},
        "strategic_weight_milli": 1000,
        "instance_overrides": []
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
        pools: source("pools", &document("pools", json!([]))),
        activity: source("activity", &document("profiles", json!([profile]))),
        timeline: source("timeline", &document("events", json!([]))),
        selection: None,
    })
    .unwrap_or_else(|failure| {
        panic!(
            "the predicate catalog compiles: {:?}",
            failure.diagnostics()
        )
    })
}

// A trigger that compares `fact_key` in `scope`, read within fifteen minutes of its observation.
fn trigger_fact(scope: Value, fact_key: &str) -> Value {
    json!({
        "kind": "fact",
        "scope": scope,
        "fact_key": fact_key,
        "comparison": "less_than",
        "value": {"type": "integer", "value": 20},
        "max_age_ms": 900000
    })
}

// The values `fact_refresh_pending` carries for A's K (expired) with these optional values.
fn pending(
    gate_code: Option<&str>,
    failure_code: Option<&str>,
    next_eligible: Option<u64>,
) -> Vec<(&'static str, Value)> {
    let mut values = vec![
        ("instance_id", json!(A)),
        ("fact_key", json!(STOCK)),
        ("unknown_reason", json!("fact_expired")),
        ("package_id", json!(READER)),
    ];
    values.extend(gate_code.map(|code| ("gate_code", json!(code))));
    values.extend(failure_code.map(|code| ("failure_code", json!(code))));
    values.extend(next_eligible.map(|at| ("next_eligible_unix_ms", json!(at))));
    values
}

// The values `fact_refresh_exhausted` carries for A's K under `limit`.
fn exhausted(limit: &str, next_eligible: Option<u64>) -> Vec<(&'static str, Value)> {
    let mut values = vec![
        ("instance_id", json!(A)),
        ("fact_key", json!(STOCK)),
        ("package_id", json!(READER)),
        ("refresh_limit", json!(limit)),
    ];
    values.extend(next_eligible.map(|at| ("next_eligible_unix_ms", json!(at))));
    values
}

// The reason's values are exactly these.
fn assert_values(reason: &DecisionReason, expected: &[(&str, Value)]) {
    let expected = expected
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect::<Map<String, Value>>();
    assert_eq!(
        reason.outcome.values(),
        &expected,
        "{}: {}",
        code_of(reason),
        reason.detail
    );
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

// The decision's reasons of the fact refresh, in order.
fn refresh_codes(decision: &TaskDecision) -> Vec<&str> {
    codes(decision)
        .into_iter()
        .filter(|code| code.starts_with("fact_refresh_"))
        .collect()
}

fn coded<'a>(decision: &'a TaskDecision, code: &str) -> Vec<&'a DecisionReason> {
    decision
        .reasons
        .iter()
        .filter(|reason| code_of(reason) == code)
        .collect()
}

fn decision<'a>(
    evaluation: &'a PolicyEvaluation,
    task_id: &str,
    instance_id: &str,
) -> &'a TaskDecision {
    evaluation
        .decisions
        .iter()
        .find(|decision| {
            decision.task_id == task_id && decision.instance_id.as_deref() == Some(instance_id)
        })
        .unwrap_or_else(|| panic!("a decision for {task_id} on {instance_id}"))
}

// R_I's own decision on the instance, when the round planned it.
fn refresh_decision<'a>(
    evaluation: &'a PolicyEvaluation,
    instance_id: &str,
) -> Option<&'a TaskDecision> {
    evaluation.decisions.iter().find(|decision| {
        decision.task_id == FACT_REFRESH_TASK_ID
            && decision.instance_id.as_deref() == Some(instance_id)
    })
}

fn intents_on<'a>(evaluation: &'a PolicyEvaluation, instance_id: &str) -> Vec<&'a DispatchIntent> {
    evaluation
        .dispatch_intents
        .iter()
        .filter(|intent| intent.instance_id == instance_id)
        .collect()
}

fn refresh_intents_on(evaluation: &PolicyEvaluation, instance_id: &str) -> usize {
    intents_on(evaluation, instance_id)
        .into_iter()
        .filter(|intent| intent.task_id == FACT_REFRESH_TASK_ID)
        .count()
}

fn has_intent(evaluation: &PolicyEvaluation, task_id: &str, instance_id: &str) -> bool {
    evaluation
        .dispatch_intents
        .iter()
        .any(|intent| intent.task_id == task_id && intent.instance_id == instance_id)
}

fn chain_of<'a>(
    evaluation: &'a PolicyEvaluation,
    intent: &DispatchIntent,
) -> &'a DecisionReasonChain {
    evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the intent's reason chain")
}

// `inputs` with A closed by the idle action as the cycle starts (IDLE-1P), under the reason and
// gate the host gives it.
fn closed_a(mut inputs: FactRefreshInputs) -> FactRefreshInputs {
    inputs.idle_closed.insert(
        A.to_owned(),
        IdleClosed {
            gate: Code::relayed(IDLE).expect("a registered code"),
            reason: DecisionReason {
                outcome: Outcome::relayed(IDLE).alias(A).idle_action("close_app"),
                detail: "closed by the idle action as the cycle starts".to_owned(),
            },
        },
    );
    inputs
}

// IDLE-1P (#405) L-5, the scheduler's part: A's game is closed by the idle action and task X reads
// A's K through its trigger (as T25), so X is not due. A reading alone never wakes a closed game:
// R_I is held back with no intent on A, its own decision ends with the idle reason and has no
// wake, and X waits under `fact_refresh_pending` whose gate is `instance_idle_action`, with no
// wake of the reading's. On the open A the same round dispatches R_I (T25).
#[test]
fn idle1p_l5_a_reading_no_due_candidate_needs_waits_on_a_closed_instance() {
    let stale = fact(A, STOCK, 5, NOW - 2 * HOUR_MS, None);
    let instance_stock = trigger_fact(json!({"kind": "instance", "instance_id": A}), STOCK);
    let evaluation = evaluate(
        &predicate_catalog(instance_stock),
        &[instance(A, &[])],
        vec![stale],
        Vec::new(),
        &closed_a(inputs(vec![reader(0, None)])),
        NOW,
    );
    assert!(
        intents_on(&evaluation, A).is_empty(),
        "{:#?}",
        evaluation.dispatch_intents
    );
    let refresh = refresh_decision(&evaluation, A).expect("R_I's decision");
    assert_eq!(refresh.state, SchedulingDecisionState::Deferred);
    assert_eq!(last_code(refresh), IDLE);
    assert_eq!(refresh.next_wake_unix_ms, None);
    let waiting = decision(&evaluation, X, A);
    assert_eq!(waiting.state, SchedulingDecisionState::Deferred);
    assert!(codes(waiting).contains(&TRIGGER_UNKNOWN));
    assert_eq!(refresh_codes(waiting), [PENDING]);
    assert_values(
        coded(waiting, PENDING)[0],
        &[
            ("instance_id", json!(A)),
            ("fact_key", json!(STOCK)),
            ("unknown_reason", json!("fact_stale")),
            ("package_id", json!(READER)),
            ("gate_code", json!(IDLE)),
        ],
    );
}

// IDLE-1P (#405) L-6, the scheduler's part: on the closed A, candidate ALPHA is due (its trigger
// true) and reads the expired K in its selection document (as T18): it needs the reading now, so
// R_I is dispatched as on an open instance and ALPHA waits under `fact_refresh_pending` with no
// gate. The idle check wakes A for ALPHA before R_I's dispatch is admitted
// (runtime-host `gate_idle1p`).
#[test]
fn idle1p_l6_a_due_candidate_that_needs_the_reading_lets_it_run_on_a_closed_instance() {
    let evaluation = evaluate_stock(&closed_a(inputs(vec![reader(0, None)])), Vec::new(), NOW);
    assert_eq!(
        refresh_intents_on(&evaluation, A),
        1,
        "{:#?}",
        evaluation.dispatch_intents
    );
    let refresh = refresh_decision(&evaluation, A).expect("R_I's decision");
    assert!(!codes(refresh).contains(&IDLE), "{:?}", codes(refresh));
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [PENDING]);
    assert_values(coded(waiting, PENDING)[0], &pending(None, None, None));
    assert!(has_intent(&evaluation, ALPHA, B), "B runs as usual");
}

// IDLE-1P (#405) L-5 within the cooldown (review M-1): A's game is closed by the idle action, task
// X reads A's K through its trigger, and R_I is inside its own minimum interval (it read K a
// minute ago, and K has expired since) or its failure backoff. R_I keeps its own gate and wake,
// and carries the idle reason too; X waits under `fact_refresh_pending` with the gate that holds
// R_I (`task_cooldown_active`) and takes no wake of R_I's: the end of the cooldown is no task
// wake, so it never cold-starts the closed game.
#[test]
fn idle1p_l5_within_the_cooldown_the_candidate_takes_no_wake_on_a_closed_instance() {
    let failure = Code::relayed(NAVIGATION_FAILED).expect("a registered code");
    let dispatched = NOW - 60_000;
    let instance_stock = trigger_fact(json!({"kind": "instance", "instance_id": A}), STOCK);
    for (case, state, failure_code, cooldown_end) in [
        (
            "the minimum interval",
            refresh_state(
                dispatched,
                TaskTerminalState::Succeeded,
                Some(dispatched + 10_000),
                0,
            ),
            None,
            dispatched + MIN_INTERVAL_MS,
        ),
        (
            "the failure backoff",
            refresh_state(
                dispatched,
                TaskTerminalState::Failed,
                Some(dispatched + 10_000),
                1,
            ),
            Some(failure),
            dispatched + 10_000 + BACKOFF_MS,
        ),
    ] {
        // K was written by R_I's latest run and has expired since.
        let read_then_expired = fact(A, STOCK, 5, dispatched + 20_000, Some(NOW - 1_000));
        let evaluation = evaluate(
            &predicate_catalog(instance_stock.clone()),
            &[instance(A, &[])],
            vec![read_then_expired],
            vec![state],
            &closed_a(inputs(vec![reader(1, failure_code)])),
            NOW,
        );
        assert!(intents_on(&evaluation, A).is_empty(), "{case}");
        let refresh = refresh_decision(&evaluation, A).expect("R_I's decision");
        assert_eq!(refresh.state, SchedulingDecisionState::Deferred, "{case}");
        assert!(codes(refresh).contains(&COOLDOWN), "{case}");
        assert_eq!(last_code(refresh), IDLE, "{case}");
        assert_eq!(refresh.next_wake_unix_ms, Some(cooldown_end), "{case}");
        let waiting = decision(&evaluation, X, A);
        assert_eq!(waiting.state, SchedulingDecisionState::Deferred, "{case}");
        assert!(codes(waiting).contains(&TRIGGER_UNKNOWN), "{case}");
        assert_eq!(refresh_codes(waiting), [PENDING], "{case}");
        let mut expected = vec![
            ("instance_id", json!(A)),
            ("fact_key", json!(STOCK)),
            ("unknown_reason", json!("fact_expired")),
            ("package_id", json!(READER)),
            ("gate_code", json!(COOLDOWN)),
        ];
        expected.extend(failure_code.map(|_| ("failure_code", json!(NAVIGATION_FAILED))));
        assert_values(coded(waiting, PENDING)[0], &expected);
        assert_eq!(
            waiting.next_wake_unix_ms, None,
            "{case}: the cooldown's end is no wake of the waiting task"
        );
    }
}

// Workflow #411 ruling 77 A (P18; Alice 10-28 「七十七。可以，没问题。」; #411 6438574534,
// 6439686477): what holds A as the cycle starts, or holds A's reader, while task X reads A's stale
// K through its trigger (as T25).
#[derive(Clone, Copy, Debug)]
enum P18Hold {
    /// A ladder rung, a startup package or a direct run holds A (`dispatch_instance_held`).
    Held,
    /// The operator paused A (`dispatch_paused_instance`).
    Paused,
    /// A takeover cooldown holds A until `P18_COOLDOWN_END` (`dispatch_instance_cooldown`).
    Cooldown,
    /// A is free, but the Runtime's admission finds R_I's pair failure-paused
    /// (`policy_task_paused`, a limit).
    Package,
}

const P18_HOLDS: [P18Hold; 4] = [
    P18Hold::Held,
    P18Hold::Paused,
    P18Hold::Cooldown,
    P18Hold::Package,
];
const P18_COOLDOWN_END: u64 = NOW + 60_000;
const COOLDOWN_HOLD: &str = "dispatch_instance_cooldown";
const PAIR_PAUSED: &str = "policy_task_paused";

impl P18Hold {
    // The hold the closure's positions 1-2 give A as the cycle starts, when A itself is held.
    fn of_instance(self) -> Option<InstanceHold> {
        match self {
            Self::Held => Some(instance_hold(HELD)),
            Self::Paused => Some(instance_hold(PAUSED)),
            Self::Cooldown => Some(InstanceHold {
                reason: DecisionReason {
                    outcome: Outcome::relayed(COOLDOWN_HOLD)
                        .instance_id(A)
                        .next_eligible_unix_ms(P18_COOLDOWN_END),
                    detail: format!("next_eligible_unix_ms={P18_COOLDOWN_END}"),
                },
                next_wake_unix_ms: Some(P18_COOLDOWN_END),
            }),
            Self::Package => None,
        }
    }
}

// One round at NOW on A alone: X's trigger reads A's K, last read two hours ago (stale), and A's
// reader is bound and has not run today. `hold` holds A, or R_I's pair at the Runtime's admission,
// which answers every other candidate eligible; none holds nothing.
fn p18_round(hold: Option<P18Hold>) -> PolicyEvaluation {
    let mut refresh = inputs(vec![reader(0, None)]);
    if let Some(instance_hold) = hold.and_then(P18Hold::of_instance) {
        refresh.instance_holds.insert(A.to_owned(), instance_hold);
    }
    let pair_paused = matches!(hold, Some(P18Hold::Package));
    let a = instance(A, &[]);
    let facts = EvaluationFacts {
        ledger_position: 7,
        fact_snapshot_id: "snapshot:fixture-fact-refresh".to_owned(),
        facts: vec![fact(A, STOCK, 5, NOW - 2 * HOUR_MS, None)],
        outcomes: Vec::new(),
        tasks: Vec::new(),
        instances: vec![a.clone()],
        priority_offsets: Vec::new(),
    };
    let resources = EvaluationResources {
        pools: Vec::new(),
        hosts: vec![host(&a.host_id, 1_000)],
    };
    evaluate_with_fact_refresh::<PolicyEvaluationError>(
        &predicate_catalog(trigger_fact(
            json!({"kind": "instance", "instance_id": A}),
            STOCK,
        )),
        &facts,
        &resources,
        EvaluationTime {
            unix_ms: NOW,
            monotonic_ms: NOW,
        },
        11,
        &BTreeSet::new(),
        &refresh,
        |intent| {
            Ok(if pair_paused && intent.task_id == FACT_REFRESH_TASK_ID {
                CandidateEligibility::Refresh {
                    reason: DecisionReason {
                        outcome: Outcome::relayed(PAIR_PAUSED),
                        detail: format!("task_id={FACT_REFRESH_TASK_ID} instance_id={A}"),
                    },
                    next_wake_unix_ms: Some(NEXT_DAY),
                    gate: Code::relayed(PAIR_PAUSED).expect("a registered code"),
                    limit: Some(RefreshLimit::FailurePause),
                }
            } else {
                CandidateEligibility::Eligible
            })
        },
    )
    .unwrap_or_else(|error| panic!("a fact refresh never fails the evaluation: {error}"))
}

// Workflow #411 ruling 77 A (P18), "names the hold": while A is held (a ladder rung or a startup
// package, an operator pause, a takeover cooldown) X waits under that hold's reason after its own
// `trigger_unknown`: the hold is its last reason, exactly as the closure gives it, with the hold's
// wake, and no reason of the fact refresh. While A's reader is failure-paused X names K and the
// paused package (`fact_refresh_exhausted`, `failure_pause`, the admission's gate) until the next
// activity day. Either way X's detection suggestions name the reading it waits for: K in A's scope.
#[test]
fn p18_a_held_instance_or_package_names_what_holds_the_predicate_candidate() {
    let stale_k = DetectionSuggestion {
        scope: ScopeSelector::Instance {
            instance_id: A.to_owned(),
        },
        fact_key: STOCK.to_owned(),
        reason: "fact_stale".to_owned(),
    };
    for hold in P18_HOLDS {
        let evaluation = p18_round(Some(hold));
        let waiting = decision(&evaluation, X, A);
        assert_eq!(waiting.state, SchedulingDecisionState::Deferred, "{hold:?}");
        assert!(
            waiting.detection_suggestions.contains(&stale_k),
            "{hold:?}: {:?}",
            waiting.detection_suggestions
        );
        match hold.of_instance() {
            Some(instance_hold) => {
                assert_eq!(
                    codes(waiting),
                    [TRIGGER_UNKNOWN, code_of(&instance_hold.reason)],
                    "{hold:?}"
                );
                assert_eq!(
                    waiting.reasons.last(),
                    Some(&instance_hold.reason),
                    "{hold:?}"
                );
                assert_eq!(
                    waiting.next_wake_unix_ms, instance_hold.next_wake_unix_ms,
                    "{hold:?}"
                );
            }
            None => {
                assert_eq!(codes(waiting), [TRIGGER_UNKNOWN, EXHAUSTED], "{hold:?}");
                let mut expected = exhausted("failure_pause", Some(NEXT_DAY));
                expected.push(("gate_code", json!(PAIR_PAUSED)));
                assert_values(coded(waiting, EXHAUSTED)[0], &expected);
                assert_eq!(waiting.next_wake_unix_ms, Some(NEXT_DAY), "{hold:?}");
            }
        }
    }
}

// Workflow #411 ruling 77 A (P18), "no refresh while held": no hold of P18_HOLDS lets K be read.
// On a held A nothing is dispatched and R_I is not even planned; with R_I's pair paused R_I is
// requested and the Runtime's admission defers it under the pause, so nothing runs on A either.
#[test]
fn p18_no_reading_is_requested_while_the_instance_or_package_is_held() {
    for hold in P18_HOLDS {
        let evaluation = p18_round(Some(hold));
        assert!(
            intents_on(&evaluation, A).is_empty(),
            "{hold:?}: {:#?}",
            evaluation.dispatch_intents
        );
        let refresh = refresh_decision(&evaluation, A);
        match hold {
            P18Hold::Package => {
                let refresh = refresh.expect("R_I's decision");
                assert_eq!(refresh.state, SchedulingDecisionState::Deferred);
                assert_eq!(last_code(refresh), PAIR_PAUSED);
            }
            P18Hold::Held | P18Hold::Paused | P18Hold::Cooldown => {
                assert!(refresh.is_none(), "{hold:?}: no R_I candidate");
            }
        }
    }
}

// Workflow #411 ruling 77 A (P18), "a refresh after release": the round after each hold of
// P18_HOLDS ends, on the same facts, requests R_I for K and dispatches it: its reason chain
// requests exactly K with its unknown reason, and X waits for it under `fact_refresh_pending`,
// with no hold left on it.
#[test]
fn p18_the_round_after_the_hold_ends_reads_the_key() {
    for hold in P18_HOLDS {
        let held = p18_round(Some(hold));
        assert_eq!(refresh_intents_on(&held, A), 0, "{hold:?}");

        let released = p18_round(None);
        let on_a = intents_on(&released, A);
        assert_eq!(on_a.len(), 1, "{hold:?}: {:#?}", released.dispatch_intents);
        assert_eq!(on_a[0].task_id, FACT_REFRESH_TASK_ID, "{hold:?}");
        let requested = chain_of(&released, on_a[0])
            .reasons
            .iter()
            .filter(|reason| code_of(reason) == REQUESTED)
            .collect::<Vec<_>>();
        assert_eq!(requested.len(), 1, "{hold:?}: the key set is {{K}}");
        assert_values(
            requested[0],
            &[
                ("instance_id", json!(A)),
                ("fact_key", json!(STOCK)),
                ("unknown_reason", json!("fact_stale")),
            ],
        );
        let waiting = decision(&released, X, A);
        assert_eq!(codes(waiting), [TRIGGER_UNKNOWN, PENDING], "{hold:?}");
        assert_values(
            coded(waiting, PENDING)[0],
            &[
                ("instance_id", json!(A)),
                ("fact_key", json!(STOCK)),
                ("unknown_reason", json!("fact_stale")),
                ("package_id", json!(READER)),
            ],
        );
    }
}

// Workflow #411 6438574534 follow-up 2 (W2-A; contracts/scheduling/README.md, "Fact Refresh",
// Demand and R_I's own gates): R_I's placement code when A is unavailable.
const UNAVAILABLE_INSTANCE: &str = "instance_unavailable";

// W2-A: the one round of the follow-up's cases. Task X's trigger reads A's K, last read two hours
// ago (stale), as in T25; A's reader is bound and has not run today.
fn w2a_round(
    catalog: &CompiledCatalog,
    a: InstanceSnapshot,
    a_host: HostResourceSnapshot,
) -> PolicyEvaluation {
    evaluate_on(
        catalog,
        &[a],
        vec![fact(A, STOCK, 5, NOW - 2 * HOUR_MS, None)],
        Vec::new(),
        &inputs(vec![reader(0, None)]),
        NOW,
        vec![a_host],
    )
}

// The values X's `fact_refresh_pending` carries for A's stale K, with `gate_code` when one is
// named.
fn w2a_pending(gate_code: Option<&str>) -> Vec<(&'static str, Value)> {
    let mut values = vec![
        ("instance_id", json!(A)),
        ("fact_key", json!(STOCK)),
        ("unknown_reason", json!("fact_stale")),
        ("package_id", json!(READER)),
    ];
    values.extend(gate_code.map(|code| ("gate_code", json!(code))));
    values
}

// W2-A, "the task's own load binds only its own dispatch": A's host has one heavy-scene slot and an
// admitted heavy dispatch takes it, and task X, itself heavy, reads A's stale K through its
// trigger. The heavy-scene limit is X's alone: R_I, whose load is light, is still requested for
// exactly K and dispatched on A, and X waits for it under `fact_refresh_pending` with no gate,
// after its `trigger_unknown`.
#[test]
fn w2a_full_heavy_scene_slots_still_request_the_light_reading_for_a_heavy_task() {
    let a = instance(A, &[]);
    let mut full = host(&a.host_id, 1_000);
    full.active_heavy_dispatches = full.heavy_dispatch_limit;
    let evaluation = w2a_round(
        &predicate_catalog_loaded(
            trigger_fact(json!({"kind": "instance", "instance_id": A}), STOCK),
            json!({"kind": "heavy"}),
        ),
        a,
        full,
    );

    let on_a = intents_on(&evaluation, A);
    assert_eq!(on_a.len(), 1, "{:#?}", evaluation.dispatch_intents);
    assert_eq!(on_a[0].task_id, FACT_REFRESH_TASK_ID);
    let requested = chain_of(&evaluation, on_a[0])
        .reasons
        .iter()
        .filter(|reason| code_of(reason) == REQUESTED)
        .collect::<Vec<_>>();
    assert_eq!(requested.len(), 1, "the key set is {{K}}");
    assert_values(
        requested[0],
        &[
            ("instance_id", json!(A)),
            ("fact_key", json!(STOCK)),
            ("unknown_reason", json!("fact_stale")),
        ],
    );
    let waiting = decision(&evaluation, X, A);
    assert_eq!(waiting.state, SchedulingDecisionState::Deferred);
    assert_eq!(codes(waiting), [TRIGGER_UNKNOWN, PENDING]);
    assert_values(coded(waiting, PENDING)[0], &w2a_pending(None));
}

// W2-A, "the reader's own gate decides": A is unavailable (its self-check withdrew it) and task X
// reads A's stale K through its trigger. R_I is requested for K and its own gate holds it back:
// nothing is dispatched on A, and R_I's decision is deferred under `instance_unavailable`. X names
// that gate through `fact_refresh_pending` (`gate_code` `instance_unavailable`, no wake) after its
// `trigger_unknown`, instead of a bare undecided trigger.
#[test]
fn w2a_an_unavailable_instance_names_its_gate_through_fact_refresh_pending() {
    let a = InstanceSnapshot {
        available: false,
        ..instance(A, &[])
    };
    let a_host = host(&a.host_id, 1_000);
    let evaluation = w2a_round(
        &predicate_catalog(trigger_fact(
            json!({"kind": "instance", "instance_id": A}),
            STOCK,
        )),
        a,
        a_host,
    );

    assert!(
        intents_on(&evaluation, A).is_empty(),
        "{:#?}",
        evaluation.dispatch_intents
    );
    let refresh = refresh_decision(&evaluation, A).expect("R_I's decision");
    assert_eq!(refresh.state, SchedulingDecisionState::Deferred);
    assert!(codes(refresh).contains(&REQUESTED), "{:?}", codes(refresh));
    assert_eq!(last_code(refresh), UNAVAILABLE_INSTANCE);
    let waiting = decision(&evaluation, X, A);
    assert_eq!(waiting.state, SchedulingDecisionState::Deferred);
    assert_eq!(codes(waiting), [TRIGGER_UNKNOWN, PENDING]);
    assert_values(
        coded(waiting, PENDING)[0],
        &w2a_pending(Some(UNAVAILABLE_INSTANCE)),
    );
    assert_eq!(waiting.next_wake_unix_ms, None);
}

// ---- Workflow #490 FR-1 (0.12.81; register §1.517; contracts/scheduling/README.md, "Fact
// refresh", "Its own gates"): R_I's rest after failed runs in a row lasts a time that grows with
// the row and ends by itself, never past the activity window's end, and a later success of another
// task's scheduled run on the instance ends it at once.

// Another task's snapshot on `instance_id`: its latest dispatch at `dispatched_at`, settled as a
// success ten seconds later.
fn succeeded(task_id: &str, instance_id: &str, dispatched_at: u64) -> TaskRuntimeSnapshot {
    TaskRuntimeSnapshot {
        task_id: task_id.to_owned(),
        instance_id: instance_id.to_owned(),
        last_dispatched_unix_ms: Some(dispatched_at),
        eligible_since_unix_ms: None,
        terminal_state: Some(TaskTerminalState::Succeeded),
        completed_window: Some(CompletedActivityWindow {
            window_id: "fixture-activity:window".to_owned(),
            completed_at_unix_ms: dispatched_at + 10_000,
        }),
        last_duration_ms: None,
        failure_streak: Some(0),
        expected_runtime_ms: None,
        expected_runtime_runs: None,
        clock_owed: false,
    }
}

// Rule 1 (test 1): with the default settings R_I rests 20 minutes after its third failure in a
// row, 40 after its fourth, 80 after its fifth and two hours from its sixth on, counted from its
// latest failed dispatch. A millisecond before the rest's end nothing runs on A, R_I's decision
// wakes at that end and A's candidate is exhausted (`failure_pause`) with that end as its
// `next_eligible_unix_ms`; at the end the rest is over by itself and R_I is dispatched again (its
// minimum interval and failure backoff ended long before).
#[test]
fn fr1_t1_the_rest_after_failures_in_a_row_grows_and_ends_by_itself() {
    let failure = Code::relayed(NAVIGATION_FAILED).expect("a registered code");
    let dispatched = NOW - 60_000;
    for (streak, rest_ms) in [
        (3_u16, 20 * 60_000),
        (4, 40 * 60_000),
        (5, 80 * 60_000),
        (6, 2 * HOUR_MS),
        (7, 2 * HOUR_MS),
    ] {
        let rest_end = dispatched + rest_ms;
        let round = |at: u64| {
            evaluate_stock(
                &inputs(vec![reader(u32::from(streak), Some(failure))]),
                vec![refresh_state(
                    dispatched,
                    TaskTerminalState::Failed,
                    Some(dispatched + 20_000),
                    streak,
                )],
                at,
            )
        };

        let resting = round(rest_end - 1);
        assert!(intents_on(&resting, A).is_empty(), "{streak}");
        let refresh = refresh_decision(&resting, A).expect("R_I's decision");
        assert_eq!(refresh.state, SchedulingDecisionState::Deferred, "{streak}");
        assert_eq!(refresh.next_wake_unix_ms, Some(rest_end), "{streak}");
        let waiting = decision(&resting, ALPHA, A);
        assert_eq!(refresh_codes(waiting), [EXHAUSTED], "{streak}");
        assert_values(
            coded(waiting, EXHAUSTED)[0],
            &exhausted("failure_pause", Some(rest_end)),
        );

        let rested = round(rest_end);
        assert_eq!(refresh_intents_on(&rested, A), 1, "{streak}");
        assert_eq!(
            refresh_codes(decision(&rested, ALPHA, A)),
            [PENDING],
            "{streak}"
        );
    }
}

// Rule 1 (test 1): the rest never passes the activity window's end. The fixture's window is the
// whole UTC day, and R_I's third failure in a row was dispatched fifteen minutes before it ends,
// so its twenty minutes would end five minutes into the next day: a minute before the day's end
// A's candidate is exhausted until the window's end, and at it, in a new activity day where a
// failure of the day before rests nothing, R_I is dispatched again.
#[test]
fn fr1_t1_the_rest_never_passes_the_activity_windows_end() {
    let failure = Code::relayed(NAVIGATION_FAILED).expect("a registered code");
    let dispatched = NEXT_DAY - 15 * 60_000;
    let round = |at: u64| {
        evaluate_stock(
            &inputs(vec![reader(3, Some(failure))]),
            vec![refresh_state(
                dispatched,
                TaskTerminalState::Failed,
                Some(dispatched + 20_000),
                3,
            )],
            at,
        )
    };

    let resting = round(NEXT_DAY - 60_000);
    assert!(intents_on(&resting, A).is_empty());
    let waiting = decision(&resting, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [EXHAUSTED]);
    assert_values(
        coded(waiting, EXHAUSTED)[0],
        &exhausted("failure_pause", Some(NEXT_DAY)),
    );

    let next_activity_day = round(NEXT_DAY);
    assert_eq!(refresh_intents_on(&next_activity_day, A), 1);
}

// Rule 1 (test 1): a `failure_backoff_ms` of 0 gives no rest. Past its minimum interval R_I is
// dispatched again after its third failure in a row; its daily limit bounds it as it bounds every
// reading (`daily_limit`, waking at the window's end).
#[test]
fn fr1_t1_a_failure_backoff_of_zero_gives_no_rest() {
    let failure = Code::relayed(NAVIGATION_FAILED).expect("a registered code");
    let dispatched = NOW - MIN_INTERVAL_MS - 60_000;
    let third_failure = || {
        vec![refresh_state(
            dispatched,
            TaskTerminalState::Failed,
            Some(dispatched + 20_000),
            3,
        )]
    };
    let without_backoff = |dispatched_today: u32| {
        let mut refresh = inputs(vec![reader(dispatched_today, Some(failure))]);
        refresh.settings.failure_backoff_ms = 0;
        refresh
    };

    let evaluation = evaluate_stock(&without_backoff(3), third_failure(), NOW);
    assert_eq!(refresh_intents_on(&evaluation, A), 1);
    assert_eq!(refresh_codes(decision(&evaluation, ALPHA, A)), [PENDING]);

    let evaluation = evaluate_stock(&without_backoff(DAILY_LIMIT), third_failure(), NOW);
    assert!(intents_on(&evaluation, A).is_empty());
    assert_values(
        coded(decision(&evaluation, ALPHA, A), EXHAUSTED)[0],
        &exhausted("daily_limit", Some(NEXT_DAY)),
    );
}

// Rule 2 (test 2): task Y's scheduled run on A, dispatched after R_I's third failed dispatch in a
// row and settled as a success, ends R_I's rest at once. What holds R_I then is its failure
// backoff (`task_cooldown_active`, A's candidate pending with the failure's code until the
// backoff's end), at whose end, ten minutes before the rest would have ended, it is dispatched. Y's
// success dispatched before R_I's failed dispatch, or on B, ends nothing: A's candidate is
// exhausted until the rest's end.
#[test]
fn fr1_t2_a_later_success_of_another_task_on_the_instance_ends_the_rest() {
    let failure = Code::relayed(NAVIGATION_FAILED).expect("a registered code");
    let dispatched = NOW - 50_000;
    let completed = dispatched + 20_000;
    let rest_end = dispatched + 2 * BACKOFF_MS;
    let backoff_end = completed + BACKOFF_MS;
    let two_tasks = catalog(&[(ALPHA, 100), (Y, 50)], Some(&stock_document()));
    let round = |other: TaskRuntimeSnapshot, at: u64| {
        evaluate(
            &two_tasks,
            &[instance(A, &[]), instance(B, &[])],
            vec![expired_stock(A), fresh_stock(B, NOW - 60_000)],
            vec![
                refresh_state(dispatched, TaskTerminalState::Failed, Some(completed), 3),
                other,
            ],
            &inputs(vec![reader(3, Some(failure))]),
            at,
        )
    };

    let evaluation = round(succeeded(Y, A, dispatched + 10_000), NOW);
    assert_eq!(refresh_intents_on(&evaluation, A), 0);
    let refresh = refresh_decision(&evaluation, A).expect("R_I's decision");
    assert_eq!(last_code(refresh), COOLDOWN);
    assert_eq!(refresh.next_wake_unix_ms, Some(backoff_end));
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [PENDING]);
    assert_values(
        coded(waiting, PENDING)[0],
        &pending(Some(COOLDOWN), Some(NAVIGATION_FAILED), Some(backoff_end)),
    );
    let evaluation = round(succeeded(Y, A, dispatched + 10_000), backoff_end);
    assert_eq!(refresh_intents_on(&evaluation, A), 1);

    for (case, other) in [
        (
            "dispatched before the failed dispatch",
            succeeded(Y, A, dispatched - 5_000),
        ),
        ("on another instance", succeeded(Y, B, dispatched + 10_000)),
    ] {
        let evaluation = round(other, NOW);
        assert_eq!(refresh_intents_on(&evaluation, A), 0, "{case}");
        let waiting = decision(&evaluation, ALPHA, A);
        assert_eq!(refresh_codes(waiting), [EXHAUSTED], "{case}");
        assert_values(
            coded(waiting, EXHAUSTED)[0],
            &exhausted("failure_pause", Some(rest_end)),
        );
    }
}

// Test 6, the golden: without a failed R_I the round is the one of before. On the fixtures with no
// failed reading (R_I never ran; R_I's latest reading succeeded a minute ago, inside its minimum
// interval), the evaluation's reason chains, decisions and intents serialize to the same bytes
// whatever `failure_backoff_ms` and `max_consecutive_failures` say (the shipped values, 0, 1 and
// the largest), so the rest of rule 1 reaches no round without a failed reading; T18 and T21 pin
// the values those rounds give.
#[test]
fn fr1_t6_without_a_failed_reader_the_round_is_byte_for_byte_the_one_of_before() {
    let bytes = |refresh: &FactRefreshInputs, tasks: Vec<TaskRuntimeSnapshot>| {
        let evaluation = evaluate_stock(refresh, tasks, NOW);
        (
            serde_json::to_vec(&evaluation.reason_chains).expect("reason chains"),
            serde_json::to_vec(&evaluation.decisions).expect("decisions"),
            serde_json::to_vec(&evaluation.dispatch_intents).expect("dispatch intents"),
        )
    };
    for (case, tasks) in [
        ("R_I never ran", Vec::new()),
        (
            "R_I read a minute ago",
            vec![refresh_state(
                NOW - 60_000,
                TaskTerminalState::Succeeded,
                Some(NOW - 50_000),
                0,
            )],
        ),
    ] {
        let shipped = bytes(&inputs(vec![reader(1, None)]), tasks.clone());
        for (threshold, backoff_ms) in [(0, 0), (1, 1), (u32::MAX, u64::MAX)] {
            let mut changed = inputs(vec![reader(1, None)]);
            changed.settings.max_consecutive_failures = threshold;
            changed.settings.failure_backoff_ms = backoff_ms;
            assert_eq!(bytes(&changed, tasks.clone()), shipped, "{case}");
        }
    }
}

// ---- #503 REFRESH-MISS (0.12.136; the coordinator's rulings of 12-05; contracts/scheduling/
// README.md, "Fact refresh", "A key a reading left unknown"): a key that R_I's successful runs in a
// row left unknown waits `min_interval_ms × 2^(n−1)` after the end of the latest of them, at most
// two hours, before R_I is requested for it again; every other key keeps its own pace, a reading
// of the key or a restart starts the count again, a failed run is FR-1's, and a round in which
// every requested key was read is the round of before. Each run here is a settled run of R_I as
// the host's dispatch journal hands it to the scheduler (`FactRefreshReader::runs`).

// Another realistic key A's reader marks.
const OTHER: &str = "resource.other";
const MINUTE_MS: u64 = 60_000;

// One settled run of A's R_I, dispatched at `dispatched_at` and ended at `ended_at`, that requested
// `keys`.
fn refresh_run(dispatched_at: u64, ended_at: u64, succeeded: bool, keys: &[&str]) -> RefreshRun {
    RefreshRun {
        dispatched_at_unix_ms: dispatched_at,
        ended_at_unix_ms: ended_at,
        succeeded,
        requested_keys: keys.iter().map(|key| (*key).to_owned()).collect(),
    }
}

// A successful run of A's R_I for K alone, dispatched and ended at `at`.
fn missed_at(at: u64) -> RefreshRun {
    refresh_run(at, at, true, &[STOCK])
}

// The default inputs with A's reader marking K and the other key, with its settled runs `runs` and
// as many dispatches today.
fn miss_inputs(runs: &[RefreshRun]) -> FactRefreshInputs {
    inputs(vec![FactRefreshReader {
        marked_keys: BTreeSet::from([STOCK.to_owned(), OTHER.to_owned()]),
        dispatched_today: u32::try_from(runs.len()).expect("runs today"),
        runs: runs.to_vec(),
        ..reader(0, None)
    }])
}

// R_I's clocks on A as the latest of `runs` leaves them; none before its first run.
fn latest_state(runs: &[RefreshRun]) -> Vec<TaskRuntimeSnapshot> {
    runs.last()
        .map(|run| {
            let terminal = if run.succeeded {
                TaskTerminalState::Succeeded
            } else {
                TaskTerminalState::Failed
            };
            refresh_state(
                run.dispatched_at_unix_ms,
                terminal,
                Some(run.ended_at_unix_ms),
                u16::from(!run.succeeded),
            )
        })
        .into_iter()
        .collect()
}

// A's `key` last read two hours before NOW: stale for a trigger that reads it within fifteen
// minutes of its observation.
fn stale(key: &str) -> ObservedFact {
    fact(A, key, 5, NOW - 2 * HOUR_MS, None)
}

// One round at `at` on A alone: task X's trigger reads every key of `keys` in A's scope (as T25),
// the instance facts are `facts`, and R_I's clocks are those the latest run of A's reader in
// `refresh` leaves.
fn x_round(
    keys: &[&str],
    refresh: &FactRefreshInputs,
    facts: Vec<ObservedFact>,
    at: u64,
) -> PolicyEvaluation {
    let scope = json!({"kind": "instance", "instance_id": A});
    let trigger = match keys {
        [key] => trigger_fact(scope, key),
        _ => {
            let predicates = keys
                .iter()
                .map(|key| trigger_fact(scope.clone(), key))
                .collect::<Vec<_>>();
            json!({"kind": "all", "predicates": predicates})
        }
    };
    let tasks = refresh
        .readers
        .first()
        .map(|reader| latest_state(&reader.runs))
        .unwrap_or_default();
    evaluate(
        &predicate_catalog(trigger),
        &[instance(A, &[])],
        facts,
        tasks,
        refresh,
        at,
    )
}

// The values A's stale `key` carries under `fact_refresh_unresolved` while its own wait holds it
// back until `until`.
fn held(key: &str, until: u64) -> Vec<(&'static str, Value)> {
    held_as(key, "fact_stale", until)
}

// `held` for a key unknown for `unknown_reason`.
fn held_as(key: &str, unknown_reason: &str, until: u64) -> Vec<(&'static str, Value)> {
    vec![
        ("instance_id", json!(A)),
        ("fact_key", json!(key)),
        ("unknown_reason", json!(unknown_reason)),
        ("package_id", json!(READER)),
        ("next_eligible_unix_ms", json!(until)),
    ]
}

// The keys R_I's intent on A requests, in its reason chain's order; none without such an intent.
fn requested_on(evaluation: &PolicyEvaluation) -> Vec<String> {
    intents_on(evaluation, A)
        .into_iter()
        .filter(|intent| intent.task_id == FACT_REFRESH_TASK_ID)
        .flat_map(|intent| chain_of(evaluation, intent).reasons.iter())
        .filter(|reason| code_of(reason) == REQUESTED)
        .filter_map(|reason| {
            reason
                .outcome
                .value("fact_key")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

// The decision's `fact_refresh_pending` for `key`.
fn pending_of<'a>(decision: &'a TaskDecision, key: &str) -> &'a DecisionReason {
    coded(decision, PENDING)
        .into_iter()
        .find(|reason| reason.outcome.value("fact_key") == Some(&json!(key)))
        .unwrap_or_else(|| panic!("a pending reason for {key}: {:?}", decision.reasons))
}

// Test 1 (rules 1, 2 and 4): A's K is never read. R_I is requested for it at NOW and then 5, 15,
// 35, 75, 155, 275 and 395 minutes past NOW: after the n-th run in a row that left it unknown the
// key waits `min_interval_ms × 2^(n−1)` from that run's end, two hours from the sixth on. A
// millisecond before each wait's end no reading is requested on A (R_I has no decision) and task X
// waits under `fact_refresh_unresolved` (fix round 1: the code of a reading that ran and left the
// key unknown) naming that end, which is its wake.
#[test]
fn refresh_miss_t1_a_key_never_read_waits_twice_as_long_after_each_run_up_to_two_hours() {
    let mut runs = Vec::new();
    let mut at = NOW;
    for (misses, wait_ms) in [
        (1_u32, 5 * MINUTE_MS),
        (2, 10 * MINUTE_MS),
        (3, 20 * MINUTE_MS),
        (4, 40 * MINUTE_MS),
        (5, 80 * MINUTE_MS),
        (6, 2 * HOUR_MS),
        (7, 2 * HOUR_MS),
    ] {
        let due = x_round(&[STOCK], &miss_inputs(&runs), vec![stale(STOCK)], at);
        assert_eq!(
            requested_on(&due),
            [STOCK],
            "the reading at {at}, after {} misses",
            misses - 1
        );
        // The run reads nothing: A's K stays as it was.
        runs.push(missed_at(at));
        let next = at + wait_ms;
        let waiting_round = x_round(&[STOCK], &miss_inputs(&runs), vec![stale(STOCK)], next - 1);
        assert!(intents_on(&waiting_round, A).is_empty(), "{misses}");
        assert!(
            refresh_decision(&waiting_round, A).is_none(),
            "{misses}: no reading is requested for K"
        );
        let waiting = decision(&waiting_round, X, A);
        assert_eq!(waiting.state, SchedulingDecisionState::Deferred, "{misses}");
        assert_eq!(refresh_codes(waiting), [UNRESOLVED], "{misses}");
        assert_values(coded(waiting, UNRESOLVED)[0], &held(STOCK, next));
        assert_eq!(waiting.next_wake_unix_ms, Some(next), "{misses}");
        at = next;
    }
    assert_eq!(at, NOW + 395 * MINUTE_MS);
    let due = x_round(&[STOCK], &miss_inputs(&runs), vec![stale(STOCK)], at);
    assert_eq!(requested_on(&due), [STOCK]);
}

// Test 2 (rule 2, "only this key"): three runs, 0, 5 and 15 minutes past NOW, requested K and the
// other key, read the other key each time (its latest reading ten seconds into the third run) and
// left K unknown, so K waits twenty minutes from the third run's end. Once the other key is stale
// again, sixteen minutes after its reading and before K's wait ends, R_I is requested for the other
// key alone, and X waits for K under its wait's reason (`fact_refresh_unresolved`) and for the
// other key under the selected reading's (`fact_refresh_pending`). At the end of K's wait both are
// requested.
#[test]
fn refresh_miss_t2_another_key_the_same_runs_read_keeps_its_own_pace() {
    let both = [STOCK, OTHER];
    let runs = [0, 5, 15].map(|minute| {
        let at = NOW + minute * MINUTE_MS;
        refresh_run(at, at + 20_000, true, &both)
    });
    let other_read_at = NOW + 15 * MINUTE_MS + 10_000;
    let stock_until = NOW + 15 * MINUTE_MS + 20_000 + 20 * MINUTE_MS;
    let facts = || vec![stale(STOCK), fact(A, OTHER, 5, other_read_at, None)];

    let evaluation = x_round(
        &both,
        &miss_inputs(&runs),
        facts(),
        other_read_at + 16 * MINUTE_MS,
    );
    assert_eq!(requested_on(&evaluation), [OTHER]);
    let waiting = decision(&evaluation, X, A);
    assert_eq!(refresh_codes(waiting), [UNRESOLVED, PENDING]);
    assert_values(coded(waiting, UNRESOLVED)[0], &held(STOCK, stock_until));
    assert_values(
        pending_of(waiting, OTHER),
        &[
            ("instance_id", json!(A)),
            ("fact_key", json!(OTHER)),
            ("unknown_reason", json!("fact_stale")),
            ("package_id", json!(READER)),
        ],
    );

    let evaluation = x_round(&both, &miss_inputs(&runs), facts(), stock_until);
    assert_eq!(requested_on(&evaluation), [OTHER, STOCK]);
}

// Test 3 (rules 3 and 6): three runs in a row, 0, 5 and 15 minutes past NOW, left K unknown, so it
// waits until 35 minutes past NOW. A fourth run at that time reads K, whether it requested K or only
// the other key: the count starts again. When that reading is stale, sixteen minutes later, K is
// requested at once (read and stale since is no miss), and after one more run that leaves it
// unknown it waits the minimum interval. A Runtime that loaded its facts after the three runs (a
// restart) counts none of them: twenty minutes past NOW, at the end of R_I's own minimum interval,
// K is requested, where the Runtime that dispatched them still waits.
#[test]
fn refresh_miss_t3_a_reading_of_the_key_or_a_restart_starts_its_count_again() {
    let misses = [0, 5, 15].map(|minute| missed_at(NOW + minute * MINUTE_MS));
    let evaluation = x_round(
        &[STOCK],
        &miss_inputs(&misses),
        vec![stale(STOCK)],
        NOW + 30 * MINUTE_MS,
    );
    assert!(requested_on(&evaluation).is_empty());
    assert_values(
        coded(decision(&evaluation, X, A), UNRESOLVED)[0],
        &held(STOCK, NOW + 35 * MINUTE_MS),
    );

    let read_at = NOW + 35 * MINUTE_MS + 10_000;
    let read = || vec![fact(A, STOCK, 5, read_at, None)];
    for (case, requested) in [("its own run", STOCK), ("a run for the other key", OTHER)] {
        let mut runs = misses.to_vec();
        runs.push(refresh_run(
            NOW + 35 * MINUTE_MS,
            read_at + 10_000,
            true,
            &[requested],
        ));
        let stale_again = read_at + 16 * MINUTE_MS;
        let due = x_round(&[STOCK], &miss_inputs(&runs), read(), stale_again);
        assert_eq!(requested_on(&due), [STOCK], "{case}");
        runs.push(missed_at(stale_again));
        let next = stale_again + MIN_INTERVAL_MS;
        let waiting_round = x_round(&[STOCK], &miss_inputs(&runs), read(), next - 1);
        assert!(requested_on(&waiting_round).is_empty(), "{case}");
        assert_values(
            coded(decision(&waiting_round, X, A), UNRESOLVED)[0],
            &held(STOCK, next),
        );
        let due = x_round(&[STOCK], &miss_inputs(&runs), read(), next);
        assert_eq!(requested_on(&due), [STOCK], "{case}");
    }

    let mut restarted = miss_inputs(&misses);
    restarted.instance_facts_loaded_at_unix_ms = Some(NOW + 16 * MINUTE_MS);
    let evaluation = x_round(
        &[STOCK],
        &restarted,
        vec![stale(STOCK)],
        NOW + 20 * MINUTE_MS,
    );
    assert_eq!(requested_on(&evaluation), [STOCK]);
    let evaluation = x_round(
        &[STOCK],
        &miss_inputs(&misses),
        vec![stale(STOCK)],
        NOW + 20 * MINUTE_MS,
    );
    assert!(requested_on(&evaluation).is_empty());
}

// Test 4 (rule 5): a failed reading is FR-1's. With a successful run three hours before NOW (K read
// an hour after it) and then one or three failed runs in a row, the latest T24's, the rounds within
// the failure backoff or the rest and at its end are byte for byte the rounds without the runs. A
// failure between two runs that left K unknown neither counts nor starts the count again: after the
// second of them K waits twice the minimum interval.
#[test]
fn refresh_miss_t4_a_failed_reading_is_fr1s_and_neither_counts_nor_ends_a_count() {
    let failure = Code::relayed(NAVIGATION_FAILED).expect("a registered code");
    let dispatched = NOW - 120_000;
    let failed_at = NOW - 100_000;
    let bytes = |evaluation: &PolicyEvaluation| {
        (
            serde_json::to_vec(&evaluation.reason_chains).expect("reason chains"),
            serde_json::to_vec(&evaluation.decisions).expect("decisions"),
            serde_json::to_vec(&evaluation.dispatch_intents).expect("dispatch intents"),
        )
    };
    for (streak, rest_end) in [
        (1_u16, failed_at + BACKOFF_MS),
        (3, dispatched + 2 * BACKOFF_MS),
    ] {
        let tasks = || {
            vec![refresh_state(
                dispatched,
                TaskTerminalState::Failed,
                Some(failed_at),
                streak,
            )]
        };
        let mut runs = vec![refresh_run(
            NOW - 3 * HOUR_MS,
            NOW - 3 * HOUR_MS + 20_000,
            true,
            &[STOCK],
        )];
        for before in (0..u64::from(streak)).rev() {
            let at = dispatched - before * 15 * MINUTE_MS;
            runs.push(refresh_run(at, at + 20_000, false, &[STOCK]));
        }
        let dispatched_today = u32::from(streak) + 1;
        let with_runs = inputs(vec![FactRefreshReader {
            runs,
            ..reader(dispatched_today, Some(failure))
        }]);
        let without = inputs(vec![reader(dispatched_today, Some(failure))]);
        for at in [NOW, rest_end] {
            assert_eq!(
                bytes(&evaluate_stock(&with_runs, tasks(), at)),
                bytes(&evaluate_stock(&without, tasks(), at)),
                "{streak} failures, at {at}"
            );
        }
    }

    let runs = [
        missed_at(NOW),
        refresh_run(
            NOW + 5 * MINUTE_MS,
            NOW + 5 * MINUTE_MS + 20_000,
            false,
            &[STOCK],
        ),
        missed_at(NOW + 16 * MINUTE_MS),
    ];
    let until = NOW + 16 * MINUTE_MS + 2 * MIN_INTERVAL_MS;
    let waiting_round = x_round(&[STOCK], &miss_inputs(&runs), vec![stale(STOCK)], until - 1);
    assert!(requested_on(&waiting_round).is_empty());
    assert_values(
        coded(decision(&waiting_round, X, A), UNRESOLVED)[0],
        &held(STOCK, until),
    );
    let due = x_round(&[STOCK], &miss_inputs(&runs), vec![stale(STOCK)], until);
    assert_eq!(requested_on(&due), [STOCK]);
}

// Test 5 (rule 5): when every key R_I was requested for was read, the round is the one of before. On
// T21's fixture (R_I read K a minute ago and K has expired since) and on the same with K fresh, the
// reader's runs (two hours and one hour before NOW, the second failed, and the latest, all for K,
// which was read after each) leave the reason chains, decisions and intents byte for byte those of
// the same rounds without runs, inside R_I's minimum interval and at its end.
#[test]
fn refresh_miss_t5_when_every_requested_key_was_read_the_round_is_byte_for_byte_the_one_of_before()
{
    let bytes = |evaluation: &PolicyEvaluation| {
        (
            serde_json::to_vec(&evaluation.reason_chains).expect("reason chains"),
            serde_json::to_vec(&evaluation.decisions).expect("decisions"),
            serde_json::to_vec(&evaluation.dispatch_intents).expect("dispatch intents"),
        )
    };
    let dispatched = NOW - 60_000;
    let interval_end = dispatched + MIN_INTERVAL_MS;
    let tasks = || {
        vec![refresh_state(
            dispatched,
            TaskTerminalState::Succeeded,
            Some(dispatched + 10_000),
            0,
        )]
    };
    let runs = vec![
        refresh_run(
            NOW - 2 * HOUR_MS,
            NOW - 2 * HOUR_MS + 10_000,
            true,
            &[STOCK],
        ),
        refresh_run(NOW - HOUR_MS, NOW - HOUR_MS + 10_000, false, &[STOCK]),
        refresh_run(dispatched, dispatched + 10_000, true, &[STOCK]),
    ];
    let with_runs = inputs(vec![FactRefreshReader {
        runs,
        ..reader(3, None)
    }]);
    let without = inputs(vec![reader(3, None)]);
    for (case, a_stock) in [
        (
            "read and expired since",
            fact(A, STOCK, 5, dispatched + 20_000, Some(NOW - 1_000)),
        ),
        ("read and fresh", fresh_stock(A, dispatched + 20_000)),
    ] {
        for at in [NOW, interval_end] {
            let round = |refresh: &FactRefreshInputs| {
                evaluate(
                    &stock_catalog(),
                    &[instance(A, &[]), instance(B, &[])],
                    vec![a_stock.clone(), fresh_stock(B, NOW - 60_000)],
                    tasks(),
                    refresh,
                    at,
                )
            };
            assert_eq!(
                bytes(&round(&with_runs)),
                bytes(&round(&without)),
                "{case} at {at}"
            );
        }
    }
}

// Test 6 (rule 4, IDLE-1P): A's game is closed by the idle action, and one run, ended a minute
// before NOW, left K unknown, so K waits until four minutes past NOW. Task X, which reads K through
// its trigger and is not due, takes no wake from the key's wait (its reason names the wait's end):
// the key alone never wakes the closed game, before its wait's end or at it, where the reading
// waits for the instance's next wake as IDLE-1P L-5 has it. Task ALPHA, due, reading K through its
// selection document, wakes at the wait's end and not before: no reading is dispatched before it,
// and at it R_I is dispatched as IDLE-1P L-6 dispatches it.
#[test]
fn refresh_miss_t6_on_a_closed_instance_the_keys_wait_wakes_nothing_before_its_end() {
    let runs = [refresh_run(
        NOW - 2 * MINUTE_MS,
        NOW - MINUTE_MS,
        true,
        &[STOCK],
    )];
    let until = NOW - MINUTE_MS + MIN_INTERVAL_MS;
    let closed = closed_a(miss_inputs(&runs));

    let evaluation = x_round(&[STOCK], &closed, vec![stale(STOCK)], NOW);
    assert!(intents_on(&evaluation, A).is_empty());
    assert!(refresh_decision(&evaluation, A).is_none());
    let waiting = decision(&evaluation, X, A);
    assert_eq!(refresh_codes(waiting), [UNRESOLVED]);
    assert_values(coded(waiting, UNRESOLVED)[0], &held(STOCK, until));
    assert_eq!(
        waiting.next_wake_unix_ms, None,
        "the key's wait is no wake of a task that is not due"
    );
    let evaluation = x_round(&[STOCK], &closed, vec![stale(STOCK)], until);
    assert!(intents_on(&evaluation, A).is_empty());
    assert_eq!(
        last_code(refresh_decision(&evaluation, A).expect("R_I's decision")),
        IDLE
    );
    assert_eq!(decision(&evaluation, X, A).next_wake_unix_ms, None);

    let stock_round = |at: u64| {
        evaluate(
            &stock_catalog(),
            &[instance(A, &[])],
            vec![expired_stock(A)],
            latest_state(&runs),
            &closed,
            at,
        )
    };
    let evaluation = stock_round(NOW);
    assert!(
        intents_on(&evaluation, A).is_empty(),
        "no reading before the wait's end"
    );
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [UNRESOLVED]);
    assert_values(
        coded(waiting, UNRESOLVED)[0],
        &held_as(STOCK, "fact_expired", until),
    );
    assert_eq!(waiting.next_wake_unix_ms, Some(until));
    let evaluation = stock_round(until);
    assert_eq!(
        refresh_intents_on(&evaluation, A),
        1,
        "{:#?}",
        evaluation.dispatch_intents
    );
}

// Test 7 (fix round 1; §3.7 row 5's sense of "still unknown"): two runs of R_I, NOW and five minutes
// and twenty seconds later, each wrote K, but with too little confidence for the selection
// document (100 against its 500), so ALPHA reads K as `fact_low_confidence`: such a record is no
// reading, and both runs count as runs that left K unknown. Five minutes after the second run's
// end, past R_I's own minimum interval, nothing is requested on A and ALPHA waits under
// `fact_refresh_unresolved` naming the end of K's wait, twice the minimum interval after that run's
// end, which is its wake; at that end K is requested.
#[test]
fn refresh_miss_t7_a_value_recognition_cannot_use_leaves_the_key_unknown_and_the_wait_grows() {
    let second_at = NOW + MIN_INTERVAL_MS + 20_000;
    let runs = [
        refresh_run(NOW, NOW + 20_000, true, &[STOCK]),
        refresh_run(second_at, second_at + 20_000, true, &[STOCK]),
    ];
    let until = second_at + 20_000 + 2 * MIN_INTERVAL_MS;
    let round = |at: u64| {
        evaluate(
            &stock_catalog(),
            &[instance(A, &[])],
            vec![ObservedFact {
                confidence_milli: 100,
                ..fact(A, STOCK, 5, second_at + 10_000, Some(NOW + DAY_MS))
            }],
            latest_state(&runs),
            &miss_inputs(&runs),
            at,
        )
    };

    let evaluation = round(second_at + 20_000 + MIN_INTERVAL_MS);
    assert!(requested_on(&evaluation).is_empty());
    assert!(refresh_decision(&evaluation, A).is_none());
    let waiting = decision(&evaluation, ALPHA, A);
    assert_eq!(refresh_codes(waiting), [UNRESOLVED]);
    assert_values(
        coded(waiting, UNRESOLVED)[0],
        &held_as(STOCK, "fact_low_confidence", until),
    );
    assert_eq!(waiting.next_wake_unix_ms, Some(until));
    assert_eq!(requested_on(&round(until)), [STOCK]);
}
