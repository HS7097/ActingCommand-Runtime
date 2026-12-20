// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B2 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
// `contracts/resource-readings.md`, "Bookings", "Declaration"): the one rule of a task's
// `resource_bookings`, which the declaration gate and admission share. Every refusal names its
// member, and a rule of the bookings together its word: the gate reports the pointer and the
// reason, admission the detail `<id>:<member>` or `<id>:<rule>`. The task, its operations, outcomes
// and keys are made up.

use super::*;
use crate::ResourceDeclarationReason as Reason;
use serde_json::{Value, json};
use std::collections::BTreeSet;

// The task's outcomes: `done` and `claimed` end normally, `waiting` is busy.
fn scheduling() -> SchedulingOutcomeDeclaration {
    serde_json::from_value(json!({"mappings": [
        {"outcome_key": "done", "effect": "no_designated_effect", "terminal_pages": ["end"]},
        {"outcome_key": "claimed", "effect": "no_designated_effect",
         "terminal_pages": ["claimed"]},
        {"outcome_key": "waiting", "effect": "no_designated_effect",
         "terminal_pages": ["waiting"], "busy": true}
    ]}))
    .expect("scheduling outcome")
}

// The task's operations: `confirm` and `claim` count, `wait_here` and `list_rows` do not.
const OPERATIONS: [(&str, bool); 4] = [
    ("confirm", true),
    ("claim", true),
    ("wait_here", false),
    ("list_rows", false),
];

fn spent() -> Value {
    json!({"id": "spent", "fact_key": "resource.neutral_a", "direction": "consume",
           "amount": 30, "per": {"operation_id": "confirm"}, "on_outcomes": ["done"],
           "max_runs": 8})
}

fn claimed() -> Value {
    json!({"id": "claimed_b", "fact_key": "inventory.neutral_b", "direction": "gain",
           "amount": 5, "per": "run", "on_outcomes": ["claimed", "done"], "max_runs": 4})
}

fn declared(values: &[Value]) -> Vec<ResourceBookingDeclaration> {
    values
        .iter()
        .map(|value| serde_json::from_value(value.clone()).expect("booking declaration"))
        .collect()
}

// The mark `count_mark` and the adjustment `adjusted` take their ids; the mark `ends_at` writes the
// completion time `resource.neutral_ends`; the operation `claim` adjusts `resource.neutral_c`.
fn check(values: &[Value], schema: &str) -> Result<(), ResourceBookingRefusal> {
    let bookings = declared(values);
    let taken = BTreeSet::from(["count_mark".to_owned(), "adjusted".to_owned()]);
    let completion = BTreeSet::from(["resource.neutral_ends".to_owned()]);
    let adjusted = BTreeSet::from([("claim".to_owned(), "resource.neutral_c".to_owned())]);
    let scheduling = scheduling();
    validate_resource_bookings(
        &bookings,
        ResourceBookingTask {
            schema_version: schema,
            scheduling: Some(&scheduling),
            operations: &OPERATIONS,
            taken_ids: &taken,
            completion_keys: &completion,
            adjusted: &adjusted,
        },
    )
}

// The pointer, the reason and the detail of a refusal.
fn refused(refusal: ResourceBookingRefusal) -> (String, Reason, String) {
    (refusal.pointer(), refusal.reason, refusal.detail())
}

fn with(base: Value, member: &str, value: Value) -> Value {
    let mut entry = base;
    entry[member] = value;
    entry
}

