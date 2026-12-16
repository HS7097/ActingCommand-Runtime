// SPDX-License-Identifier: AGPL-3.0-only

// STOP-LINT (contracts/standard-pack-schedule.md, "A rule that runs again after nothing was done"):
// the policy crate's comparison of each rule of a `schedule.json` with the ends of its package on
// which a run did nothing (`standard_pack_ends_not_stopped`). A rule bounded by nothing of its own
// that neither stops on such an end nor names it in its trigger is one finding per end; a rule
// bounded by something of its own, or that handles the end, is none. The package's ends are given
// by the test as the Runtime's metadata reader would answer them (`no_effect_end_keys`), so every
// case here is about the rule. Neutral fixtures only; no clock, no file, no Runtime.

use crate::{StandardPackEndNotStopped, standard_pack_ends_not_stopped};
use actingcommand_contract::{StandardPackSchedule, parse_standard_pack_schedule};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::convert::Infallible;

const RULE: &str = "fixture.rule";
const OTHER: &str = "fixture.other";
/// The end on which the run did its work: never one of the ends given.
const DONE: &str = "done";
/// Two ends on which a run did nothing.
const NOTHING: &str = "nothing";
const EMPTY: &str = "empty";

fn package_of(rule: &str) -> String {
    format!("{rule}.package")
}

fn outcome(task_id: &str, key: &str) -> Value {
    json!({
        "kind": "outcome",
        "task_id": task_id,
        "outcome_key": key,
        "comparison": "eq",
        "value": {"type": "boolean", "value": true}
    })
}

fn clock() -> Value {
    json!({
        "kind": "clock",
        "schedule": {
            "kind": "interval",
            "clock_source": {"kind": "local"},
            "every_ms": 3600000,
            "anchor_ms": 0
        }
    })
}

/// The trigger of the rule that waits for nothing of its own: an event's window.
fn window() -> Value {
    json!({"kind": "timeline_active", "event_id": "fixture.window"})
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

/// A `fact` predicate on `fact_key`, a boolean.
fn fact(fact_key: &str) -> Value {
    json!({
        "kind": "fact",
        "fact_key": fact_key,
        "comparison": "eq",
        "value": {"type": "boolean", "value": true},
        "max_age_ms": null
    })
}

fn completed(task_id: &str, since_own_run: Option<bool>) -> Value {
    let mut predicate = json!({
        "kind": "dependency_completed",
        "task_id": task_id,
        "terminal_states": ["succeeded"]
    });
    if let Some(edge) = since_own_run {
        predicate["since_own_run"] = json!(edge);
    }
    predicate
}

/// The rule `id` of the package `<id>.package` with its trigger and stop; the reader of
/// `schedule.json` reads no other member, and the comparison reads these two, `reserves` and
/// `loop_budget`.
fn rule(id: &str, trigger: Value, feedback_stop: Value) -> Value {
    json!({
        "id": id,
        "package_id": package_of(id),
        "trigger": trigger,
        "feedback_stop": feedback_stop
    })
}

fn read(rules: Vec<Value>) -> StandardPackSchedule {
    let document = json!({"schema_version": "actingcommand.schedule.v1", "rules": rules});
    parse_standard_pack_schedule(&serde_json::to_vec(&document).expect("schedule bytes"))
        .unwrap_or_else(|issue| panic!("the schedule reads: {issue}"))
}

/// One finding: the pointer, the rule, its package and the end.
type Found = (String, String, String, String);

/// The findings of `rules`, every package's ends [`NOTHING`] and [`EMPTY`] unless `ends` names
/// them (a package absent from `ends` answers both; `None` stands for one whose declaration is
/// not read), and the packages asked, in the order asked.
fn found_with(
    rules: Vec<Value>,
    ends: &BTreeMap<String, Option<Vec<String>>>,
) -> (Vec<Found>, Vec<String>) {
    let schedule = read(rules);
    let mut asked = Vec::new();
    let found = standard_pack_ends_not_stopped(&schedule, |package_id| {
        asked.push(package_id.to_owned());
        Ok::<_, Infallible>(
            ends.get(package_id)
                .cloned()
                .unwrap_or_else(|| Some(vec![NOTHING.to_owned(), EMPTY.to_owned()])),
        )
    })
    .unwrap_or_else(|never| match never {})
    .iter()
    .map(|end: &StandardPackEndNotStopped| {
        (
            end.file_pointer(),
            end.task_id.clone(),
            end.package_id.clone(),
            end.outcome_key.clone(),
        )
    })
    .collect();
    (found, asked)
}

fn found(rules: Vec<Value>) -> Vec<Found> {
    found_with(rules, &BTreeMap::new()).0
}

fn finding(index: usize, rule: &str, key: &str) -> Found {
    (
        format!("/rules/{index}/feedback_stop"),
        rule.to_owned(),
        package_of(rule),
        key.to_owned(),
    )
}

// A rule due in an event's window that stops only on its own `done` is told of both ends on which
// a run did nothing, in the order its package gives them, at its `feedback_stop`; a rule whose stop
// names one of them, even under `not`, is told of the other alone; a held rule is judged alike.
// Each judged rule's package is asked once.
#[test]
fn ens_p1_an_unbounded_rule_is_told_of_each_end_it_does_not_stop_on() {
    let document = json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [
            rule(RULE, window(), outcome(RULE, DONE)),
            rule(OTHER, window(), any(vec![outcome(OTHER, DONE), not(outcome(OTHER, NOTHING))])),
        ],
        "held": [{"package_id": package_of(OTHER), "reason": "Fixture: held."}]
    });
    let schedule =
        parse_standard_pack_schedule(&serde_json::to_vec(&document).expect("schedule bytes"))
            .unwrap_or_else(|issue| panic!("the schedule reads: {issue}"));
    let mut asked = Vec::new();
    let named = standard_pack_ends_not_stopped(&schedule, |package_id| {
        asked.push(package_id.to_owned());
        Ok::<_, Infallible>(Some(vec![NOTHING.to_owned(), EMPTY.to_owned()]))
    })
    .unwrap_or_else(|never| match never {})
    .iter()
    .map(|end| {
        (
            end.file_pointer(),
            end.task_id.clone(),
            end.package_id.clone(),
            end.outcome_key.clone(),
        )
    })
    .collect::<Vec<_>>();
    assert_eq!(
        named,
        [
            finding(0, RULE, NOTHING),
            finding(0, RULE, EMPTY),
            finding(1, OTHER, EMPTY),
        ]
    );
    assert_eq!(asked, [package_of(RULE), package_of(OTHER)]);
}

