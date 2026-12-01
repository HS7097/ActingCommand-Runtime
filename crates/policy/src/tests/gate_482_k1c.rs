// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-C (0.12.112; contracts/standard-pack-schedule.md, "Outcome keys a rule names",
// "A stop on an uncertain end"): beside the comparison with the keys a rule's package declares, the
// policy crate's comparison of the stops with the keys it declares uncertain (a mapping with
// `"uncertain": true`), over a `schedule.json` as the standard pack's check, `package bundle
// --schedule`, `standard-pack adopt` and the installer's placement read it. Neutral fixtures only;
// no clock, no file, no Runtime.
//
// - `k1c_p1_each_stop_on_an_uncertain_key_is_found_under_any_not_and_a_hold`: an open rule's stop
//   through `any`, another open rule's stop on that rule's outcome and a held rule's stop through
//   `not` each name the key `card_unsure` every package declares uncertain: three findings, rule by
//   rule of the outcome named, each by its pointer, the rule, its package and the key;
// - `k1c_p2_a_trigger_a_pool_and_a_goal_may_name_the_uncertain_key`: the same key named by a
//   `trigger`, a pool's `observation` and a goal's `metric`, the stops naming `card_found`: nothing
//   is found, though the comparison of the references sees the trigger's;
// - `k1c_p3_without_uncertain_keys_nothing_is_found_and_only_a_stopped_rules_package_is_asked`:
//   packages that declare no uncertain key, or whose declaration is not read, give nothing; each
//   package of a rule whose outcome a stop names is asked once, any other never.

use crate::{
    OutcomeKeyMember, StandardPackUncertainStop, standard_pack_outcome_key_references,
    standard_pack_uncertain_stops, uncertain_stop_outcome_keys,
};
use actingcommand_contract::{StandardPackSchedule, parse_standard_pack_schedule};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

const OPEN: &str = "fixture.open";
const HELD: &str = "fixture.held";
const OTHER: &str = "fixture.other";
const FOUND: &str = "card_found";
const UNSURE: &str = "card_unsure";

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

/// A rule `id` of the package `<id>.package` with its trigger and stop; the reader of
/// `schedule.json` reads no other member, and the collector reads these two.
fn rule(id: &str, trigger: Value, feedback_stop: Value) -> Value {
    json!({
        "id": id,
        "package_id": package_of(id),
        "trigger": trigger,
        "feedback_stop": feedback_stop
    })
}

fn read(document: &Value) -> StandardPackSchedule {
    parse_standard_pack_schedule(&serde_json::to_vec(document).expect("schedule bytes"))
        .unwrap_or_else(|issue| panic!("the schedule reads: {issue}"))
}

/// OPEN stops on `card_found` or `card_unsure` of its own outcome (through `any`); HELD (held)
/// stops while its own outcome is not `card_unsure` (through `not`); OTHER stops on OPEN's
/// `card_unsure`.
fn stopping() -> StandardPackSchedule {
    read(&json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [
            rule(
                OPEN,
                clock(),
                json!({"kind": "any", "predicates": [outcome(OPEN, FOUND), outcome(OPEN, UNSURE)]}),
            ),
            rule(HELD, clock(), json!({"kind": "not", "predicate": outcome(HELD, UNSURE)})),
            rule(OTHER, clock(), outcome(OPEN, UNSURE)),
        ],
        "held": [{"package_id": package_of(HELD), "reason": "Fixture: held."}]
    }))
}

/// OPEN is due on its own `card_unsure` (through `any`) and stops on its own `card_found`; a pool
/// observes OPEN's `card_unsure`, and a profile's goal measures it.
fn reading() -> StandardPackSchedule {
    read(&json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [rule(
            OPEN,
            json!({"kind": "any", "predicates": [clock(), outcome(OPEN, UNSURE)]}),
            outcome(OPEN, FOUND),
        )],
        "pools": [{
            "id": "pool.observed",
            "observation": {"kind": "outcome", "task_id": OPEN, "outcome_key": UNSURE}
        }],
        "activity": [{
            "id": "profile.measured",
            "goals": [{"id": "goal.outcome",
                       "metric": {"kind": "outcome", "task_id": OPEN, "outcome_key": UNSURE}}]
        }]
    }))
}

