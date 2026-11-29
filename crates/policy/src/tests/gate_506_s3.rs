// SPDX-License-Identifier: AGPL-3.0-only

// #506 S3 (0.12.106; register §1.565; the coordinator's rulings of 11-29 in work order
// `rd-1123/brief-506-s3.md`; contracts/remedies.md section 4, "Schedule values"): a selected
// dispatch of a task that opts in with `dispatch_parameters: true` carries `spend_bounded` on
// `policy_dispatch_parameters`, true when anything of the evaluation bounds what it may spend and
// false only when nothing does; one answer decides it and whether the dispatch carries SS-6's spend
// values, so the two cannot disagree; a task that does not opt in is handed nothing new.
// - each bound of ruling 2 makes it true: a reserve on a consumed pool (t1), a valued pool's
//   written lines for a judged consumer (t2), a goal with a known gap on a produced pool (t3), a
//   spend line in effect on a pool consumed on net, which tells no turns, on both paths of the
//   score stage (t4);
// - each doubt of ruling 3's list makes it true: a reserve on a pool the task does not consume
//   (t5), a priced pool whose lines take no part (t6), a goal whose gap is not known (t7), a goal
//   record that cannot be read (t8);
// - none of them: false, a spend line pool without a line and a net of 0 under a line included
//   (t9);
// - without the opt-in nothing is handed and the reason is SS-6's alone, byte for byte (t10);
// - where the spend values carry no `run_cap` the answer is still true: a reading of "bounded" as
//   "told a `run_cap`" would have said false there (t11).
//
// Fix round 1 (the coordinator's rulings of 11-29 in work order `rd-1123/brief-506-s3-fix1.md`,
// after the independent review): a goal in force on a pool the task consumes, whatever it covers,
// makes it true (t12, ruling 1), in the older goal form too (t15, ruling 6); so do a candidate whose
// goals were left out because its game's root cannot be composed (t13, ruling 2), another task's
// reserve on a pool the task consumes (t14, ruling 3) and a consumed pool whose valuation is the
// pending marker, on both paths of the score stage (t16, ruling 6).
//
// The fixture: one instance, the window open all day, one task `task_s3` on an hourly clock, due at
// NOW, opted in unless a test says otherwise, and where a test says so one task beside it, of a lower
// priority and declared after it, so the round dispatches `task_s3`; five pools of the instance that
// do not regenerate, each read a minute before NOW where a test reads it: `pool.plain` (no
// valuation, no line), `pool.currency` (no valuation, `spend_line` 100 000 milli of 100 units),
// `pool.lined` (1000 milli a unit at the step 1, its stop line 4000 and hard line 1000 written),
// `pool.priced` (valued as `pool.lined`, no lines written) and `pool.goal` (no valuation, produced
// toward a goal); t16 adds `pool.pending`, whose valuation is the pending marker. Names are made up;
// no clock is read.

use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{Initiator, RESOURCE_TARGETS_FACT_KEY, RuntimeChannel};
use serde_json::{Value, json};

use super::gate_ss6::{goal, goals, stored};
use super::selection_catalog::{DAY_MS, HOUR_MS, NOW, fact, instance};
use crate::resource_targets::SpendValues;
use crate::{
    CatalogDocumentSource, CatalogSources, CompiledCatalog, DecisionReason, EvaluationFacts,
    EvaluationResources, EvaluationTime, FactValue, HostResourceSnapshot, LeftOutFacts,
    ObservedFact, PolicyCode, PolicyEvaluation, SCHEDULING_SCHEMA_VERSION_V2, ScopeSelector,
    TargetSetter, check_resource_targets, compile_catalog, evaluate, parse_resource_targets,
    project_fact_pools,
};

const A: &str = "instance-a";
const GAME: &str = "game-a";
const OPERATION: &str = "operation.run";
const MINUTE_MS: u64 = 60_000;
const TASK: &str = "task_s3";
/// No valuation, no line: nothing of the evaluation weighs what a run takes of it.
const PLAIN: &str = "pool.plain";
/// No valuation; `spend_line` 100 000 milli of 100 units.
const CURRENCY: &str = "pool.currency";
/// 1000 milli a unit at the step 1; its stop line 4000 and hard line 1000 written.
const LINED: &str = "pool.lined";
/// Valued as [`LINED`]; no lines written, so the defaults hold.
const PRICED: &str = "pool.priced";
/// No valuation; a goal drives it.
const GOAL: &str = "pool.goal";
/// Its valuation is the pending marker (t16 alone).
const PENDING: &str = "pool.pending";
/// A task beside [`TASK`] that produces the goal pool (t12, t15).
const MAKER: &str = "task_maker";
/// A task beside [`TASK`] that reserves the plain pool and consumes nothing (t14).
const KEEPER: &str = "task_keeper";
/// The line on the currency.
const LINE: u64 = 400;
/// The values SS-6 adds to `policy_dispatch_parameters`.
const SS6_KEYS: [&str; 3] = ["spend_allowances", "gaps_remaining", "run_cap"];