// Nothing is found of a package that gives no such end (one without `scheduling_outcome`, or whose
// ends are all ends where the work was done, busy, served by a remedy or uncertain), nor of one
// whose declaration is not read.
#[test]
fn ens_p2_a_package_without_such_an_end_or_unread_gives_nothing() {
    let ends = BTreeMap::from([
        (package_of(RULE), Some(Vec::new())),
        (package_of(OTHER), None),
    ]);
    let (named, asked) = found_with(
        vec![
            rule(RULE, window(), outcome(RULE, DONE)),
            rule(OTHER, window(), outcome(OTHER, DONE)),
        ],
        &ends,
    );
    assert!(named.is_empty(), "{named:?}");
    assert_eq!(asked, [package_of(RULE), package_of(OTHER)]);
}

// A trigger that waits for something of its own bounds the rule, through `all`: a clock, an edge
// (`since_own_run: true`), a time a fact holds, a reading (`resource.` or `inventory.`, a probe
// included, a record's deadline) or a pool's projection. No package is asked for such a rule. A
// level dependency and a fact of another family do not: those rules are told.
#[test]
fn ens_p3_a_clock_an_edge_or_a_reading_in_the_trigger_bounds_the_rule() {
    let bounded = [
        clock(),
        all(vec![window(), clock()]),
        completed(OTHER, Some(true)),
        json!({"kind": "fact_time_reached", "fact_key": "session.next_reset", "offset_ms": 0,
               "max_age_ms": null}),
        all(vec![window(), fact("resource.points")]),
        json!({"kind": "fact", "fact_key": "inventory.boxes", "comparison": "greater_than",
               "value": {"type": "integer", "value": 0}, "max_age_ms": null,
               "on_unknown": "probe"}),
        json!({"kind": "record_deadline", "fact_key": "inventory.boxes",
               "timestamp_field": "expires_at", "within_ms": 3600000, "max_age_ms": null}),
        json!({"kind": "resource_projection", "pool_id": "fixture.pool",
               "comparison": "greater_than_or_equal", "value": 10}),
    ];
    for trigger in bounded {
        let (named, asked) = found_with(
            vec![
                rule(RULE, trigger.clone(), outcome(RULE, DONE)),
                rule(OTHER, clock(), outcome(OTHER, DONE)),
            ],
            &BTreeMap::new(),
        );
        assert!(named.is_empty(), "{trigger}: {named:?}");
        assert!(asked.is_empty(), "{trigger}: {asked:?}");
    }
    let unbounded = [completed(OTHER, None), fact("session.flag")];
    for trigger in unbounded {
        assert_eq!(
            found(vec![
                rule(RULE, trigger.clone(), outcome(RULE, DONE)),
                rule(OTHER, clock(), outcome(OTHER, DONE)),
            ]),
            [finding(0, RULE, NOTHING), finding(0, RULE, EMPTY)],
            "{trigger}"
        );
    }
}