/// One stop found: its pointer, the rule whose end it names, that rule's package and the key.
type Found = (String, String, String, String);

/// The stops on an uncertain end of `schedule` against `uncertain` (a package absent from it is
/// one whose declaration is not read), and the packages asked, in the order asked.
fn stops_of(
    schedule: &StandardPackSchedule,
    uncertain: &BTreeMap<String, BTreeSet<String>>,
) -> (Vec<Found>, Vec<String>) {
    let mut asked = Vec::new();
    let found = standard_pack_uncertain_stops(schedule, |package_id| {
        asked.push(package_id.to_owned());
        Ok::<_, Infallible>(uncertain.get(package_id).cloned())
    })
    .unwrap_or_else(|never| match never {})
    .iter()
    .map(|stop: &StandardPackUncertainStop| {
        (
            stop.reference.file_pointer(),
            stop.reference.task_id.clone(),
            stop.package_id.clone(),
            stop.reference.outcome_key.clone(),
        )
    })
    .collect();
    (found, asked)
}

/// Every package of the fixture declaring `card_unsure` uncertain.
fn declaring_unsure() -> BTreeMap<String, BTreeSet<String>> {
    [OPEN, HELD, OTHER]
        .into_iter()
        .map(|rule| (package_of(rule), BTreeSet::from([UNSURE.to_owned()])))
        .collect()
}

fn owned(pointer: &str, rule: &str, key: &str) -> Found {
    (
        pointer.to_owned(),
        rule.to_owned(),
        package_of(rule),
        key.to_owned(),
    )
}

#[test]
fn k1c_p1_each_stop_on_an_uncertain_key_is_found_under_any_not_and_a_hold() {
    let (found, asked) = stops_of(&stopping(), &declaring_unsure());
    assert_eq!(
        found,
        [
            owned(
                "/rules/0/feedback_stop/predicates/1/outcome_key",
                OPEN,
                UNSURE
            ),
            owned("/rules/2/feedback_stop/outcome_key", OPEN, UNSURE),
            owned("/rules/1/feedback_stop/predicate/outcome_key", HELD, UNSURE),
        ]
    );
    assert_eq!(asked, [package_of(OPEN), package_of(HELD)]);
}

#[test]
fn k1c_p2_a_trigger_a_pool_and_a_goal_may_name_the_uncertain_key() {
    let schedule = reading();
    let references = standard_pack_outcome_key_references(&schedule);
    let unsure = BTreeSet::from([UNSURE.to_owned()]);
    assert_eq!(
        references
            .iter()
            .filter(|reference| reference.outcome_key == UNSURE)
            .map(|reference| reference.member)
            .collect::<Vec<_>>(),
        [
            OutcomeKeyMember::Trigger,
            OutcomeKeyMember::Observation,
            OutcomeKeyMember::GoalMetric
        ],
        "the key is named three times"
    );
    assert!(uncertain_stop_outcome_keys(&references, OPEN, &unsure).is_empty());
    let (found, asked) = stops_of(&schedule, &declaring_unsure());
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(asked, [package_of(OPEN)], "its stop names its outcome");
}

#[test]
fn k1c_p3_without_uncertain_keys_nothing_is_found_and_only_a_stopped_rules_package_is_asked() {
    let none = [OPEN, HELD, OTHER]
        .into_iter()
        .map(|rule| (package_of(rule), BTreeSet::new()))
        .collect::<BTreeMap<_, _>>();
    let (found_none, asked) = stops_of(&stopping(), &none);
    assert!(found_none.is_empty(), "{found_none:?}");
    assert_eq!(asked, [package_of(OPEN), package_of(HELD)]);

    let (unread, asked) = stops_of(&stopping(), &BTreeMap::new());
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(asked, [package_of(OPEN), package_of(HELD)]);
}