// Two valid bookings pass, round-trip through their JSON and say what they count; each rule of the
// design's table and of the task refuses at its member with its reason, and admission's detail
// names the entry and the member or the rule.
#[test]
fn book_b2_c1_each_rule_of_a_task_s_bookings_refuses_at_its_member() {
    assert_eq!(check(&[spent(), claimed()], "0.9"), Ok(()));
    for value in [spent(), claimed()] {
        let booking: ResourceBookingDeclaration =
            serde_json::from_value(value.clone()).expect("booking");
        assert_eq!(serde_json::to_value(&booking).expect("encode"), value);
    }
    let [spent_booking, claimed_booking] = declared(&[spent(), claimed()])
        .try_into()
        .expect("two bookings");
    assert_eq!(spent_booking.operation_id(), Some("confirm"));
    assert_eq!(claimed_booking.operation_id(), None);
    assert!(claimed_booking.books_on("done") && !claimed_booking.books_on("waiting"));

    let task = |member: &str, reason: Reason| (format!("/{member}"), reason, member.to_owned());
    assert_eq!(
        check(&[spent()], "0.8").map_err(refused),
        Err(task("resource_bookings", Reason::UnconsumedField))
    );
    assert_eq!(
        check(&[], "0.9").map_err(refused),
        Err(task("resource_bookings", Reason::InvalidValue))
    );
    assert_eq!(
        check(
            &std::iter::repeat_n(spent(), MAX_RESOURCE_BOOKINGS + 1).collect::<Vec<_>>(),
            "0.9"
        )
        .map_err(refused),
        Err(task("resource_bookings", Reason::InvalidValue))
    );
    let bookings = declared(&[spent()]);
    let none = BTreeSet::new();
    let pairs = BTreeSet::new();
    assert_eq!(
        validate_resource_bookings(
            &bookings,
            ResourceBookingTask {
                schema_version: "0.9",
                scheduling: None,
                operations: &OPERATIONS,
                taken_ids: &none,
                completion_keys: &none,
                adjusted: &pairs,
            },
        )
        .map_err(refused),
        Err(task("scheduling_outcome", Reason::MissingField))
    );

    let entry = |member: &str, detail: &str| {
        (
            format!("/resource_bookings/0/{member}"),
            Reason::InvalidValue,
            detail.to_owned(),
        )
    };
    let cases = [
        (with(spent(), "id", json!("")), "id", ":id"),
        (
            with(spent(), "id", json!("count_mark")),
            "id",
            "count_mark:id",
        ),
        (with(spent(), "id", json!("adjusted")), "id", "adjusted:id"),
        (
            with(spent(), "fact_key", json!("session.neutral")),
            "fact_key",
            "spent:fact_key",
        ),
        (
            with(spent(), "fact_key", json!("inventory.list.neutral_rows")),
            "fact_key",
            "spent:fact_key",
        ),
        (
            with(spent(), "fact_key", json!("resource.neutral_ends")),
            "fact_key",
            "spent:fact_key",
        ),
        (with(spent(), "amount", json!(0)), "amount", "spent:amount"),
        (
            with(spent(), "amount", json!(MAX_RESOURCE_READING_VALUE + 1)),
            "amount",
            "spent:amount",
        ),
        (
            with(spent(), "per", json!({"operation_id": "missing"})),
            "per/operation_id",
            "spent:per/operation_id",
        ),
        (
            with(spent(), "per", json!({"operation_id": "wait_here"})),
            "per/operation_id",
            "spent:per/operation_id",
        ),
        (
            with(spent(), "per", json!({"operation_id": "list_rows"})),
            "per/operation_id",
            "spent:per/operation_id",
        ),
        (
            with(spent(), "on_outcomes", json!([])),
            "on_outcomes",
            "spent:on_outcomes",
        ),
        (
            with(
                spent(),
                "on_outcomes",
                json!([
                    "done", "claimed", "done", "claimed", "done", "claimed", "done", "claimed",
                    "done"
                ]),
            ),
            "on_outcomes",
            "spent:on_outcomes",
        ),
        (
            with(spent(), "on_outcomes", json!(["done", "unknown"])),
            "on_outcomes/1",
            "spent:on_outcomes/1",
        ),
        (
            with(spent(), "on_outcomes", json!(["waiting"])),
            "on_outcomes/0",
            "spent:on_outcomes/0",
        ),
        (
            with(spent(), "on_outcomes", json!(["done", "done"])),
            "on_outcomes/1",
            "spent:on_outcomes/1",
        ),
        (
            with(spent(), "max_runs", json!(0)),
            "max_runs",
            "spent:max_runs",
        ),
        (
            with(spent(), "max_runs", json!(MAX_RESOURCE_BOOKING_RUNS + 1)),
            "max_runs",
            "spent:max_runs",
        ),
    ];
    for (value, member, detail) in cases {
        assert_eq!(
            check(std::slice::from_ref(&value), "0.9").map_err(refused),
            Err(entry(member, detail)),
            "{value}"
        );
    }

    // The bookings together: a second id, a second booking of one key counted alike, a booking
    // counted on an operation that adjusts its key.
    let second = |member: &str, detail: &str| {
        (
            format!("/resource_bookings/1/{member}"),
            Reason::InvalidValue,
            detail.to_owned(),
        )
    };
    assert_eq!(
        check(&[spent(), with(claimed(), "id", json!("spent"))], "0.9").map_err(refused),
        Err(second("id", "spent:id"))
    );
    assert_eq!(
        check(
            &[
                spent(),
                with(with(spent(), "id", json!("again")), "amount", json!(1))
            ],
            "0.9"
        )
        .map_err(refused),
        Err(second("fact_key", "again:booking_key_duplicate"))
    );
    assert_eq!(
        check(&[claimed(), with(claimed(), "id", json!("twice"))], "0.9").map_err(refused),
        Err(second("fact_key", "twice:booking_key_duplicate"))
    );
    // One key counted once per run and once per confirmation is two counts, which add up.
    assert_eq!(
        check(
            &[
                spent(),
                with(with(spent(), "id", json!("fee")), "per", json!("run"))
            ],
            "0.9"
        ),
        Ok(())
    );
    let overlap = with(
        with(spent(), "fact_key", json!("resource.neutral_c")),
        "per",
        json!({"operation_id": "claim"}),
    );
    assert_eq!(
        check(&[overlap], "0.9").map_err(refused),
        Err(entry(
            "per/operation_id",
            "spent:booking_adjustment_overlap"
        ))
    );
    // The same key counted on another operation than the adjusting one is no overlap.
    assert_eq!(
        check(
            &[with(spent(), "fact_key", json!("resource.neutral_c"))],
            "0.9"
        ),
        Ok(())
    );
}

// The written forms of `per`: the word `run` and an object of `operation_id` alone; another word,
// another member or another type does not decode, and neither does an amount that is no integer.
#[test]
fn book_b2_c2_per_and_amount_decode_only_in_their_forms() {
    for per in [
        json!("each"),
        json!({"operation_id": "confirm", "times": 2}),
        json!({}),
        json!(3),
    ] {
        assert!(
            serde_json::from_value::<ResourceBookingDeclaration>(with(spent(), "per", per.clone()))
                .is_err(),
            "{per}"
        );
    }
    for amount in [
        json!(-1),
        json!(1.5),
        json!("30"),
        json!({"target_id": "count"}),
    ] {
        assert!(
            serde_json::from_value::<ResourceBookingDeclaration>(with(
                spent(),
                "amount",
                amount.clone()
            ))
            .is_err(),
            "{amount}"
        );
    }
    assert!(
        serde_json::from_value::<ResourceBookingDeclaration>(with(spent(), "rate", json!(2)))
            .is_err()
    );
}