// t1 (ruling 2, a reserved pool it consumes). The task consumes 100 of the plain pool a run and
// reserves 100 of it, read at 1000: SS-6 tells it the allowance 900 at its entry 0 and `run_cap` 9,
// and `spend_bounded` is true.
#[test]
fn s3_t1_a_reserve_on_a_pool_the_task_consumes_bounds_its_spend() {
    let compiled = catalog(vec![reserving(
        opted(json!([consume(PLAIN, 100)]), json!([])),
        PLAIN,
        100,
    )]);
    let evaluation = round(&compiled, &[(PLAIN, 1_000)], None);
    let told = parameters(&evaluation).unwrap_or_else(|| panic!("told: {evaluation:#?}"));
    assert_eq!(
        told.outcome.value("spend_allowances"),
        Some(&json!([{"effect_index": 0, "spend_allowance": 900}])),
        "{told:?}"
    );
    assert_eq!(told.outcome.value("run_cap"), Some(&json!(9)), "{told:?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{told:?}");
}

// t2 (ruling 2, a valued pool with lines in effect). A judged task of the fixed value 50 000
// consumes 10 of the lined pool a run, read at 5000, and reserves nothing: its run leaves the pool
// above the hard line, so it is dispatched, and the pool's written lines take part in its spend
// values (an allowance above the hard line and a `run_cap`); `spend_bounded` is true.
#[test]
fn s3_t2_a_valued_pools_written_lines_bound_a_judged_consumers_spend() {
    let compiled = catalog(vec![judged(opted(json!([consume(LINED, 10)]), json!([])))]);
    let evaluation = round(&compiled, &[(LINED, 5_000)], None);
    let told = parameters(&evaluation).unwrap_or_else(|| panic!("told: {evaluation:#?}"));
    assert!(told.outcome.value("spend_allowances").is_some(), "{told:?}");
    assert!(told.outcome.value("run_cap").is_some(), "{told:?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{told:?}");
}

// t3 (ruling 2, a produced pool a goal covers). The task produces 10 of the goal pool a run, read
// at 45, under an active v2 goal of 100 on it: SS-6 tells it the gap 55 at its entry 0, no
// `run_cap` (it consumes nothing), and `spend_bounded` is true.
#[test]
fn s3_t3_a_goal_with_a_known_gap_on_a_pool_the_task_produces_bounds_its_spend() {
    let compiled = catalog(vec![opted(json!([]), json!([produce(GOAL, 10)]))]);
    let record = stored(&compiled, &goals(&[goal(GOAL, 100)]), NOW - HOUR_MS);
    let evaluation = round(&compiled, &[(GOAL, 45)], Some(record));
    let told = parameters(&evaluation).unwrap_or_else(|| panic!("told: {evaluation:#?}"));
    assert_eq!(
        told.outcome.value("gaps_remaining"),
        Some(&json!([{"effect_index": 0, "gap_remaining": 55}])),
        "{told:?}"
    );
    assert_eq!(told.outcome.value("run_cap"), None, "{told:?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{told:?}");
}

// t4 (ruling 2, a pool it consumes on net with a spend line in effect). A judged task of the fixed
// value 50 000 consumes 150 of the currency a run and reserves nothing, under a line of 400. Read
// at 600 its run leaves 450, not pressed; read at 500 it leaves 350, pressed 25 000, `B` 25 000;
// dispatched either way and told no spend value (the line's turns are a term only among other
// terms), yet `spend_bounded` is true. The same at 600 in a catalog of the currency alone, where
// the score stage computes no spend values at all (no reserve, no valued pool, a record of lines
// alone): still true.
#[test]
fn s3_t4_a_spend_line_in_effect_bounds_a_spend_it_tells_no_turns() {
    let spender = || judged(opted(json!([consume(CURRENCY, 150)]), json!([])));
    let compiled = catalog(vec![spender()]);
    let line = goal_record(&compiled, &v3(vec![line_target(CURRENCY, LINE)]));
    for reading in [600, 500] {
        let evaluation = round(&compiled, &[(CURRENCY, reading)], Some(line.clone()));
        assert!(!carries_spend_values(&evaluation), "{evaluation:#?}");
        assert_eq!(
            spend_bounded(&evaluation),
            Some(true),
            "read at {reading}: {evaluation:#?}"
        );
    }

    let alone = catalog_of(vec![spender()], json!([currency_pool()]));
    let line = goal_record(&alone, &v3(vec![line_target(CURRENCY, LINE)]));
    let evaluation = round(&alone, &[(CURRENCY, 600)], Some(line));
    assert!(!carries_spend_values(&evaluation), "{evaluation:#?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{evaluation:#?}");
}

