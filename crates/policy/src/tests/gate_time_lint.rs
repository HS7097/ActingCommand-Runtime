// SPDX-License-Identifier: AGPL-3.0-only

// TIME-LINT and PROFILE-LINT (contracts/standard-pack-schedule.md, "A time a rule's trigger fixes",
// "A server without an activity profile"; the owner's direction: the software is driven by goals,
// and a time is a trigger that is given, never written first; the coordinator's ruling of 12-20 on
// what is told): the policy crate's two functions over a `schedule.json` read by its reader.
// - `standard_pack_fixed_clocks`: a clock of a rule's trigger, held or not, is told at its
//   `schedule` when it is an `interval` (tl_p1) or an `at` (tl_p2), or a daily minute no reset event
//   of the file gives on the same clock source (tl_p3); a daily clock at the reset's minute on the
//   reset's clock source is not, nor is a weekly or monthly one at that minute or at a weekly
//   reset's weekday and minute (tl_p4); a clock under `not`, and a `feedback_stop`'s clock, are not
//   (tl_p5); a clock in an `any`, and in an `all` inside an `any`, is, each in the order of the
//   trigger and each rule by its index (tl_p6).
// - `standard_pack_servers_without_profile`: a server some rules belong to (held or not) for which
//   no profile is for every server or names it is told with its number of rules, in the order of
//   its first rule (pm_p1); a profile for every server, or one naming each server, tells nothing
//   (pm_p2); a server no rule belongs to, a rule of an unregistered package and a file without rules
//   tell nothing (pm_p3).
// Neutral fixtures only; no clock read, no file, no Runtime.

use crate::{
    StandardPackFixedClock, StandardPackServerWithoutProfile, standard_pack_fixed_clocks,
    standard_pack_servers_without_profile,
};
use actingcommand_contract::{
    StandardPackRegistry, StandardPackSchedule, parse_standard_pack_schedule,
};
use serde_json::{Value, json};

const GAME: &str = "neutral";
const RULE: &str = "fixture.rule";
const OTHER: &str = "fixture.other";
/// The game's refresh, minute of the day on [`server_clock`].
const REFRESH: u16 = 240;
const ALPHA: &str = "alpha";
const BETA: &str = "beta";

fn package_of(rule: &str) -> String {
    format!("{rule}.package")
}

/// The game's server clock, at the offset `utc_offset_minutes`.
fn server_clock_at(utc_offset_minutes: i16) -> Value {
    json!({
        "kind": "server",
        "timezone_id": "etc/utc",
        "utc_offset_minutes": utc_offset_minutes,
        "dst_offset_minutes": 0,
        "maintenance_drift_ms": 0
    })
}

fn server_clock() -> Value {
    server_clock_at(0)
}

fn clock(schedule: Value) -> Value {
    json!({"kind": "clock", "schedule": schedule})
}

fn interval() -> Value {
    clock(json!({
        "kind": "interval",
        "clock_source": {"kind": "local"},
        "every_ms": 3600000,
        "anchor_ms": 0
    }))
}

fn at() -> Value {
    clock(json!({"kind": "at", "clock_source": server_clock(), "at_ms": 4_102_444_800_000_u64}))
}

fn daily(source: Value, minutes: &[u16]) -> Value {
    clock(json!({"kind": "daily", "clock_source": source, "minutes_of_day": minutes}))
}

fn weekly(weekday: u8, minute: u16) -> Value {
    clock(json!({
        "kind": "weekly",
        "clock_source": server_clock(),
        "weekday": weekday,
        "minute_of_day": minute
    }))
}

fn monthly(day: u8, minute: u16) -> Value {
    clock(json!({
        "kind": "monthly",
        "clock_source": server_clock(),
        "day_of_month": day,
        "minute_of_day": minute
    }))
}

