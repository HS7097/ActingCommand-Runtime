// SPDX-License-Identifier: AGPL-3.0-only

// #503 SPC-1 (0.12.106; register §1.567; contracts/standard-pack-schedule.md, "Outcome keys a rule
// names"): the one collector of the outcome keys a catalogue names and the one comparison with
// what a rule's package declares, over a `schedule.json` as the standard pack's check, the
// installer's placement and the workbench's activation read it (the dispatch runs the same two
// over the compiled catalogue). Neutral fixtures only; no clock, no file, no Runtime.
//
// - `spc1_p1_every_member_that_names_an_outcome_key_is_collected_in_file_order`: a rule's
//   `trigger` (through `all`) and `feedback_stop` (through `not`), a held rule's and another open
//   rule's `feedback_stop`, a pool's `observation` and an activity profile's second goal's
//   `metric` are the six references, each with its member, its pointer, its task and its key;
// - `spc1_p2_each_member_naming_an_undeclared_key_is_named_with_its_rule_and_package`: against
//   packages that declare `completed` alone, every reference to another key is undeclared, rule by
//   rule, each named by its pointer, its rule, its package and its key;
// - `spc1_p3_a_held_rule_and_an_open_rule_with_the_same_mismatch_are_named_alike`: the held rule
//   and the open rule that name the same undeclared key of their own outcome are both found, by
//   the same member, pointer form and key;
// - `spc1_p4_declared_keys_and_unread_packages_name_nothing_and_each_package_is_read_once`: a
//   schedule whose every key is declared names nothing; a package whose declaration is not read
//   leaves its rules unjudged; two rules of one package ask for its declaration once, a rule whose
//   outcome nothing names asks for none.

use crate::{
    OutcomeKeyMember, StandardPackUndeclaredOutcome, standard_pack_outcome_key_references,
    standard_pack_undeclared_outcomes,
};
use actingcommand_contract::{StandardPackSchedule, parse_standard_pack_schedule};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

const OPEN: &str = "fixture.open";
const HELD: &str = "fixture.held";
const OTHER: &str = "fixture.other";
const DECLARED: &str = "completed";
const GONE: &str = "gone";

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

/// The file of every member: OPEN's trigger names `completed` through `all`, its stop `gone`
/// through `not`; HELD (held) and OTHER (open) each stop on `gone` of their own outcome; a pool
/// observes OPEN's `pooled`; a profile's second goal measures OPEN's `measured`.
fn schedule() -> StandardPackSchedule {
    let document = json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [
            rule(
                OPEN,
                json!({"kind": "all", "predicates": [clock(), outcome(OPEN, DECLARED)]}),
                json!({"kind": "not", "predicate": outcome(OPEN, GONE)}),
            ),
            rule(HELD, clock(), outcome(HELD, GONE)),
            rule(OTHER, clock(), outcome(OTHER, GONE)),
        ],
        "pools": [{
            "id": "pool.observed",
            "observation": {"kind": "outcome", "task_id": OPEN, "outcome_key": "pooled"}
        }],
        "activity": [{
            "id": "profile.measured",
            "goals": [
                {"id": "goal.fact", "metric": {"kind": "fact", "fact_key": "resource.fixture"}},
                {"id": "goal.outcome",
                 "metric": {"kind": "outcome", "task_id": OPEN, "outcome_key": "measured"}}
            ]
        }],
        "held": [{"package_id": package_of(HELD), "reason": "Fixture: held."}]
    });
    parse_standard_pack_schedule(&serde_json::to_vec(&document).expect("schedule bytes"))
        .unwrap_or_else(|issue| panic!("the schedule reads: {issue}"))
}

/// Every package of the fixture declaring `completed` alone.
fn declaring_completed() -> BTreeMap<String, BTreeSet<String>> {
    [OPEN, HELD, OTHER]
        .into_iter()
        .map(|rule| (package_of(rule), BTreeSet::from([DECLARED.to_owned()])))
        .collect()
}