// t5 (ruling 3, in doubt: a reserve on a pool it does not consume). The task consumes nothing and
// reserves 100 of the plain pool, read at 1000: no spend value, and `spend_bounded` is true.
#[test]
fn s3_t5_a_reserve_on_a_pool_the_task_does_not_consume_counts_as_a_bound() {
    let compiled = catalog(vec![reserving(opted(json!([]), json!([])), PLAIN, 100)]);
    let evaluation = round(&compiled, &[(PLAIN, 1_000)], None);
    assert!(!carries_spend_values(&evaluation), "{evaluation:#?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{evaluation:#?}");
}

// t6 (ruling 3, in doubt: a priced pool whose lines take no part). The task consumes 10 of the
// priced pool a run, read at 5000, its lines the defaults: unjudged, and judged with the fixed value
// 50 000 (`B` 40 000). Neither is told a spend value, and `spend_bounded` is true for both.
#[test]
fn s3_t6_a_priced_pool_whose_lines_take_no_part_counts_as_a_bound() {
    let plain = || opted(json!([consume(PRICED, 10)]), json!([]));
    for (label, task) in [("unjudged", plain()), ("judged", judged(plain()))] {
        let evaluation = round(&catalog(vec![task]), &[(PRICED, 5_000)], None);
        assert!(
            !carries_spend_values(&evaluation),
            "{label}: {evaluation:#?}"
        );
        assert_eq!(
            spend_bounded(&evaluation),
            Some(true),
            "{label}: {evaluation:#?}"
        );
    }
}

// t7 (ruling 3, in doubt: a goal whose gap is not known). t3's task and goal with the goal pool not
// read: the goal is pending, no gap is told, and `spend_bounded` is true.
#[test]
fn s3_t7_a_goal_whose_gap_is_not_known_counts_as_a_bound() {
    let compiled = catalog(vec![opted(json!([]), json!([produce(GOAL, 10)]))]);
    let record = stored(&compiled, &goals(&[goal(GOAL, 100)]), NOW - HOUR_MS);
    let evaluation = round(&compiled, &[], Some(record));
    assert!(!carries_spend_values(&evaluation), "{evaluation:#?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{evaluation:#?}");
}

// t8 (ruling 3, in doubt: a goal record that cannot be read). The task consumes 10 of the plain pool
// a run, read at 1000: with a record of the instance that holds no record list, the instance runs
// base scheduling and `spend_bounded` is true; without the record it is false.
#[test]
fn s3_t8_a_goal_record_that_cannot_be_read_counts_as_a_bound() {
    let compiled = catalog(vec![opted(json!([consume(PLAIN, 10)]), json!([]))]);
    let unreadable = ObservedFact {
        scope: ScopeSelector::Instance {
            instance_id: A.to_owned(),
        },
        fact_key: RESOURCE_TARGETS_FACT_KEY.to_owned(),
        value: FactValue::Integer(1),
        observed_at_unix_ms: NOW - HOUR_MS,
        expires_at_unix_ms: None,
        confidence_milli: 1000,
    };
    let evaluation = round(&compiled, &[(PLAIN, 1_000)], Some(unreadable));
    assert_eq!(spend_bounded(&evaluation), Some(true), "{evaluation:#?}");
    let evaluation = round(&compiled, &[(PLAIN, 1_000)], None);
    assert_eq!(spend_bounded(&evaluation), Some(false), "{evaluation:#?}");
}

// t9 (ruling 2: false only when nothing bounds the spend). The task consumes 10 of the plain pool,
// read at 1000; a judged task of the fixed value 50 000 consumes 150 of the currency, read at 600,
// with no line in effect; the same task producing 150 of the currency too, under the line of 400
// (its net 0): each is dispatched, told no spend value, and `spend_bounded` is false.
#[test]
fn s3_t9_with_none_of_these_the_spend_is_unbounded() {
    let plain = catalog(vec![opted(json!([consume(PLAIN, 10)]), json!([]))]);
    let spender = catalog(vec![judged(opted(
        json!([consume(CURRENCY, 150)]),
        json!([]),
    ))]);
    let netted = catalog(vec![judged(opted(
        json!([consume(CURRENCY, 150)]),
        json!([produce(CURRENCY, 150)]),
    ))]);
    let line = goal_record(&netted, &v3(vec![line_target(CURRENCY, LINE)]));
    for (label, evaluation) in [
        ("plain", round(&plain, &[(PLAIN, 1_000)], None)),
        ("no line", round(&spender, &[(CURRENCY, 600)], None)),
        ("net 0", round(&netted, &[(CURRENCY, 600)], Some(line))),
    ] {
        assert!(
            !carries_spend_values(&evaluation),
            "{label}: {evaluation:#?}"
        );
        assert_eq!(
            spend_bounded(&evaluation),
            Some(false),
            "{label}: {evaluation:#?}"
        );
    }
}