/// A reading of the rule's own package: one left.
fn reading() -> Value {
    json!({
        "kind": "fact",
        "fact_key": "resource.points",
        "comparison": "greater_than_or_equal",
        "value": {"type": "integer", "value": 1},
        "max_age_ms": null
    })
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

/// The rule `id` of the package `<id>.package` on `trigger`, stopping on its own end `done`.
fn rule(id: &str, trigger: Value) -> Value {
    json!({
        "id": id,
        "package_id": package_of(id),
        "trigger": trigger,
        "feedback_stop": {
            "kind": "outcome",
            "task_id": id,
            "outcome_key": "done",
            "comparison": "eq",
            "value": {"type": "boolean", "value": true}
        }
    })
}

/// A reset event at `schedule`, a clock's schedule.
fn reset(id: &str, schedule: Value) -> Value {
    json!({
        "id": id,
        "event_kind": "reset",
        "schedule": schedule,
        "duration_ms": 0,
        "invalidates_fact_prefixes": ["resource."],
        "validity": {"from_unix_ms": 0, "until_unix_ms": null}
    })
}

/// The game's daily reset at [`REFRESH`] on [`server_clock`].
fn daily_reset() -> Value {
    reset(
        "fixture.reset",
        json!({"kind": "daily", "clock_source": server_clock(), "minutes_of_day": [REFRESH]}),
    )
}

fn read(document: &Value) -> StandardPackSchedule {
    parse_standard_pack_schedule(&serde_json::to_vec(document).expect("schedule bytes"))
        .unwrap_or_else(|issue| panic!("the schedule reads: {issue}"))
}

/// The schedule of `rules` and the timeline `timeline`.
fn schedule_of(rules: Vec<Value>, timeline: Vec<Value>) -> StandardPackSchedule {
    read(&json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": rules,
        "timeline": timeline
    }))
}

/// One finding: the rule's index, the rule and the pointer of the clock's `schedule`.
type Found = (usize, String, String);

fn found(schedule: &StandardPackSchedule) -> Vec<Found> {
    standard_pack_fixed_clocks(schedule)
        .into_iter()
        .map(|fixed: StandardPackFixedClock| (fixed.index, fixed.task_id, fixed.pointer))
        .collect()
}

fn told(index: usize, rule: &str, pointer: &str) -> Found {
    (index, rule.to_owned(), pointer.to_owned())
}

/// The findings of the one rule [`RULE`] on `trigger` beside the game's daily reset.
fn found_of(trigger: Value) -> Vec<Found> {
    found(&schedule_of(vec![rule(RULE, trigger)], vec![daily_reset()]))
}

// An `interval` is told at its `schedule`, the game's daily reset notwithstanding; a held rule is
// judged alike.
#[test]
fn tl_p1_an_interval_clock_is_told() {
    assert_eq!(
        found_of(interval()),
        [told(0, RULE, "/rules/0/trigger/schedule")]
    );
    let held = read(&json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [rule(RULE, reading()), rule(OTHER, interval())],
        "timeline": [daily_reset()],
        "held": [{"package_id": package_of(OTHER), "reason": "Fixture: held."}]
    }));
    assert_eq!(found(&held), [told(1, OTHER, "/rules/1/trigger/schedule")]);
}

// An `at` is told, on the reset's own clock source too.
#[test]
fn tl_p2_an_at_clock_is_told() {
    assert_eq!(found_of(at()), [told(0, RULE, "/rules/0/trigger/schedule")]);
}

// A daily minute no reset gives is told: another minute; a second minute beside the reset's; the
// reset's minute on another clock source (the local clock, the server clock at another offset);
// any minute of a file without a reset event.
#[test]
fn tl_p3_a_daily_clock_off_the_reset_is_told() {
    for trigger in [
        daily(server_clock(), &[REFRESH + 60]),
        daily(server_clock(), &[REFRESH, REFRESH + 720]),
        daily(json!({"kind": "local"}), &[REFRESH]),
        daily(server_clock_at(540), &[REFRESH]),
    ] {
        assert_eq!(
            found_of(trigger.clone()),
            [told(0, RULE, "/rules/0/trigger/schedule")],
            "{trigger}"
        );
    }
    assert_eq!(
        found(&schedule_of(
            vec![rule(RULE, daily(server_clock(), &[REFRESH]))],
            Vec::new()
        )),
        [told(0, RULE, "/rules/0/trigger/schedule")]
    );
}