/// The undeclared outcomes of `schedule` against `declared`, as (pointer, rule, package, key).
fn undeclared(
    schedule: &StandardPackSchedule,
    declared: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<(String, String, String, String)> {
    standard_pack_undeclared_outcomes(schedule, |package_id| {
        Ok::<_, Infallible>(declared.get(package_id).cloned())
    })
    .unwrap_or_else(|never| match never {})
    .iter()
    .map(|found: &StandardPackUndeclaredOutcome| {
        (
            found.reference.file_pointer(),
            found.reference.task_id.clone(),
            found.package_id.clone(),
            found.reference.outcome_key.clone(),
        )
    })
    .collect()
}

fn owned(parts: (&str, &str, String, &str)) -> (String, String, String, String) {
    (
        parts.0.to_owned(),
        parts.1.to_owned(),
        parts.2,
        parts.3.to_owned(),
    )
}

#[test]
fn spc1_p1_every_member_that_names_an_outcome_key_is_collected_in_file_order() {
    let references = standard_pack_outcome_key_references(&schedule());
    let collected = references
        .iter()
        .map(|reference| {
            (
                reference.member,
                reference.holder_id.as_str(),
                reference.file_pointer(),
                reference.task_id.as_str(),
                reference.outcome_key.as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        collected,
        vec![
            (
                OutcomeKeyMember::Trigger,
                OPEN,
                "/rules/0/trigger/predicates/1/outcome_key".to_owned(),
                OPEN,
                DECLARED
            ),
            (
                OutcomeKeyMember::FeedbackStop,
                OPEN,
                "/rules/0/feedback_stop/predicate/outcome_key".to_owned(),
                OPEN,
                GONE
            ),
            (
                OutcomeKeyMember::FeedbackStop,
                HELD,
                "/rules/1/feedback_stop/outcome_key".to_owned(),
                HELD,
                GONE
            ),
            (
                OutcomeKeyMember::FeedbackStop,
                OTHER,
                "/rules/2/feedback_stop/outcome_key".to_owned(),
                OTHER,
                GONE
            ),
            (
                OutcomeKeyMember::Observation,
                "pool.observed",
                "/pools/0/observation/outcome_key".to_owned(),
                OPEN,
                "pooled"
            ),
            (
                OutcomeKeyMember::GoalMetric,
                "profile.measured",
                "/activity/0/goals/1/metric/outcome_key".to_owned(),
                OPEN,
                "measured"
            ),
        ]
    );
}

#[test]
fn spc1_p2_each_member_naming_an_undeclared_key_is_named_with_its_rule_and_package() {
    assert_eq!(
        undeclared(&schedule(), &declaring_completed()),
        vec![
            owned((
                "/rules/0/feedback_stop/predicate/outcome_key",
                OPEN,
                package_of(OPEN),
                GONE
            )),
            owned((
                "/pools/0/observation/outcome_key",
                OPEN,
                package_of(OPEN),
                "pooled"
            )),
            owned((
                "/activity/0/goals/1/metric/outcome_key",
                OPEN,
                package_of(OPEN),
                "measured"
            )),
            owned((
                "/rules/1/feedback_stop/outcome_key",
                HELD,
                package_of(HELD),
                GONE
            )),
            owned((
                "/rules/2/feedback_stop/outcome_key",
                OTHER,
                package_of(OTHER),
                GONE
            )),
        ]
    );
}

#[test]
fn spc1_p3_a_held_rule_and_an_open_rule_with_the_same_mismatch_are_named_alike() {
    let schedule = schedule();
    assert!(schedule.holds(&package_of(HELD)), "HELD's package is held");
    assert!(
        !schedule.holds(&package_of(OTHER)),
        "OTHER's package is not"
    );
    let found = standard_pack_undeclared_outcomes(&schedule, |package_id| {
        Ok::<_, Infallible>(declaring_completed().get(package_id).cloned())
    })
    .unwrap_or_else(|never| match never {});
    let of = |rule: &str| {
        found
            .iter()
            .find(|found| found.reference.task_id == rule)
            .unwrap_or_else(|| panic!("{rule} is found: {found:#?}"))
    };
    let (held, open) = (of(HELD), of(OTHER));
    assert_eq!(held.reference.member, open.reference.member);
    assert_eq!(held.reference.member, OutcomeKeyMember::FeedbackStop);
    assert_eq!(held.reference.pointer, open.reference.pointer);
    assert_eq!(held.reference.outcome_key, open.reference.outcome_key);
    assert_eq!(
        (held.package_id.as_str(), open.package_id.as_str()),
        (package_of(HELD).as_str(), package_of(OTHER).as_str())
    );
}

#[test]
fn spc1_p4_declared_keys_and_unread_packages_name_nothing_and_each_package_is_read_once() {
    let schedule = schedule();
    let every_key = [OPEN, HELD, OTHER]
        .into_iter()
        .map(|rule| {
            (
                package_of(rule),
                [DECLARED, GONE, "pooled", "measured"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<BTreeSet<_>>(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert!(undeclared(&schedule, &every_key).is_empty());

    // OPEN's package not read: only HELD's and OTHER's rules are judged.
    let mut unread = declaring_completed();
    unread.remove(&package_of(OPEN));
    assert_eq!(
        undeclared(&schedule, &unread)
            .into_iter()
            .map(|(_, rule, _, _)| rule)
            .collect::<Vec<_>>(),
        vec![HELD.to_owned(), OTHER.to_owned()]
    );

    // Two rules of one package, and a third whose outcome nothing names: the package of the
    // first two is asked for once, the third's never.
    let document = json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [
            {"id": "fixture.first", "package_id": "fixture.shared",
             "trigger": clock(), "feedback_stop": outcome("fixture.first", GONE)},
            {"id": "fixture.second", "package_id": "fixture.shared",
             "trigger": clock(), "feedback_stop": outcome("fixture.second", DECLARED)},
            {"id": "fixture.silent", "package_id": "fixture.silent",
             "trigger": clock(), "feedback_stop": clock()}
        ]
    });
    let shared = parse_standard_pack_schedule(&serde_json::to_vec(&document).expect("bytes"))
        .unwrap_or_else(|issue| panic!("the schedule reads: {issue}"));
    let mut asked = Vec::new();
    let found = standard_pack_undeclared_outcomes(&shared, |package_id| {
        asked.push(package_id.to_owned());
        Ok::<_, Infallible>(Some(BTreeSet::from([DECLARED.to_owned()])))
    })
    .unwrap_or_else(|never| match never {});
    assert_eq!(asked, vec!["fixture.shared".to_owned()]);
    assert_eq!(
        found
            .iter()
            .map(|found| (found.reference.task_id.as_str(), found.package_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("fixture.first", "fixture.shared")]
    );
}