// t10 (ruling 4: a catalog that does not opt in keeps its bytes). t1's task without the member: its
// reason is, byte for byte, the one SS-6 builds of its allowance 900 and `run_cap` 9 alone, no
// `spend_bounded`. t9's plain task without the member, and with `dispatch_parameters: false`: no
// `policy_dispatch_parameters` at all.
#[test]
fn s3_t10_without_the_opt_in_nothing_is_handed_and_the_reason_is_ss6s_alone() {
    let reserved = catalog(vec![reserving(
        unopted(opted(json!([consume(PLAIN, 100)]), json!([]))),
        PLAIN,
        100,
    )]);
    let evaluation = round(&reserved, &[(PLAIN, 1_000)], None);
    let told = parameters(&evaluation).unwrap_or_else(|| panic!("told: {evaluation:#?}"));
    let outcome = SpendValues {
        spend_allowances: vec![(0, 900)],
        gaps_remaining: Vec::new(),
        run_cap: Some(9),
    }
    .add_to(Outcome::new(PolicyCode::PolicyDispatchParameters));
    let expected = DecisionReason {
        detail: outcome.to_string(),
        outcome,
    };
    assert_eq!(told, &expected);
    assert_eq!(
        serde_json::to_vec(&told.outcome).expect("reason bytes"),
        serde_json::to_vec(&expected.outcome).expect("expected bytes")
    );
    assert_eq!(told.outcome.value("spend_bounded"), None, "{told:?}");

    for opt_in in [None, Some(false)] {
        let mut task = unopted(opted(json!([consume(PLAIN, 10)]), json!([])));
        if let Some(written) = opt_in {
            task["dispatch_parameters"] = json!(written);
        }
        let evaluation = round(&catalog(vec![task]), &[(PLAIN, 1_000)], None);
        assert!(
            evaluation
                .dispatch_intents
                .iter()
                .any(|intent| intent.task_id == TASK),
            "{opt_in:?}: {evaluation:#?}"
        );
        assert!(
            parameters(&evaluation).is_none(),
            "{opt_in:?}: {evaluation:#?}"
        );
    }
}

// t11 (ruling 2: the spend values' decision and `spend_bounded` are one answer). Where the spend
// values carry no `run_cap`, a separate reading of "bounded" as "told a `run_cap`" would have said
// false; the one answer says true. The task reserves 100 of the plain pool, read at 1000, and
// consumes it by its expectation, 100 000 thousandths a run: told the allowance 900 and no
// `run_cap` (one run may spend more than its expectation), and `spend_bounded` is true; t3's
// producer, told its gap and no `run_cap`, is true too.
#[test]
fn s3_t11_the_spend_values_and_spend_bounded_are_one_answer() {
    let expected_spend = catalog(vec![reserving(
        opted(json!([by_expectation(PLAIN, 100_000)]), json!([])),
        PLAIN,
        100,
    )]);
    let evaluation = round(&expected_spend, &[(PLAIN, 1_000)], None);
    let told = parameters(&evaluation).unwrap_or_else(|| panic!("told: {evaluation:#?}"));
    assert_eq!(
        told.outcome.value("spend_allowances"),
        Some(&json!([{"effect_index": 0, "spend_allowance": 900}])),
        "{told:?}"
    );
    assert_eq!(told.outcome.value("run_cap"), None, "{told:?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{told:?}");

    let producer = catalog(vec![opted(json!([]), json!([produce(GOAL, 10)]))]);
    let record = stored(&producer, &goals(&[goal(GOAL, 100)]), NOW - HOUR_MS);
    let evaluation = round(&producer, &[(GOAL, 45)], Some(record));
    assert!(carries_spend_values(&evaluation), "{evaluation:#?}");
    let told = parameters(&evaluation).unwrap_or_else(|| panic!("told: {evaluation:#?}"));
    assert_eq!(told.outcome.value("run_cap"), None, "{told:?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{told:?}");
}

// t12 (fix round 1, ruling 1: a goal on a pool the task consumes, whatever it covers). The task
// consumes 10 of the goal pool a run, read at 1000, and produces nothing; the maker beside it
// produces 10 of it. An active v2 goal of 100 on the pool, met, covers the maker and not the task,
// and the pool has no valuation and no line: the task is told no spend value, and `spend_bounded` is
// true; without the goal record it is false.
#[test]
fn s3_t12_a_goal_on_a_pool_the_task_consumes_bounds_its_spend() {
    let compiled = consumer_and_maker();
    let record = stored(&compiled, &goals(&[goal(GOAL, 100)]), NOW - HOUR_MS);
    let evaluation = round(&compiled, &[(GOAL, 1_000)], Some(record));
    assert!(!carries_spend_values(&evaluation), "{evaluation:#?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{evaluation:#?}");
    let evaluation = round(&compiled, &[(GOAL, 1_000)], None);
    assert_eq!(spend_bounded(&evaluation), Some(false), "{evaluation:#?}");
}