// A daily clock at the reset's minute on its clock source is "once each game day" and is not told;
// nor is a weekly or a monthly clock at that minute, nor a weekly clock off it at the weekday and
// minute of a weekly reset.
#[test]
fn tl_p4_a_daily_clock_at_the_reset_is_not_told() {
    for trigger in [
        daily(server_clock(), &[REFRESH]),
        weekly(1, REFRESH),
        monthly(1, REFRESH),
        all(vec![daily(server_clock(), &[REFRESH]), reading()]),
    ] {
        let named = found_of(trigger.clone());
        assert!(named.is_empty(), "{trigger}: {named:?}");
    }
    let schedule = schedule_of(
        vec![rule(RULE, weekly(1, REFRESH + 60))],
        vec![daily_reset(), weekly_reset_of(1)],
    );
    assert!(found(&schedule).is_empty());
    // The same weekly reset gives no other weekday.
    let schedule = schedule_of(
        vec![rule(RULE, weekly(2, REFRESH + 60))],
        vec![daily_reset(), weekly_reset_of(1)],
    );
    assert_eq!(
        found(&schedule),
        [told(0, RULE, "/rules/0/trigger/schedule")]
    );
}

/// A weekly reset on `weekday` at an hour after [`REFRESH`].
fn weekly_reset_of(weekday: u8) -> Value {
    reset(
        "fixture.weekly_reset",
        json!({
            "kind": "weekly",
            "clock_source": server_clock(),
            "weekday": weekday,
            "minute_of_day": REFRESH + 60
        }),
    )
}

// Nothing under a `not` is reached, at the root or inside an `all`; a `feedback_stop`'s clock is
// not judged.
#[test]
fn tl_p5_a_clock_under_not_or_in_the_stop_is_not_told() {
    for trigger in [
        not(interval()),
        all(vec![reading(), not(at())]),
        any(vec![reading(), not(all(vec![interval(), reading()]))]),
    ] {
        let named = found_of(trigger.clone());
        assert!(named.is_empty(), "{trigger}: {named:?}");
    }
    let mut stopped = rule(RULE, reading());
    stopped["feedback_stop"] = interval();
    assert!(found(&schedule_of(vec![stopped], vec![daily_reset()])).is_empty());
}

// A clock in an `any` is told, as one in an `all` inside an `any` is; each fixed clock of a trigger
// is told in the order of the trigger, and a clock at the reset beside them is not.
#[test]
fn tl_p6_a_clock_in_any_is_told() {
    assert_eq!(
        found_of(any(vec![interval(), reading()])),
        [told(0, RULE, "/rules/0/trigger/predicates/0/schedule")]
    );
    let schedule = schedule_of(
        vec![
            rule(RULE, reading()),
            rule(
                OTHER,
                any(vec![
                    daily(server_clock(), &[REFRESH]),
                    all(vec![reading(), at()]),
                    interval(),
                ]),
            ),
        ],
        vec![daily_reset()],
    );
    assert_eq!(
        found(&schedule),
        [
            told(
                1,
                OTHER,
                "/rules/1/trigger/predicates/1/predicates/1/schedule"
            ),
            told(1, OTHER, "/rules/1/trigger/predicates/2/schedule"),
        ]
    );
}