// A rule that declares a reserve is bounded by it; one that declares an empty list is not.
#[test]
fn ens_p4_a_reserve_bounds_the_rule() {
    let mut reserved = rule(RULE, window(), outcome(RULE, DONE));
    reserved["reserves"] = json!([{"pool_id": "fixture.pool", "at_least": 10}]);
    assert!(found(vec![reserved]).is_empty());

    let mut empty = rule(RULE, window(), outcome(RULE, DONE));
    empty["reserves"] = json!([]);
    assert_eq!(
        found(vec![empty]),
        [finding(0, RULE, NOTHING), finding(0, RULE, EMPTY)]
    );
}

// A rule whose `loop_budget` writes `daily_limit` is bounded by its count; a budget of a runtime
// alone is no count.
#[test]
fn ens_p5_a_daily_limit_bounds_the_rule() {
    let mut limited = rule(RULE, window(), outcome(RULE, DONE));
    limited["loop_budget"] = json!({"daily_limit": 3});
    assert!(found(vec![limited]).is_empty());

    let mut runtime = rule(RULE, window(), outcome(RULE, DONE));
    runtime["loop_budget"] = json!({"max_runtime_ms": 300000});
    assert_eq!(
        found(vec![runtime]),
        [finding(0, RULE, NOTHING), finding(0, RULE, EMPTY)]
    );
}

// A rule whose `loop_budget` writes `window_iteration_limit` is bounded by its count.
#[test]
fn ens_p6_a_window_iteration_limit_bounds_the_rule() {
    let mut limited = rule(RULE, window(), outcome(RULE, DONE));
    limited["loop_budget"] = json!({"window_iteration_limit": 2});
    assert!(found(vec![limited]).is_empty());
}

// A stop that reads a reading or a pool, under `not` too, is driven by the state: the rule is not
// judged. A stop on the rule's own success (`dependency_completed` on itself taking `succeeded`, at
// the root or through `any`) stops it after every end: nothing is found either.
#[test]
fn ens_p7_a_stop_on_a_reading_or_on_the_rules_own_success_ends_the_judgement() {
    let stops = [
        any(vec![outcome(RULE, DONE), not(fact("resource.points"))]),
        json!({"kind": "resource_projection", "pool_id": "fixture.pool",
               "comparison": "less_than", "value": 1}),
        completed(RULE, None),
        any(vec![outcome(RULE, DONE), completed(RULE, None)]),
    ];
    for stop in stops {
        let named = found(vec![rule(RULE, window(), stop.clone())]);
        assert!(named.is_empty(), "{stop}: {named:?}");
    }
    // A stop on a fact of another family, or on another rule's success, is not.
    for stop in [fact("session.flag"), completed(OTHER, None)] {
        assert_eq!(
            found(vec![
                rule(RULE, window(), stop.clone()),
                rule(OTHER, clock(), outcome(OTHER, DONE)),
            ]),
            [finding(0, RULE, NOTHING), finding(0, RULE, EMPTY)],
            "{stop}"
        );
    }
}

// An end the trigger names of the rule's own outcome is handled there: a rule due while its own
// run did not end on it is not told of it, the other end still is.
#[test]
fn ens_p8_an_end_named_in_the_trigger_is_handled() {
    assert_eq!(
        found(vec![rule(
            RULE,
            all(vec![window(), not(outcome(RULE, NOTHING))]),
            outcome(RULE, DONE),
        )]),
        [finding(0, RULE, EMPTY)]
    );
    assert!(
        found(vec![rule(
            RULE,
            all(vec![
                window(),
                not(outcome(RULE, NOTHING)),
                not(outcome(RULE, EMPTY))
            ]),
            outcome(RULE, DONE),
        )])
        .is_empty()
    );
}

// An `any` bounds the rule only when each of its members does: a clock beside an event's window is
// no bound, a clock beside a reading is.
#[test]
fn ens_p9_an_any_bounds_the_rule_only_when_each_member_does() {
    assert_eq!(
        found(vec![rule(
            RULE,
            any(vec![clock(), window()]),
            outcome(RULE, DONE)
        )]),
        [finding(0, RULE, NOTHING), finding(0, RULE, EMPTY)]
    );
    assert!(
        found(vec![rule(
            RULE,
            any(vec![clock(), fact("resource.points")]),
            outcome(RULE, DONE),
        )])
        .is_empty()
    );
}

// Nothing under a `not` bounds the rule: a trigger that is the negation of a clock is told.
#[test]
fn ens_p10_a_clock_under_not_is_no_bound() {
    assert_eq!(
        found(vec![rule(RULE, not(clock()), outcome(RULE, DONE))]),
        [finding(0, RULE, NOTHING), finding(0, RULE, EMPTY)]
    );
}