// t13 (fix round 1, ruling 2: a candidate whose goals were left out). t3's producer and goal, the
// goal pool read at 45, in a round where the instance's game's root cannot be composed: the candidate
// is judged as on an instance without a record, so it is told no gap; what the record would bound is
// not known, and `spend_bounded` is true. The same producer on an instance without a record is false.
#[test]
fn s3_t13_a_candidate_whose_goals_were_left_out_counts_as_a_bound() {
    let compiled = catalog(vec![opted(json!([]), json!([produce(GOAL, 10)]))]);
    let record = stored(&compiled, &goals(&[goal(GOAL, 100)]), NOW - HOUR_MS);
    let mut voided = LeftOutFacts::default();
    voided.void_targets(A);
    let evaluation = round_left_out(&compiled, &[(GOAL, 45)], Some(record), &voided);
    assert!(!carries_spend_values(&evaluation), "{evaluation:#?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{evaluation:#?}");
    let evaluation = round(&compiled, &[(GOAL, 45)], None);
    assert_eq!(spend_bounded(&evaluation), Some(false), "{evaluation:#?}");
}

// t14 (fix round 1, ruling 3: another task's reserve on a pool the task consumes). The task consumes
// 10 of the plain pool a run, read at 1000, and reserves nothing; the keeper beside it consumes
// nothing and reserves 100 of the pool. The reserve gate holds only the task that declares the
// reserve, so the task is told no spend value; someone wants 100 kept there, and `spend_bounded` is
// true. The task alone is false.
#[test]
fn s3_t14_another_tasks_reserve_on_a_pool_the_task_consumes_counts_as_a_bound() {
    let consumer = || opted(json!([consume(PLAIN, 10)]), json!([]));
    let kept = catalog(vec![
        consumer(),
        reserving(beside(KEEPER, json!([]), json!([])), PLAIN, 100),
    ]);
    let evaluation = round(&kept, &[(PLAIN, 1_000)], None);
    assert!(!carries_spend_values(&evaluation), "{evaluation:#?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{evaluation:#?}");
    let evaluation = round(&catalog(vec![consumer()]), &[(PLAIN, 1_000)], None);
    assert_eq!(spend_bounded(&evaluation), Some(false), "{evaluation:#?}");
}

// t15 (fix round 1, ruling 6: the older goal form). t12's two tasks under an active v1 document of
// one target of 100 on the goal pool that names the maker alone, the pool read at 1000 (met): the
// task, which the target does not name, consumes its pool, is told no spend value, and
// `spend_bounded` is true.
#[test]
fn s3_t15_an_older_goal_on_a_pool_the_task_consumes_bounds_its_spend() {
    let compiled = consumer_and_maker();
    let record = stored(&compiled, &v1_goal(GOAL, 100, MAKER), NOW - HOUR_MS);
    let evaluation = round(&compiled, &[(GOAL, 1_000)], Some(record));
    assert!(!carries_spend_values(&evaluation), "{evaluation:#?}");
    assert_eq!(spend_bounded(&evaluation), Some(true), "{evaluation:#?}");
}

// t16 (fix round 1, ruling 6: a pool whose valuation is the pending marker). The task, unjudged,
// consumes 10 of the pending pool a run, read at 1000. In a catalog of that pool alone the score
// stage takes its shortcut (no declared valuation, reserve, goal record or selection document);
// beside the five pools it does not. Either way the task is told no spend value, and
// `spend_bounded` is true: the evaluation prices what a run takes of the pool once its worth is
// declared.
#[test]
fn s3_t16_a_pool_whose_valuation_is_pending_counts_as_a_bound() {
    let consumer = || opted(json!([consume(PENDING, 10)]), json!([]));
    let mut beside_five = pools();
    beside_five
        .as_array_mut()
        .expect("the fixture's pools")
        .push(pending_pool());
    for (label, compiled) in [
        (
            "alone",
            catalog_of(vec![consumer()], json!([pending_pool()])),
        ),
        ("beside the five", catalog_of(vec![consumer()], beside_five)),
    ] {
        let evaluation = round(&compiled, &[(PENDING, 1_000)], None);
        assert!(
            !carries_spend_values(&evaluation),
            "{label}: {evaluation:#?}"
        );
        assert_eq!(
            spend_bounded(&evaluation),
            Some(true),
            "{label}: {evaluation:#?}"
        );
    }
}