/// The registry of a bundle listing `packages`, each (package id, server).
fn registry(packages: &[(String, &str)]) -> StandardPackRegistry {
    let packs = packages
        .iter()
        .map(|(package_id, server)| {
            json!({
                "package_id": package_id,
                "server": server,
                "entry_task_id": "task",
                "path": format!("packs/{package_id}"),
                "file_count": 1,
                "byte_count": 64
            })
        })
        .collect::<Vec<_>>();
    let bundle = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.bundle.v4",
        "game": GAME,
        "packs": packs
    }))
    .expect("bundle bytes");
    StandardPackRegistry::from_bundle_bytes(&bundle, GAME)
        .unwrap_or_else(|issue| panic!("the registry reads: {issue}"))
}

/// An activity profile `id` for `server`, or for every server without one (catalog-a's profile
/// without its scope and goals).
fn profile(id: &str, server: Option<&str>) -> Value {
    let mut profile = json!({
        "id": id,
        "windows": [{
            "weekdays": [1, 2, 3, 4, 5, 6, 7],
            "utc_offset_minutes": 0,
            "start_minute_of_day": 480,
            "end_minute_of_day": 1320
        }],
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
    if let Some(server) = server {
        profile["server"] = json!(server);
    }
    profile
}

/// The rules [`RULE`] and `second` (packages on [`ALPHA`]) and [`OTHER`] (held, its package on
/// [`BETA`]), with `activity`; the registry lists the three packages and one on the server `gamma`
/// no rule runs.
fn servers_of(activity: Vec<Value>) -> Vec<(String, usize, String)> {
    const SECOND: &str = "fixture.second";
    let schedule = read(&json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [rule(RULE, reading()), rule(OTHER, reading()), rule(SECOND, reading())],
        "activity": activity,
        "held": [{"package_id": package_of(OTHER), "reason": "Fixture: held."}]
    }));
    let registry = registry(&[
        (package_of(RULE), ALPHA),
        (package_of(OTHER), BETA),
        (package_of(SECOND), ALPHA),
        ("fixture.idle.package".to_owned(), "gamma"),
    ]);
    standard_pack_servers_without_profile(&schedule, &registry)
        .into_iter()
        .map(|missing: StandardPackServerWithoutProfile| {
            let pointer = missing.file_pointer();
            (missing.server, missing.rules, pointer)
        })
        .collect()
}

// Without any profile each server of the rules is told with its number of rules, held ones
// counted, in the order of its first rule; with a profile for one server only, the other is.
#[test]
fn pm_p1_a_server_with_rules_and_no_profile_is_told() {
    assert_eq!(
        servers_of(Vec::new()),
        [
            (ALPHA.to_owned(), 2, "/activity".to_owned()),
            (BETA.to_owned(), 1, "/activity".to_owned()),
        ]
    );
    assert_eq!(
        servers_of(vec![profile("fixture.activity.alpha", Some(ALPHA))]),
        [(BETA.to_owned(), 1, "/activity".to_owned())]
    );
}

// A profile for every server (no `server`), or one naming each server, tells nothing.
#[test]
fn pm_p2_a_profile_for_the_server_tells_nothing() {
    assert!(servers_of(vec![profile("fixture.activity", None)]).is_empty());
    assert!(
        servers_of(vec![
            profile("fixture.activity.alpha", Some(ALPHA)),
            profile("fixture.activity.beta", Some(BETA)),
        ])
        .is_empty()
    );
}

// A file without rules tells nothing, whatever the registry holds and though it has no profile;
// a rule of a package the registry does not list is the composer's and is not counted.
#[test]
fn pm_p3_without_rules_nothing_is_told() {
    let registry = registry(&[(package_of(RULE), ALPHA)]);
    let empty = read(&json!({"schema_version": "actingcommand.schedule.v1"}));
    assert!(standard_pack_servers_without_profile(&empty, &registry).is_empty());
    let unregistered = read(&json!({
        "schema_version": "actingcommand.schedule.v1",
        "rules": [rule(OTHER, reading())]
    }));
    assert!(standard_pack_servers_without_profile(&unregistered, &registry).is_empty());
}