// ---- The round ----

/// The fact key a pool of the fixture is read from: `resource.` and its id without `pool.`.
fn key_of(pool: &str) -> String {
    format!("resource.{}", &pool["pool.".len()..])
}

/// One round at NOW over `catalog`: each `(pool, reading)` of `readings` read a minute before NOW
/// (a pool it does not name is not read), the instance's goal record `record`, the instance on its
/// own host, every candidate admitted.
fn round(
    catalog: &CompiledCatalog,
    readings: &[(&str, i64)],
    record: Option<ObservedFact>,
) -> PolicyEvaluation {
    let (facts, resources) = round_inputs(catalog, readings, record);
    evaluate(catalog, &facts, &resources, time(NOW), 11)
        .unwrap_or_else(|error| panic!("the round evaluates: {error}"))
}

/// [`round`] through the entry point that takes what the Runtime's projection left out,
/// `left_out` (the forward projection's; with nothing left out it is [`evaluate`]).
fn round_left_out(
    catalog: &CompiledCatalog,
    readings: &[(&str, i64)],
    record: Option<ObservedFact>,
    left_out: &LeftOutFacts,
) -> PolicyEvaluation {
    let (facts, resources) = round_inputs(catalog, readings, record);
    crate::evaluator::evaluate_with_given_readings(
        catalog,
        &facts,
        &resources,
        time(NOW),
        11,
        left_out,
    )
    .unwrap_or_else(|error| panic!("the round evaluates: {error}"))
}

/// The facts and the projected resources of [`round`].
fn round_inputs(
    catalog: &CompiledCatalog,
    readings: &[(&str, i64)],
    record: Option<ObservedFact>,
) -> (EvaluationFacts, EvaluationResources) {
    let mut facts = EvaluationFacts {
        ledger_position: 7,
        fact_snapshot_id: "snapshot:fixture-506-s3".to_owned(),
        facts: readings
            .iter()
            .map(|(pool, reading)| fact(A, &key_of(pool), *reading, NOW - MINUTE_MS, None))
            .collect(),
        outcomes: Vec::new(),
        tasks: Vec::new(),
        instances: vec![instance(A, &[])],
        priority_offsets: Vec::new(),
    };
    facts.facts.extend(record);
    let resources = project_fact_pools(
        catalog,
        &facts,
        &EvaluationResources {
            pools: Vec::new(),
            hosts: vec![HostResourceSnapshot {
                host_id: format!("host.{A}"),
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
    (facts, resources)
}

fn time(at: u64) -> EvaluationTime {
    EvaluationTime {
        unix_ms: at,
        monotonic_ms: at,
    }
}

/// The one `policy_dispatch_parameters` of the round's dispatch of [`TASK`], if its chain carries
/// one; the round must dispatch it.
fn parameters(evaluation: &PolicyEvaluation) -> Option<&DecisionReason> {
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == TASK && intent.instance_id == A)
        .unwrap_or_else(|| panic!("a dispatch of {TASK}: {evaluation:#?}"));
    let chain = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .unwrap_or_else(|| panic!("the dispatch's reason chain: {evaluation:#?}"));
    let reasons = chain
        .reasons
        .iter()
        .filter(|given| given.outcome.is(PolicyCode::PolicyDispatchParameters))
        .collect::<Vec<_>>();
    match reasons.as_slice() {
        [] => None,
        [reason] => Some(*reason),
        _ => panic!("one policy_dispatch_parameters on the chain: {chain:#?}"),
    }
}

/// The `spend_bounded` the round's dispatch of [`TASK`] carries; `None` without one.
fn spend_bounded(evaluation: &PolicyEvaluation) -> Option<bool> {
    parameters(evaluation)
        .and_then(|told| told.outcome.value("spend_bounded"))
        .and_then(Value::as_bool)
}

/// Whether the round's dispatch of [`TASK`] carries one of SS-6's spend values.
fn carries_spend_values(evaluation: &PolicyEvaluation) -> bool {
    parameters(evaluation)
        .is_some_and(|told| SS6_KEYS.iter().any(|key| told.outcome.value(key).is_some()))
}

// ---- The goal documents ----

/// The line of `at_least` on `pool`: a target that carries nothing but its amount.
fn line_target(pool: &str, at_least: u64) -> Value {
    json!({
        "id": "line",
        "resource": pool,
        "condition": {"kind": "at_least", "amount": at_least},
        "apply": {"mode": "adjust", "weight": "score_stage"}
    })
}

/// The active v1 document of one target of `at_least` on `pool` naming `task_id` alone, with its
/// own step 1 and importance 1000, valid for a day.
fn v1_goal(pool: &str, at_least: u64, task_id: &str) -> Value {
    json!({
        "schema_version": "actingcommand.resource-targets.v1",
        "instance": A,
        "valid_until_unix_ms": NOW + DAY_MS,
        "targets": [{
            "id": "older",
            "resource": pool,
            "condition": {"kind": "at_least", "amount": at_least},
            "scale": 1,
            "importance_milli": 1000,
            "rule": "shortfall_linear",
            "apply": {"mode": "adjust", "weight": "score_stage"},
            "tasks": [task_id]
        }]
    })
}

/// The v3 document of `targets` for the instance.
fn v3(targets: Vec<Value>) -> Value {
    json!({
        "schema_version": "actingcommand.resource-targets.v3",
        "instance": A,
        "targets": targets
    })
}

/// The record `document` writes, checked against `compiled` and stored as the formal entry stores
/// it for a Lab connection, an hour before NOW (#455 SL3's fixture does the same).
fn goal_record(compiled: &CompiledCatalog, document: &Value) -> ObservedFact {
    let parsed = parse_resource_targets(&serde_json::to_vec(document).expect("document bytes"))
        .unwrap_or_else(|error| panic!("the goal parses: {error:?}"));
    let set_at = NOW - HOUR_MS;
    let checked_facts = EvaluationFacts {
        ledger_position: 7,
        fact_snapshot_id: "snapshot:fixture-506-s3".to_owned(),
        facts: Vec::new(),
        outcomes: Vec::new(),
        tasks: Vec::new(),
        instances: vec![instance(A, &[])],
        priority_offsets: Vec::new(),
    };
    let accepted = check_resource_targets(&parsed, compiled, &checked_facts, time(set_at))
        .unwrap_or_else(|error| panic!("the goal is accepted: {error:?}"));
    let composed = accepted
        .compose(
            None,
            Some(TargetSetter {
                set_unix_ms: set_at,
                channel: RuntimeChannel::Lab,
                initiator: Some(Initiator::LabCli),
            }),
        )
        .unwrap_or_else(|error| panic!("the goal composes: {error:?}"))
        .expect("with a setter every document composes");
    ObservedFact {
        scope: ScopeSelector::Instance {
            instance_id: A.to_owned(),
        },
        fact_key: RESOURCE_TARGETS_FACT_KEY.to_owned(),
        value: FactValue::RecordList(
            serde_json::from_value(serde_json::to_value(&composed.rows).expect("rows"))
                .expect("record list"),
        ),
        observed_at_unix_ms: set_at,
        expires_at_unix_ms: composed.expires_at_unix_ms,
        confidence_milli: 1000,
    }
}

// ---- The catalog ----

fn effect(pool: &str, direction: &str, amount: u64) -> Value {
    json!({
        "pool_id": pool,
        "direction": direction,
        "amount": amount,
        "observation_source": "scan_verified",
        "confidence_milli": 1000
    })
}

fn consume(pool: &str, amount: u64) -> Value {
    effect(pool, "consume", amount)
}

fn produce(pool: &str, amount: u64) -> Value {
    effect(pool, "produce", amount)
}

/// A consumption of `milli` thousandths of a unit of `pool` a run declared by its expectation
/// (SS-2g): no integer `amount`.
fn by_expectation(pool: &str, milli: u64) -> Value {
    json!({
        "pool_id": pool,
        "direction": "consume",
        "expected_amount_milli": milli,
        "observation_source": "scan_verified",
        "confidence_milli": 1000
    })
}

/// [`TASK`] of the game on an hourly clock with `consumes` and `produces`, of priority 100, opted in
/// to `dispatch_parameters`; not judged by its net benefit.
fn opted(consumes: Value, produces: Value) -> Value {
    json!({
        "id": TASK,
        "scope": {"kind": "game", "game_id": GAME},
        "entrypoint": {"operation_id": OPERATION},
        "procedure_ref": format!("procedure.{TASK}"),
        "priority": 100,
        "trigger": {
            "kind": "clock",
            "schedule": {
                "kind": "interval",
                "clock_source": {"kind": "local"},
                "every_ms": HOUR_MS,
                "anchor_ms": 0
            }
        },
        "feedback_stop": {
            "kind": "outcome",
            "task_id": TASK,
            "outcome_key": "completed",
            "comparison": "eq",
            "value": {"type": "boolean", "value": true}
        },
        "consumes": consumes,
        "produces": produces,
        "on_failure": {
            "action": "continue",
            "retry_limit": 2,
            "retry_backoff_ms": 30000,
            "escalation_threshold": 3
        },
        "sensitive": false,
        "next_run_clamp_ms": DAY_MS,
        "yield_points": [],
        "expected_duration_ms": 60_000,
        "cooldown_ms": 1000,
        "load_profile": {"kind": "weighted", "cpu_milli": 200, "gpu_milli": 100, "io_milli": 300},
        "strategic_weight_milli": 1000,
        "instance_overrides": [],
        "dispatch_parameters": true
    })
}

/// `task` without `dispatch_parameters`.
fn unopted(mut task: Value) -> Value {
    task.as_object_mut()
        .expect("a task object")
        .remove("dispatch_parameters");
    task
}

/// `task` judged by its net benefit, with the fixed value 50 000 milli.
fn judged(mut task: Value) -> Value {
    task["benefit_judged"] = json!(true);
    task["benefit_fixed_value_milli"] = json!(50_000);
    task
}

/// `task` reserving `at_least` of `pool`.
fn reserving(mut task: Value, pool: &str, at_least: u64) -> Value {
    task["reserves"] = json!([{"pool_id": pool, "at_least": at_least}]);
    task
}

/// A task `task_id` beside [`TASK`], as [`opted`] builds it but of priority 50 and not opted in, so
/// a round in which both are due dispatches [`TASK`] (declared first, too).
fn beside(task_id: &str, consumes: Value, produces: Value) -> Value {
    let mut task = unopted(opted(consumes, produces));
    task["id"] = json!(task_id);
    task["procedure_ref"] = json!(format!("procedure.{task_id}"));
    task["priority"] = json!(50);
    task["feedback_stop"]["task_id"] = json!(task_id);
    task
}

/// t12's and t15's catalog: [`TASK`] consuming 10 of the goal pool a run, the maker beside it
/// producing 10 of it.
fn consumer_and_maker() -> CompiledCatalog {
    catalog(vec![
        opted(json!([consume(GOAL, 10)]), json!([])),
        beside(MAKER, json!([]), json!([produce(GOAL, 10)])),
    ])
}

/// A pool of the instance that does not regenerate, read from [`key_of`] its id, of capacity
/// 10 000, without a valuation.
fn declared_pool(id: &str) -> Value {
    json!({
        "id": id,
        "scope": {"kind": "instance", "instance_id": A},
        "capacity": 10_000,
        "projection": {"kind": "none"},
        "observation": {"kind": "fact", "fact_key": key_of(id)},
        "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 500},
        "group_delay": {"minimum_delay_ms": 60000, "maximum_delay_ms": 300000}
    })
}

/// 1000 milli a unit at the step 1.
fn valuation() -> Value {
    json!({"name": "Fixture", "unit": "unit", "scale": 1, "base_weight_milli": 1000})
}

/// The pending pool: no worth known yet, its valuation the pending marker.
fn pending_pool() -> Value {
    let mut pending = declared_pool(PENDING);
    pending["valuation"] = json!(crate::PENDING_MARKER);
    pending
}

/// The currency: `spend_line` 100 000 milli of 100 units.
fn currency_pool() -> Value {
    let mut currency = declared_pool(CURRENCY);
    currency["spend_line"] =
        json!({"price_milli": 100_000, "scale": 100, "income_floor_milli_per_day": 0});
    currency
}

/// The five pools of the fixture.
fn pools() -> Value {
    let mut lined = declared_pool(LINED);
    lined["valuation"] = valuation();
    lined["stop_line"] = json!(4_000);
    lined["hard_line"] = json!(1_000);
    let mut priced = declared_pool(PRICED);
    priced["valuation"] = valuation();
    json!([
        declared_pool(PLAIN),
        currency_pool(),
        lined,
        priced,
        declared_pool(GOAL)
    ])
}

/// The catalog of `task_list` over the five pools.
fn catalog(task_list: Vec<Value>) -> CompiledCatalog {
    catalog_of(task_list, pools())
}

/// The catalog of `task_list` over `pool_list`, one activity profile open all day.
fn catalog_of(task_list: Vec<Value>, pool_list: Value) -> CompiledCatalog {
    let header = json!({
        "catalog_id": "fixture.506-s3",
        "catalog_version": 1,
        "approval_refs": ["approval:fixture-506-s3"]
    });
    let document = |member: &str, entries: Value| {
        let mut document = json!({
            "schema_version": SCHEDULING_SCHEMA_VERSION_V2,
            "catalog": header,
        });
        document[member] = entries;
        document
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
    let source = |name: &str, declared: &Value| {
        CatalogDocumentSource::new(
            format!("memory://fixture-506-s3/{name}.json"),
            serde_json::to_vec(declared).expect("fixture document bytes"),
        )
    };
    compile_catalog(&CatalogSources {
        tasks: source("tasks", &document("tasks", Value::Array(task_list))),
        pools: source("pools", &document("pools", pool_list)),
        activity: source("activity", &document("profiles", json!([profile]))),
        timeline: source("timeline", &document("events", json!([]))),
        selection: None,
    })
    .unwrap_or_else(|failure| panic!("the catalog compiles: {:?}", failure.diagnostics()))
}
