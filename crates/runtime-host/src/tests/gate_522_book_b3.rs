// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B3 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20 on B3,
// rulings 20 to 27; `contracts/resource-readings.md`, "Reconciliation"): a real reading a run
// publishes, compared with the row in force on the record it replaced.
//
// - The plan (`crate::resource_booking`): a key no pool regenerates reads exactly its row's value
//   (a match writes nothing and leaves the row to B2; above and below each drift by how far, the
//   row ended `drift` on the reading so no row opens on it, and the next reading opens one); a run
//   that books and reads the key expects its changes confirmed by the reading's frame and books the
//   later ones on the row the reading opens; a row resting on an adjustment's write is compared with
//   its value; a regenerating key reads within a range walked forward change by change (the capacity
//   stops regeneration, the regeneration between the base and `as_of` widens only its upper bound),
//   and neither a key full before the run spends from it nor a gain past the capacity drifts; which
//   pools give a rule and which keys are not compared; a capacity read from its fact; which records
//   of a run's end are compared.
// - End to end, on a manual Runtime clock whose instants the fake device stamps its frames with
//   (each capture a millisecond on), the policy instance's catalog in force: a direct run that
//   reads and books the key matches, drifts above (one warning under the run, its values, the
//   reading published as it reads), opens nothing for a run that only books, opens again on its
//   next reading and drifts below; the rule of a regenerating pool read from the catalog in force;
//   a run that only reads is compared, a client's publication is not, and an instance with no row
//   in force reads its book once and no key; a rule that cannot be read compares nothing, one
//   warning `resource_book_unwritten`, and the run, its terminal and its reading are as they would
//   be; while books are not in use a reading reads no book at all.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock.

use super::gate_515_book_match::matches;
use super::gate_522_book_b2::{
    KEY_A, KEY_B, KEY_C, NOW_MS, SCHEDULED_GAME, SCHEDULED_SERVER, START_MS, base, book_of,
    event_text, in_force, key_a_catalog, plan, policy_package, policy_reading, run, spent, stopped,
    stored_book, succeeded, warnings_of, write_rows,
};
use super::*;
use crate::resource_booking::{
    BookChange, BookDrift, BookReading, BookRule, KeyRegeneration, KeyTrail, RunBooking, RunTrails,
    TrailNote, TrailRoot, drift_of, expected_changes, expected_range, fact_capacity,
    key_regeneration,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ResourceAdjustmentDirection, ResourceBook, ResourceBookEndReason, ResourceBookRow,
    ResourceBookState, ResourceBookWrite, RuntimePayload,
};
use actingcommand_policy::{EvaluationTime, PoolSpec};
use serde_json::{Value, json};
use std::num::NonZeroU64;
use std::sync::atomic::AtomicU64;

// Workflow #522 BOOK-B4b, the chain's head: what a run that only hands a key on to the steps after it
// leaves of its row, and how the next reading of this gate finds one that did more.
#[path = "gate_522_book_chain.rs"]
mod gate_522_book_chain;

const DRIFT: &str = "resource_book_drift";
const UNWRITTEN: &str = "resource_book_unwritten";
// When the readers of the plan's tests read their key. Workflow #522 BOOK-B4a-1: its gate
// (`gate_522_book_b4a`) takes the reader, the catalog and the bench of this one as they are.
pub(super) const READ_AT: u64 = NOW_MS - 10;

// A run that publishes one reading of `resource.neutral_a`, `value` at `READ_AT` as `event`, its
// first record of the key, replacing `replaced`, and books nothing (a recognition maintenance
// package's): compared by `rule`, not at all without one.
pub(super) fn reader(
    run_id: &str,
    replaced: &str,
    event: &str,
    value: i64,
    rule: Option<BookRule>,
) -> RunBooking {
    let mut reader = run(run_id, Some("done"), Vec::new(), &[]);
    reader.trails = BTreeMap::from([(
        KEY_A.to_owned(),
        KeyTrail {
            root: TrailRoot::Reading {
                value: Some(value),
                observed_at_unix_ms: READ_AT,
            },
            changes: Vec::new(),
            last_event: event.to_owned(),
        },
    )]);
    reader.readings = BTreeMap::from([(
        KEY_A.to_owned(),
        BookReading {
            replaced: replaced.to_owned(),
            event: event.to_owned(),
            value: Some(value),
            observed_at_unix_ms: READ_AT,
            superseded: false,
        },
    )]);
    reader.rules = rule
        .map(|rule| (KEY_A.to_owned(), rule))
        .into_iter()
        .collect();
    reader
}

// The drifts a planned write tells, by how far each lay outside.
fn drifts_by(written: &crate::resource_booking::BookWrite) -> Vec<i64> {
    written.drifts.iter().map(|drift| drift.by).collect()
}

// The coordinator's rulings of 12-20 on B3, rulings 20, 22, 24 and 25: a key no pool regenerates
// reads exactly its row's value. A match writes and tells nothing, and a row opens on the reading
// as B2 opens one; a reading above or below ends the row (`drift`, by the run) resting on the
// reading, its sums kept, and tells how far outside it lay with the row's runs and instants; a run
// that books the key opens nothing on that reading, and one on the next real reading.
#[test]
fn book_b3_p1_a_key_that_does_not_regenerate_reads_exactly_its_value() {
    let live = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        60,
        2,
        ("run-1", "run-2"),
        NOW_MS - 100,
    );
    let booking = run("run-4", Some("done"), vec![spent(8)], &[NOW_MS - 1]);
    let mut book = book_of(&[(KEY_A, live.clone())]);
    let equal = reader("run-3", "event-a", "event-r", 40, Some(BookRule::Exact));
    assert_eq!(
        plan(&mut book, &equal, &[(KEY_A, base("event-r", 40, READ_AT))]),
        None,
        "a match writes and tells nothing"
    );
    assert_eq!(book.row(KEY_A), Some(&live));
    plan(
        &mut book,
        &booking,
        &[(KEY_A, base("event-r", 40, READ_AT))],
    )
    .expect("the run books");
    assert_eq!(
        book.row(KEY_A),
        Some(&in_force(
            "event-r",
            40,
            READ_AT,
            0,
            30,
            1,
            ("run-4", "run-4"),
            NOW_MS
        )),
        "a row opens on the reading as before"
    );

    for (read, by) in [(43, 3), (31, -9)] {
        let mut book = book_of(&[(KEY_A, live.clone())]);
        let drifted = reader("run-3", "event-a", "event-r", read, Some(BookRule::Exact));
        let written = plan(
            &mut book,
            &drifted,
            &[(KEY_A, base("event-r", read, READ_AT))],
        )
        .expect("a drift");
        assert_eq!(
            written.write,
            Some(ResourceBookWrite::Stopped(ResourceBookEndReason::Drift)),
            "{read}"
        );
        assert_eq!(
            written.drifts,
            vec![BookDrift {
                fact_key: KEY_A.to_owned(),
                runs: 2,
                base_observed_at_unix_ms: START_MS + 10,
                as_of_unix_ms: NOW_MS - 100,
                first_run: Some("run-1".to_owned()),
                last_run: Some("run-2".to_owned()),
                by,
            }],
            "{read}"
        );
        let ended = stopped(
            &ResourceBookRow {
                base_event: "event-r".to_owned(),
                ..live.clone()
            },
            ResourceBookState::Ended,
            ResourceBookEndReason::Drift,
            Some("run-3"),
        );
        assert_eq!(book.row(KEY_A), Some(&ended), "{read}");
        assert_eq!(
            plan(
                &mut book,
                &booking,
                &[(KEY_A, base("event-r", read, READ_AT))]
            ),
            None,
            "{read}: no row opens on the drifted reading"
        );
        assert_eq!(book.row(KEY_A), Some(&ended), "{read}");
        plan(
            &mut book,
            &booking,
            &[(KEY_A, base("event-r2", 50, READ_AT + 1))],
        )
        .expect("the run books");
        assert_eq!(
            book.row(KEY_A),
            Some(&in_force(
                "event-r2",
                50,
                READ_AT + 1,
                0,
                30,
                1,
                ("run-4", "run-4"),
                NOW_MS
            )),
            "{read}: the next real reading opens a row"
        );
    }
}

// Ruling 21: a run that books the key and reads it expects the row's value with its own changes
// confirmed on or before the reading's frame (two losses of 30 of three); the one confirmed after
// it is booked on the row the reading opens. A reading that holds none of the run's changes, or
// all three, drifts.
#[test]
fn book_b3_p2_a_run_that_books_and_reads_the_key_expects_its_changes_before_the_frame() {
    let live = in_force(
        "event-a",
        160,
        START_MS + 10,
        0,
        30,
        1,
        ("run-1", "run-1"),
        NOW_MS - 100,
    );
    let own = |value: i64| {
        let mut own = run(
            "run-2",
            Some("done"),
            vec![spent(8)],
            &[NOW_MS - 30, NOW_MS - 20, NOW_MS - 10],
        );
        own.trails = BTreeMap::from([(
            KEY_A.to_owned(),
            KeyTrail {
                root: TrailRoot::Reading {
                    value: Some(value),
                    observed_at_unix_ms: NOW_MS - 20,
                },
                changes: Vec::new(),
                last_event: "event-own".to_owned(),
            },
        )]);
        own.readings = BTreeMap::from([(
            KEY_A.to_owned(),
            BookReading {
                replaced: "event-a".to_owned(),
                event: "event-own".to_owned(),
                value: Some(value),
                observed_at_unix_ms: NOW_MS - 20,
                superseded: false,
            },
        )]);
        own.rules = BTreeMap::from([(KEY_A.to_owned(), BookRule::Exact)]);
        own
    };
    let before = expected_changes(&own(70), &[&spent(8)], NOW_MS - 20).expect("counted");
    assert_eq!(
        before
            .iter()
            .map(|change| change.at_unix_ms)
            .collect::<Vec<_>>(),
        vec![NOW_MS - 30, NOW_MS - 20],
        "the confirmations on or before the frame"
    );
    assert_eq!(
        expected_range(&live, &before, BookRule::Exact, NOW_MS - 40, NOW_MS - 20),
        (70, 70)
    );
    let mut book = book_of(&[(KEY_A, live.clone())]);
    let written = plan(
        &mut book,
        &own(70),
        &[(KEY_A, base("event-own", 70, NOW_MS - 20))],
    )
    .expect("the run books");
    assert_eq!(written.write, Some(ResourceBookWrite::Booked));
    assert!(written.drifts.is_empty());
    assert_eq!(
        book.row(KEY_A),
        Some(&in_force(
            "event-own",
            70,
            NOW_MS - 20,
            0,
            30,
            1,
            ("run-2", "run-2"),
            NOW_MS
        ))
    );
    for (read, by) in [(130, 60), (40, -30)] {
        let mut book = book_of(&[(KEY_A, live.clone())]);
        let written = plan(
            &mut book,
            &own(read),
            &[(KEY_A, base("event-own", read, NOW_MS - 20))],
        )
        .expect("a drift");
        assert_eq!(drifts_by(&written), vec![by], "{read}");
        assert_eq!(
            book.row(KEY_A)
                .map(|row| (row.state, row.base_event.as_str(), row.value)),
            Some((ResourceBookState::Ended, "event-own", 130)),
            "{read}: nothing of the run is booked"
        );
    }
}

// Ruling 20: a row that rests on an adjustment's write (B2's rulings 1 and 5) is compared, at the
// next real reading that replaces that write, with its own value; a reading that replaced another
// record than the one the row rests on is not compared.
#[test]
fn book_b3_p3_a_row_resting_on_an_adjustment_s_write_is_compared_with_its_value() {
    let on_write = ResourceBookRow {
        base_event: "event-w".to_owned(),
        ..in_force(
            "event-a",
            100,
            START_MS + 10,
            20,
            45,
            2,
            ("run-1", "run-2"),
            NOW_MS - 100,
        )
    };
    let mut book = book_of(&[(KEY_A, on_write.clone())]);
    let matching = reader("run-3", "event-w", "event-r", 75, Some(BookRule::Exact));
    assert_eq!(
        plan(
            &mut book,
            &matching,
            &[(KEY_A, base("event-r", 75, READ_AT))]
        ),
        None
    );
    assert_eq!(book.row(KEY_A), Some(&on_write));
    let above = reader("run-3", "event-w", "event-r", 80, Some(BookRule::Exact));
    let written =
        plan(&mut book, &above, &[(KEY_A, base("event-r", 80, READ_AT))]).expect("a drift");
    assert_eq!(drifts_by(&written), vec![5]);

    let mut book = book_of(&[(KEY_A, on_write.clone())]);
    let elsewhere = reader("run-3", "event-w2", "event-r", 80, Some(BookRule::Exact));
    assert_eq!(
        plan(
            &mut book,
            &elsewhere,
            &[(KEY_A, base("event-r", 80, READ_AT))]
        ),
        None,
        "a reading of another record is not compared"
    );
    assert_eq!(book.row(KEY_A), Some(&on_write));
}

// The coordinator's rulings of 12-20 on B3, rulings 22 and 28: a key one rule of regeneration reads
// lies in a range walked forward from `as_of`. The lower bound regenerates the row's value by whole
// periods; the upper bound starts above it by the most that could have regenerated between the
// base and `as_of` and one period more, and regenerates each stretch by its periods rounded up.
// Regeneration stops at the capacity, and a value at or above it does not regenerate; the time
// between the base and `as_of` widens the upper bound alone. Through the plan: within the range
// nothing is told; one below the lower bound or above the upper bound each drifts by how far.
#[test]
fn book_b3_p4_a_regenerating_key_reads_within_a_range() {
    const PERIOD: u64 = 1_000;
    let rule = |capacity: u64| BookRule::Regenerating {
        amount: 2,
        per_ms: NonZeroU64::new(PERIOD).expect("a period"),
        capacity,
        capacity_since_unix_ms: 0,
    };
    // Two whole periods and a millisecond from `as_of` to the reading; three and a half from the
    // base to `as_of`, four at most of which regenerated.
    let as_of = READ_AT - 2 * PERIOD - 1;
    let row = |value: i64, base_observed_at: u64| {
        in_force(
            "event-a",
            value,
            base_observed_at,
            0,
            0,
            1,
            ("run-1", "run-1"),
            as_of,
        )
    };
    let based = as_of - 3_500;
    assert_eq!(
        expected_range(&row(50, based), &[], BookRule::Exact, as_of, READ_AT),
        (50, 50)
    );
    // 50 with two whole periods (4); 50 with the four periods before as_of (8), one more (2) and
    // the three periods rounded up after it (6).
    assert_eq!(
        expected_range(&row(50, based), &[], rule(100), as_of, READ_AT),
        (54, 66)
    );
    assert_eq!(
        expected_range(&row(50, as_of), &[], rule(100), as_of, READ_AT),
        (54, 58),
        "no time between the base and as_of: the same lower bound, a narrower upper one"
    );
    // The capacity: 95 regenerates to 99 at least and to 100 at most; 98 to 100 alone; 120, above
    // it, does not regenerate, and its upper bound keeps the period's margin above the capacity.
    for (value, range) in [(95, (99, 100)), (98, (100, 100)), (120, (120, 122))] {
        assert_eq!(
            expected_range(&row(value, as_of), &[], rule(100), as_of, READ_AT),
            range,
            "{value}"
        );
    }
    for (read, by) in [(54, None), (66, None), (53, Some(-1)), (67, Some(1))] {
        assert_eq!(drift_of(read, (54, 66)), by, "{read}");
        let mut book = book_of(&[(KEY_A, row(50, based))]);
        let written = plan(
            &mut book,
            &reader("run-2", "event-a", "event-r", read, Some(rule(100))),
            &[(KEY_A, base("event-r", read, READ_AT))],
        );
        assert_eq!(
            written.map(|written| drifts_by(&written)),
            by.map(|by| vec![by]),
            "{read}"
        );
    }
}

// A `ledger_fact` pool of `fact_key` in `scope` regenerating by `projection` up to `capacity`; with
// `ledger` false, a static snapshot pool.
fn pool(
    id: &str,
    scope: Value,
    projection: Value,
    capacity: u64,
    fact_key: &str,
    ledger: bool,
) -> PoolSpec {
    let mut pool = json!({
        "id": id,
        "scope": scope,
        "capacity": capacity,
        "projection": projection,
        "observation": {"kind": "fact", "fact_key": fact_key},
        "group_delay": {"minimum_delay_ms": 60000, "maximum_delay_ms": 300000}
    });
    if ledger {
        pool["value_source"] = json!({"kind": "ledger_fact", "minimum_confidence_milli": 900});
    }
    serde_json::from_value(pool).expect("a pool")
}

// The pool a rule of regeneration is read from, and the amount it regenerates; `None` for a key
// that does not regenerate or is not compared.
fn rule_of(regeneration: KeyRegeneration<'_>) -> Option<(String, u64)> {
    match regeneration {
        KeyRegeneration::By { pool, projection } => Some((pool.id.clone(), projection.amount)),
        KeyRegeneration::Never | KeyRegeneration::Unknown => None,
    }
}

// Ruling 22: how the pools of a catalog compare a key of one instance. No pool that regenerates
// reads it: exactly. Its regenerating pools all of exactly the instance's scope and of one rule:
// in that rule's range. Not compared: pools of different rules (amount, capacity) and a pool of a
// server's scope. Left out: another instance's pool, a static snapshot pool, a pool of another key.
// A key with no rule, and a reading of a run whose confirmation could not be counted, are not
// compared: the plan tells nothing and leaves the row to B2.
#[test]
fn book_b3_p5_which_pools_give_a_rule_and_which_keys_are_not_compared() {
    const ALIAS: &str = "neutral.instance";
    let instance = json!({"kind": "instance", "instance_id": ALIAS});
    let regenerating = json!({"amount": 1, "per_ms": 360_000});
    let one = pool(
        "pool.a",
        instance.clone(),
        regenerating.clone(),
        120,
        KEY_A,
        true,
    );
    assert_eq!(key_regeneration(&[], ALIAS, KEY_A), KeyRegeneration::Never);
    assert_eq!(
        key_regeneration(
            &[pool(
                "pool.a",
                instance.clone(),
                json!({"kind": "none"}),
                120,
                KEY_A,
                true
            )],
            ALIAS,
            KEY_A
        ),
        KeyRegeneration::Never,
        "a pool that does not regenerate"
    );
    assert_eq!(
        rule_of(key_regeneration(std::slice::from_ref(&one), ALIAS, KEY_A)),
        Some(("pool.a".to_owned(), 1))
    );
    let same = pool(
        "pool.b",
        instance.clone(),
        regenerating.clone(),
        120,
        KEY_A,
        true,
    );
    assert_eq!(
        rule_of(key_regeneration(&[one.clone(), same], ALIAS, KEY_A)),
        Some(("pool.a".to_owned(), 1)),
        "two pools of one rule"
    );
    for (case, other) in [
        (
            "another amount",
            pool(
                "pool.b",
                instance.clone(),
                json!({"amount": 2, "per_ms": 360_000}),
                120,
                KEY_A,
                true,
            ),
        ),
        (
            "another capacity",
            pool(
                "pool.b",
                instance.clone(),
                regenerating.clone(),
                100,
                KEY_A,
                true,
            ),
        ),
        (
            "a server's scope",
            pool(
                "pool.b",
                json!({"kind": "server", "server_id": "neutral.server"}),
                regenerating.clone(),
                120,
                KEY_A,
                true,
            ),
        ),
    ] {
        assert_eq!(
            key_regeneration(&[one.clone(), other], ALIAS, KEY_A),
            KeyRegeneration::Unknown,
            "{case}"
        );
    }
    for (case, other) in [
        (
            "another instance",
            pool(
                "pool.b",
                json!({"kind": "instance", "instance_id": "neutral.other"}),
                json!({"amount": 2, "per_ms": 1_000}),
                120,
                KEY_A,
                true,
            ),
        ),
        (
            "a static snapshot",
            pool(
                "pool.b",
                instance.clone(),
                json!({"amount": 2, "per_ms": 1_000}),
                120,
                KEY_A,
                false,
            ),
        ),
        (
            "another key",
            pool(
                "pool.b",
                instance.clone(),
                json!({"amount": 2, "per_ms": 1_000}),
                120,
                KEY_C,
                true,
            ),
        ),
    ] {
        assert_eq!(
            rule_of(key_regeneration(&[one.clone(), other], ALIAS, KEY_A)),
            Some(("pool.a".to_owned(), 1)),
            "{case}"
        );
    }

    let live = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        60,
        2,
        ("run-1", "run-2"),
        NOW_MS - 100,
    );
    let mut book = book_of(&[(KEY_A, live.clone())]);
    assert_eq!(
        plan(
            &mut book,
            &reader("run-3", "event-a", "event-r", 999, None),
            &[(KEY_A, base("event-r", 999, READ_AT))]
        ),
        None,
        "a key with no rule"
    );
    assert_eq!(book.row(KEY_A), Some(&live));
    let mut uncounted = reader("run-3", "event-a", "event-r", 999, Some(BookRule::Exact));
    uncounted.bookings = vec![spent(8)];
    uncounted.uncounted = true;
    assert_eq!(expected_changes(&uncounted, &[&spent(8)], READ_AT), None);
    let written = plan(
        &mut book,
        &uncounted,
        &[(KEY_A, base("event-r", 999, READ_AT))],
    )
    .expect("B2 stops the row of an uncounted run");
    assert!(
        written.drifts.is_empty(),
        "an uncounted run is not compared"
    );
}

// Ruling 20, at the run's end: only a reading that is the run's first record of a key whose row is
// in force is compared. A reading after the run's own write of the key (an adjustment's), and a
// key with no row in force, are not; a key read twice is compared on its first reading, which the
// second supersedes. A drifted reading the run read again after is told, and the run books on the
// later reading as B2 does.
#[test]
fn book_b3_p6_a_run_s_first_reading_of_a_key_in_force_is_the_one_compared() {
    let reading = |fact_key: &str, value: i64, at: u64| TrailNote::Reading {
        fact_key: fact_key.to_owned(),
        value: Some(value),
        observed_at_unix_ms: at,
    };
    let mut trails = RunTrails {
        in_force: BTreeMap::from([
            (KEY_A.to_owned(), "event-a".to_owned()),
            (KEY_C.to_owned(), "event-c".to_owned()),
        ]),
        ..RunTrails::default()
    };
    TrailNote::Adjustment {
        fact_key: KEY_C.to_owned(),
        pre_run: Some("event-c".to_owned()),
        change: BookChange {
            at_unix_ms: NOW_MS - 30,
            direction: ResourceAdjustmentDirection::Gain,
            amount: 20,
        },
    }
    .note(&mut trails, "event-wc".to_owned());
    reading(KEY_C, 60, NOW_MS - 20).note(&mut trails, "event-rc".to_owned());
    reading(KEY_B, 7, NOW_MS - 20).note(&mut trails, "event-rb".to_owned());
    reading(KEY_A, 45, NOW_MS - 20).note(&mut trails, "event-r1".to_owned());
    assert_eq!(
        trails.readings.get(KEY_A),
        Some(&BookReading {
            replaced: "event-a".to_owned(),
            event: "event-r1".to_owned(),
            value: Some(45),
            observed_at_unix_ms: NOW_MS - 20,
            superseded: false,
        })
    );
    reading(KEY_A, 41, NOW_MS - 10).note(&mut trails, "event-r2".to_owned());
    assert_eq!(trails.readings.keys().collect::<Vec<_>>(), vec![KEY_A]);
    assert!(trails.readings[KEY_A].superseded);
    assert_eq!(trails.keys[KEY_A].last_event, "event-r2");

    let live = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        60,
        2,
        ("run-1", "run-2"),
        NOW_MS - 100,
    );
    let mut both = run("run-3", Some("done"), vec![spent(8)], &[]);
    both.trails = BTreeMap::from([(KEY_A.to_owned(), trails.keys[KEY_A].clone())]);
    both.readings = trails.readings.clone();
    both.rules = BTreeMap::from([(KEY_A.to_owned(), BookRule::Exact)]);
    let mut book = book_of(&[(KEY_A, live)]);
    let written = plan(
        &mut book,
        &both,
        &[(KEY_A, base("event-r2", 41, NOW_MS - 10))],
    )
    .expect("the run books");
    assert_eq!(written.write, Some(ResourceBookWrite::Booked));
    assert_eq!(drifts_by(&written), vec![5]);
    assert_eq!(
        book.row(KEY_A),
        Some(&in_force(
            "event-r2",
            41,
            NOW_MS - 10,
            0,
            0,
            1,
            ("run-3", "run-3"),
            NOW_MS
        ))
    );
}

// The coordinator's rulings of 12-20 on B3, ruling 28 (the first case it names): the key regenerates
// to its capacity after the row's `as_of`, then the run spends from it before its reading. Booked
// 100 as of the base, 1 every six minutes up to 120: three hours on it is full, the run spends 30,
// and a minute later reads 90. The walk holds the regeneration to the capacity before the spending:
// 90 to 91, no drift (regenerating the whole sum after `as_of` would have expected 100 at least).
#[test]
fn book_b3_p7_a_key_full_before_the_run_spends_from_it_does_not_drift() {
    const PERIOD: u64 = 360_000;
    let rule = BookRule::Regenerating {
        amount: 1,
        per_ms: NonZeroU64::new(PERIOD).expect("a period"),
        capacity: 120,
        capacity_since_unix_ms: 0,
    };
    let as_of = START_MS;
    let spent_at = as_of + 30 * PERIOD;
    let read_at = spent_at + 60_000;
    let live = in_force("event-a", 130, as_of, 0, 30, 1, ("run-1", "run-1"), as_of);
    let mut spends = run("run-2", Some("done"), vec![spent(8)], &[spent_at]);
    spends.trails = BTreeMap::from([(
        KEY_A.to_owned(),
        KeyTrail {
            root: TrailRoot::Reading {
                value: Some(90),
                observed_at_unix_ms: read_at,
            },
            changes: Vec::new(),
            last_event: "event-own".to_owned(),
        },
    )]);
    spends.readings = BTreeMap::from([(
        KEY_A.to_owned(),
        BookReading {
            replaced: "event-a".to_owned(),
            event: "event-own".to_owned(),
            value: Some(90),
            observed_at_unix_ms: read_at,
            superseded: false,
        },
    )]);
    spends.rules = BTreeMap::from([(KEY_A.to_owned(), rule)]);
    let changes = expected_changes(&spends, &[&spent(8)], read_at).expect("counted");
    // Workflow #522 BOOK-B4b-2: the run began as it spent, so nothing came back between the two.
    spends.began_unix_ms = spent_at;
    assert_eq!(
        expected_range(&live, &changes, rule, spends.began_unix_ms, read_at),
        (90, 91)
    );
    assert_eq!(drift_of(90, (90, 91)), None);
    let mut book = book_of(&[(KEY_A, live)]);
    let written = plan(
        &mut book,
        &spends,
        &[(KEY_A, base("event-own", 90, read_at))],
    )
    .expect("the run books");
    assert!(written.drifts.is_empty(), "{written:?}");
}

// Ruling 28 (the second case it names): a gain the book holds took the value past the capacity
// after the key regenerated. Read 90 at the base, 1 every second up to 100: ten seconds on it is
// full, a run gains 60 (booked: 150 as of then), and the reading shows 160. The upper bound's start
// is not held to the capacity: 150 to 161, no drift (a range held to the capacity would have been
// 150 alone).
#[test]
fn book_b3_p8_a_gain_past_the_capacity_after_regeneration_does_not_drift() {
    const PERIOD: u64 = 1_000;
    let rule = BookRule::Regenerating {
        amount: 1,
        per_ms: NonZeroU64::new(PERIOD).expect("a period"),
        capacity: 100,
        capacity_since_unix_ms: 0,
    };
    let as_of = READ_AT - 10;
    let live = in_force(
        "event-a",
        90,
        as_of - 10 * PERIOD,
        60,
        0,
        1,
        ("run-1", "run-1"),
        as_of,
    );
    assert_eq!(expected_range(&live, &[], rule, as_of, READ_AT), (150, 161));
    let mut book = book_of(&[(KEY_A, live.clone())]);
    assert_eq!(
        plan(
            &mut book,
            &reader("run-2", "event-a", "event-r", 160, Some(rule)),
            &[(KEY_A, base("event-r", 160, READ_AT))]
        ),
        None,
        "no drift"
    );
    assert_eq!(book.row(KEY_A), Some(&live));
}

// The coordinator's rulings of 12-20 on B3, ruling 29: a capacity the catalog reads from a fact, as
// the host reads it for a key's rule (`fact_capacity`, through `actingcommand_policy::
// pool_capacity_with`, the evaluation's own reading): the fact's integer with the pool's offset (150
// less 30: 120); none without a record, with another key's record, below the pool's least
// confidence, past the record's expiry, or with no positive capacity. The capacity it gives stops
// the range's regeneration: 115 regenerates to 120 and no further.
#[test]
fn book_b3_p9_a_capacity_read_from_its_fact() {
    const CAP_KEY: &str = "resource.neutral_cap";
    let pool: PoolSpec = serde_json::from_value(json!({
        "id": "pool.a",
        "scope": {"kind": "instance", "instance_id": POLICY_INSTANCE_ALIAS},
        "capacity": {"type": "fact", "fact_key": CAP_KEY, "offset": -30},
        "projection": {"amount": 1, "per_ms": 1_000},
        "observation": {"kind": "fact", "fact_key": KEY_A},
        "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 900},
        "group_delay": {"minimum_delay_ms": 60000, "maximum_delay_ms": 300000}
    }))
    .expect("a pool");
    let at = START_MS;
    let time = EvaluationTime {
        unix_ms: at + 1_000,
        monotonic_ms: 1_000,
    };
    let capacity = policy_reading(CAP_KEY, 150, at);
    assert_eq!(fact_capacity(&pool, Some(&capacity), time), Some(120));
    for (case, record) in [
        ("no record", None),
        ("another key's record", Some(policy_reading(KEY_B, 150, at))),
        (
            "too low a confidence",
            Some(FactRecord {
                confidence_milli: 800,
                ..capacity.clone()
            }),
        ),
        (
            "no positive capacity",
            Some(policy_reading(CAP_KEY, 30, at)),
        ),
    ] {
        assert_eq!(fact_capacity(&pool, record.as_ref(), time), None, "{case}");
    }
    let expired = EvaluationTime {
        unix_ms: capacity.expires_at_unix_ms.expect("an expiry") + 1,
        monotonic_ms: 1_000,
    };
    assert_eq!(
        fact_capacity(&pool, Some(&capacity), expired),
        None,
        "expired"
    );
    let rule = BookRule::Regenerating {
        amount: 1,
        per_ms: NonZeroU64::new(1_000).expect("a period"),
        capacity: fact_capacity(&pool, Some(&capacity), time).expect("a capacity"),
        capacity_since_unix_ms: at,
    };
    let row = in_force(
        "event-a",
        115,
        READ_AT - 10_000,
        0,
        0,
        1,
        ("run-1", "run-1"),
        READ_AT - 10_000,
    );
    assert_eq!(
        expected_range(&row, &[], rule, READ_AT, READ_AT),
        (120, 120)
    );
}

// ---- End to end: direct runs on the policy instance, on a manual Runtime clock. ----

// Every OCR read shows the count it holds. Workflow #522 BOOK-RB: one of a frame's second pixel shows as
// many more as that pixel is red, which it is not unless a test's frames make it so.
#[derive(Debug)]
struct ShownCount(Arc<AtomicU64>);

impl VisionProvider for ShownCount {
    fn require_ocr_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Ok(())
    }

    fn require_nn_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }

    fn read_text(
        &self,
        _request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "readings request execution evidence",
        ))
    }

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<actingcommand_recognition_pack::OcrProviderObservation, VisionProviderError> {
        use actingcommand_recognition_pack::{
            OcrExecutionProviderKind, OcrProviderExecutionEvidence, OcrProviderObservation,
            OcrProviderTextBlock,
        };
        let more = match request.region.x {
            1 => request
                .frame
                .rgb8_pixels
                .get(3)
                .copied()
                .unwrap_or_default(),
            _ => 0,
        };
        let text = (self.0.load(Ordering::Acquire) + u64::from(more)).to_string();
        Ok(OcrProviderObservation {
            result: OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: text.clone(),
                blocks: vec![OcrProviderTextBlock {
                    text,
                    rect: request.region,
                    confidence: Some(0.99),
                }],
                confidence: Some(0.99),
                detection: None,
            },
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: "book-b3-ocr".to_owned(),
                session_id: "book-b3-session".to_owned(),
                session_generation: 1,
                requested_provider: OcrExecutionProviderKind::Cpu,
                resolved_provider: OcrExecutionProviderKind::Cpu,
                requested_cuda_ordinal: None,
                requested_cuda_identity: None,
                resolved_cuda_ordinal: None,
                resolved_cuda_identity: None,
                provider_implementation: "fixture-ocr".to_owned(),
                provider_binary_sha256: "b".repeat(64),
                runtime_version: "fixture-runtime".to_owned(),
                model_ref: request.model_ref.to_owned(),
                model_sha256: request.model_sha256.to_owned(),
                cpu_ep_registered: true,
                cpu_fallback_disabled: false,
                fallback_forbidden: true,
                fallback_observed: None,
                complete: true,
            }),
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }
}

// The fixture catalog of `key_a_catalog`, its pool of `resource.neutral_a` regenerating by
// `projection`.
pub(super) fn key_a_catalog_with(projection: Value) -> CatalogSources {
    let mut sources = key_a_catalog();
    let mut pools: Value = serde_json::from_slice(&sources.pools.bytes).expect("pools JSON");
    pools["pools"][0]["projection"] = projection;
    sources.pools.bytes = serde_json::to_vec_pretty(&pools).expect("pools bytes");
    sources
}

/// The policy instance on a fake device whose frames carry the bench's manual Runtime clock (each
/// capture a millisecond on): `home` (red) until the device's input count passes `base`, then
/// `done` (white); every OCR read shows `shown`. The catalog the bench is made with is in force, and
/// books are in use from the start when it is made so.
pub(super) struct ReadBench {
    pub(super) root: TempDir,
    pub(super) clock: Arc<ManualRuntimeClock>,
    pub(super) state: Arc<FakeState>,
    pub(super) instance: InstanceId,
    base: Arc<AtomicUsize>,
    shown: Arc<AtomicU64>,
    pub(super) host: RuntimeHost,
}

impl ReadBench {
    pub(super) fn new(catalog: &CatalogSources) -> Self {
        Self::with_books(catalog, true)
    }

    fn with_books(catalog: &CatalogSources, books_in_use: bool) -> Self {
        Self::configured(catalog, books_in_use, |config, _| config)
    }

    // Workflow #522 BOOK-B4b-2: the bench on a host whose configuration is what `adjust` makes of the
    // fixture's, given the instance's identifier.
    pub(super) fn configured(
        catalog: &CatalogSources,
        books_in_use: bool,
        adjust: impl FnOnce(RuntimeHostConfig, InstanceId) -> RuntimeHostConfig,
    ) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let state = Arc::new(FakeState::default());
        // A direct run needs a device instance whose display is observed (Workflow #392 DA-A).
        state.physical_task_geometry.store(true, Ordering::Release);
        *state
            .physical_task_extent
            .lock()
            .expect("fake physical task extent") = Some((2, 1));
        *state.capture_clock.lock().expect("capture clock") = Some(Arc::clone(&clock));
        let base = Arc::new(AtomicUsize::new(0));
        let (seen, captures_clock) = (Arc::clone(&base), Arc::clone(&clock));
        *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
            move |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
                captures_clock.advance(1);
                let home = inputs <= seen.load(Ordering::Acquire);
                vec![(0, if home { [255, 0, 0] } else { [255, 255, 255] })]
            },
        ));
        let shown = Arc::new(AtomicU64::new(0));
        let instance = instance_id();
        let host = RuntimeHost::start(
            adjust(config(&root).with_runtime_clock(clock.clone()), instance),
            Arc::new(
                FakeProvider::one(POLICY_INSTANCE_ALIAS, instance, Arc::clone(&state))
                    .with_vision_provider(Arc::new(ShownCount(Arc::clone(&shown)))),
            ),
        )
        .expect("runtime host");
        host.activate_policy_catalog(catalog)
            .expect("the fixture catalog");
        if books_in_use {
            host.begin_book_use_for_test(POLICY_NOW_UNIX_MS)
                .expect("books in use");
        }
        Self {
            root,
            clock,
            state,
            instance,
            base,
            shown,
            host,
        }
    }

    pub(super) fn at(&self, at: u64) -> u64 {
        advance_manual_clock_to(&self.clock, at);
        at
    }

    // `policy_package` written to the bench's root: with `reads`, a reading mark of
    // `resource.neutral_a` on `home`; with `books`, a gain of 5 of it a run.
    pub(super) fn package(&self, name: &str, reads: bool, books: bool) -> PathBuf {
        let path = self.root.path().join(format!("{name}.zip"));
        fs::write(
            &path,
            policy_package(&format!("neutral.reconcile.{name}"), reads, books),
        )
        .expect("write the package");
        path
    }

    // One direct run of the package at `package`, its OCR reads showing `shows`, the device on
    // `home` until the run's own input: its receipt and correlation.
    pub(super) fn run(
        &self,
        package: &Path,
        shows: u64,
    ) -> (RuntimeReceipt, actingcommand_contract::CorrelationId) {
        self.shown.store(shows, Ordering::Release);
        self.base.store(
            self.state.input_count.load(Ordering::Acquire),
            Ordering::Release,
        );
        let mut client = TestClient::connect(&self.host);
        client.set_receipt_read_timeout();
        let correlation = client.ids.mint_correlation_id().expect("correlation");
        let correlation_id = *correlation.transport();
        let request = client.request_with_correlation(
            correlation,
            RuntimeOperation::run_contained_task(
                POLICY_INSTANCE_ALIAS,
                client.ids.mint_holder_id().expect("holder"),
                ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
            ),
        );
        (client.send(&request), correlation_id)
    }

    fn book(&self) -> ResourceBook {
        stored_book(&self.host, POLICY_INSTANCE_ALIAS)
    }

    pub(super) fn row(&self) -> ResourceBookRow {
        self.book().row(KEY_A).cloned().expect("the row of a")
    }

    // What the record of `resource.neutral_a` holds now.
    fn reading_of_a(&self) -> Option<i64> {
        self.host
            .instance_fact_snapshot(InstanceFactContext {
                instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
                server_id: SCHEDULED_SERVER.to_owned(),
                game_id: SCHEDULED_GAME.to_owned(),
            })
            .expect("instance facts")
            .records
            .into_iter()
            .find(|record| record.key == KEY_A)
            .and_then(|record| match record.content {
                FactContent::Inline {
                    value: ContractFactValue::Integer(value),
                } => Some(value),
                _ => None,
            })
    }

    // The `fact.published` event of the latest record of `resource.neutral_a`, its text.
    fn latest_of_a(&self) -> String {
        latest_of_a(&self.host)
    }

    // The outcomes of the ledger's Warnings `resource_book_drift`, those under the run of
    // `correlation_id` when one is named.
    pub(super) fn drifts(
        &self,
        correlation_id: Option<actingcommand_contract::CorrelationId>,
    ) -> Vec<Outcome> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::RuntimeFailed),
                correlation_id,
                ..EventQuery::default()
            })
            .expect("the runtime's failures")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::Failed(failed))
                    if failed.outcome().code().as_str() == DRIFT =>
                {
                    Some(failed.outcome().clone())
                }
                _ => None,
            })
            .collect()
    }

    // How many times the comparison read the instance's book, and how many keys it read a record
    // or a rule of.
    fn reads(&self) -> (usize, usize) {
        self.host
            .book_reconciliation_reads_for_test()
            .expect("the reads of the comparison")
    }
}

// The `fact.published` event of the latest record of `resource.neutral_a` in the ledger, its text.
fn latest_of_a(host: &RuntimeHost) -> String {
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger's records");
    let event = events
        .iter()
        .rev()
        .find(|event| match event.payload() {
            EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                payload.records().any(|record| record.key == KEY_A)
            }
            _ => false,
        })
        .expect("a record of a");
    event_text(event.event_id())
}

// A row in force on the reading `event` of 100, after two runs that each spent 30: 40 booked.
pub(super) fn booked_forty(event: &str, at: u64) -> ResourceBookRow {
    in_force(event, 100, at, 0, 60, 2, ("run-0", "run-1"), at)
}

// The coordinator's rulings of 12-20 on B3, rulings 20 to 26, end to end, `resource.neutral_a`'s pool
// not regenerating: a direct run that reads the key on `home` and gains 5 of it a run. Reading 40
// where 40 is booked: no drift, a row on its reading (40, a gain of 5), the comparison having read
// the key. Reading 52 where 45 is booked: one Warning `resource_book_drift` under that run
// (`drift_by` 7, the row's runs, instants and runs named, nothing else), the reading published as
// it reads, the run a success, the row ended `drift` on that reading with its sums kept. A run that
// only books opens nothing on that reading. The next reading (30) opens a row (35); reading 20 then
// drifts below (-15).
#[test]
fn book_b3_e1_a_run_s_own_reading_matches_or_drifts_and_the_next_reading_opens_a_row() {
    let bench = ReadBench::new(&key_a_catalog_with(json!({"kind": "none"})));
    let both = bench.package("both", true, true);
    let gains = bench.package("gains", false, true);
    let event_a = bench
        .host
        .publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    write_rows(
        &bench.host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(
            KEY_A,
            booked_forty(&event_text(&event_a), POLICY_NOW_UNIX_MS),
        )],
    );
    bench.at(POLICY_NOW_UNIX_MS + 1_000);

    let (receipt, _) = bench.run(&both, 40);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert!(bench.drifts(None).is_empty(), "a match is no drift");
    let first = bench.row();
    assert_eq!(first.state, ResourceBookState::InForce);
    assert_eq!(
        first.base_event,
        bench.latest_of_a(),
        "a row on the reading"
    );
    assert_eq!(
        (
            first.base_value,
            first.gains,
            first.losses,
            first.value,
            first.runs
        ),
        (40, 5, 0, 45, 1)
    );
    assert_eq!(
        bench.reads(),
        (1, 2),
        "the book, the key's record and its rule"
    );

    let (receipt, correlation_id) = bench.run(&both, 52);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(bench.reading_of_a(), Some(52), "the reading as it reads");
    let drifted = bench.row();
    let by = drifted
        .end
        .as_ref()
        .and_then(|end| end.by.clone())
        .expect("the run that ended the row");
    assert!(
        by.starts_with("run_") && Some(&by) != first.last_run.as_ref(),
        "{by}"
    );
    assert_eq!(
        drifted,
        stopped(
            &ResourceBookRow {
                base_event: bench.latest_of_a(),
                ..first.clone()
            },
            ResourceBookState::Ended,
            ResourceBookEndReason::Drift,
            Some(by.as_str())
        )
    );
    let warnings = bench.drifts(Some(correlation_id));
    let [warning] = warnings.as_slice() else {
        panic!("one drift under the run: {warnings:?}");
    };
    let first_run = json!(first.last_run.clone().expect("the first run"));
    for (key, value) in [
        ("alias", json!(POLICY_INSTANCE_ALIAS)),
        ("fact_key", json!(KEY_A)),
        ("booked_runs", json!(1)),
        (
            "base_observed_at_unix_ms",
            json!(first.base_observed_at_unix_ms),
        ),
        ("book_as_of_unix_ms", json!(first.as_of_unix_ms)),
        ("first_run_id", first_run.clone()),
        ("last_run_id", first_run),
        ("drift_by", json!(7)),
    ] {
        assert_eq!(warning.value(key), Some(&value), "{key}");
    }
    // Every key it holds is one its catalog entry declares: neither the reading nor the
    // expectation is among them.
    let told = [
        "alias",
        "fact_key",
        "booked_runs",
        "base_observed_at_unix_ms",
        "book_as_of_unix_ms",
        "first_run_id",
        "last_run_id",
        "drift_by",
        "operation",
        "runtime_code",
        "host_halted",
        "receipt_state",
        "request_id",
    ];
    assert!(
        warning
            .values()
            .keys()
            .all(|key| told.contains(&key.as_str())),
        "{warning:?}"
    );

    let (receipt, _) = bench.run(&gains, 0);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(bench.row(), drifted, "no row opens on the drifted reading");

    let (receipt, _) = bench.run(&both, 30);
    assert!(succeeded(&receipt), "{receipt:?}");
    let reopened = bench.row();
    assert_eq!(
        (
            reopened.state,
            reopened.base_value,
            reopened.value,
            reopened.runs
        ),
        (ResourceBookState::InForce, 30, 35, 1),
        "the next reading opens a row"
    );
    assert_eq!(bench.drifts(None).len(), 1);

    let (receipt, correlation_id) = bench.run(&both, 20);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(
        bench
            .drifts(Some(correlation_id))
            .iter()
            .map(|warning| warning.value("drift_by").cloned())
            .collect::<Vec<_>>(),
        vec![Some(json!(-15))]
    );
    assert_eq!(
        bench.row().end.map(|end| end.reason),
        Some(ResourceBookEndReason::Drift)
    );
    assert!(warnings_of(&bench.host, UNWRITTEN).is_empty());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// Rulings 22 and 28, end to end, the rule read from the catalog in force: `key_a_catalog`'s pool of
// `resource.neutral_a` regenerates 1 every six minutes up to 120. Booked 40 as of a quarter of an
// hour after its base (up to three periods regenerated then, which the book never adds), read a
// second after: within 40 to 45 (40, three periods and one more before as_of, one period rounded up
// after it), so 43 is no drift (an exact rule would have drifted) and a row opens on it (48 with
// the run's gain). Workflow #515: it is told as a match all the same, one `resource_book_matched` under
// the run with `match_exact` false, the range and the reading in it under no name. A second on, past the
// end of that run, read 60 where 48 to 51 is expected (one period rounded up between its base and as_of,
// one more, one after as_of): drifts by 9 above it, and is no match.
#[test]
fn book_b3_e2_a_regenerating_key_reads_within_its_range_from_the_catalog_in_force() {
    let bench = ReadBench::new(&key_a_catalog());
    let both = bench.package("both", true, true);
    let event_a = bench
        .host
        .publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    let as_of = POLICY_NOW_UNIX_MS + 900_000;
    write_rows(
        &bench.host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(
            KEY_A,
            in_force(
                &event_text(&event_a),
                100,
                POLICY_NOW_UNIX_MS,
                0,
                60,
                2,
                ("run-0", "run-1"),
                as_of,
            ),
        )],
    );
    bench.at(as_of + 1_000);

    let (receipt, correlation_id) = bench.run(&both, 43);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert!(bench.drifts(None).is_empty(), "43 lies within 40 to 45");
    let matched = matches(&bench, Some(correlation_id));
    let [record] = matched.as_slice() else {
        panic!("one match under the run: {matched:?}");
    };
    assert_eq!(
        Value::Object(record.values().clone()),
        json!({
            "alias": POLICY_INSTANCE_ALIAS,
            "fact_key": KEY_A,
            "first_run_id": "run-0",
            "match_exact": false,
            "operation": "write_run_resource_book",
        })
    );
    let row = bench.row();
    assert_eq!(
        (row.state, row.base_value, row.value, row.runs),
        (ResourceBookState::InForce, 43, 48, 1)
    );

    bench.clock.advance(1_000);
    let (receipt, correlation_id) = bench.run(&both, 60);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(
        bench
            .drifts(Some(correlation_id))
            .iter()
            .map(|warning| warning.value("drift_by").cloned())
            .collect::<Vec<_>>(),
        vec![Some(json!(9))]
    );
    assert_eq!(matches(&bench, None).len(), 1, "60 is no match");
    assert!(warnings_of(&bench.host, UNWRITTEN).is_empty());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// Rulings 20, 26 and 30, end to end. Books in use, an instance whose book holds no row in force (an
// ended one): a run that reads the key compares nothing, reads the instance's book once and no
// key's record or rule for it (`book_b3_e5`: nothing while books are not in use). A row in force on a
// real reading: a run that only reads the key (as a recognition maintenance package does) is
// compared, and drifts (75 read where 70 is booked). A row in force on another reading: a client's
// own publication of the key (no reading) is not compared: no drift, the row as it was.
#[test]
fn book_b3_e3_a_reading_run_is_compared_a_client_s_publication_is_not_and_no_row_reads_nothing() {
    let bench = ReadBench::new(&key_a_catalog_with(json!({"kind": "none"})));
    let reader = bench.package("reader", true, false);
    let event_a = bench
        .host
        .publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    write_rows(
        &bench.host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(
            KEY_A,
            stopped(
                &booked_forty(&event_text(&event_a), POLICY_NOW_UNIX_MS),
                ResourceBookState::Ended,
                ResourceBookEndReason::MaxRuns,
                Some("run-1"),
            ),
        )],
    );
    bench.at(POLICY_NOW_UNIX_MS + 1_000);
    let (receipt, _) = bench.run(&reader, 47);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(
        bench.reads(),
        (1, 0),
        "books in use, no row in force: the book read once, no key's record or rule"
    );
    assert!(bench.drifts(None).is_empty());

    let at = bench.at(POLICY_NOW_UNIX_MS + 600_000);
    let event_b = bench
        .host
        .publish_fact(policy_reading(KEY_A, 70, at))
        .expect("a reading of a");
    write_rows(
        &bench.host,
        POLICY_INSTANCE_ALIAS,
        "run-2",
        &[(
            KEY_A,
            in_force(
                &event_text(&event_b),
                70,
                at,
                0,
                0,
                1,
                ("run-2", "run-2"),
                at,
            ),
        )],
    );
    bench.at(at + 1_000);
    let (receipt, correlation_id) = bench.run(&reader, 75);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(
        bench
            .drifts(Some(correlation_id))
            .iter()
            .map(|warning| warning.value("drift_by").cloned())
            .collect::<Vec<_>>(),
        vec![Some(json!(5))],
        "a run that only reads is compared"
    );
    assert_eq!(
        bench.reads(),
        (2, 2),
        "the book, the key's record and its rule"
    );

    let at = bench.at(POLICY_NOW_UNIX_MS + 1_200_000);
    let event_c = bench
        .host
        .publish_fact(policy_reading(KEY_A, 80, at))
        .expect("a reading of a");
    let live = in_force(
        &event_text(&event_c),
        80,
        at,
        0,
        0,
        1,
        ("run-3", "run-3"),
        at,
    );
    write_rows(
        &bench.host,
        POLICY_INSTANCE_ALIAS,
        "run-3",
        &[(KEY_A, live.clone())],
    );
    let at = bench.at(at + 1_000);
    let mut client = TestClient::connect(&bench.host);
    client.set_receipt_read_timeout();
    let published = client.agent_request(RuntimeOperation::PublishFact {
        record: FactRecord {
            expires_at_unix_ms: None,
            ttl_policy: None,
            source_detector: "detector.fixture".to_owned(),
            source_snapshot_id: "snapshot:book-b3-client".to_owned(),
            ..policy_reading(KEY_A, 90, at)
        },
    });
    let receipt = client.send(&published);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    drop(client);
    assert_eq!(bench.reading_of_a(), Some(90));
    assert_eq!(
        bench.drifts(None).len(),
        1,
        "a client's publication is not compared"
    );
    assert_eq!(bench.row(), live);
    assert!(warnings_of(&bench.host, UNWRITTEN).is_empty());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// Ruling 26, end to end: the rules of the run's reading cannot be read (as a catalog that cannot
// be read): one Warning `resource_book_unwritten` caused by that failure, nothing compared (47 read
// where 40 is booked, no drift), and nothing of the run changes: it succeeds on `done` with no
// outcome, its reading is published as it reads, and its own reading opens its row as any reading
// does (47, 52 with the run's gain); the host is not latched.
#[test]
fn book_b3_e4_a_rule_that_cannot_be_read_compares_nothing_and_changes_nothing_of_the_run() {
    let bench = ReadBench::new(&key_a_catalog_with(json!({"kind": "none"})));
    let both = bench.package("both", true, true);
    let event_a = bench
        .host
        .publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    write_rows(
        &bench.host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(
            KEY_A,
            booked_forty(&event_text(&event_a), POLICY_NOW_UNIX_MS),
        )],
    );
    bench.at(POLICY_NOW_UNIX_MS + 1_000);
    bench
        .host
        .refuse_book_rules_for_test()
        .expect("refuse the rules");
    let (receipt, correlation_id) = bench.run(&both, 47);
    assert!(succeeded(&receipt), "{receipt:?}");
    let mut client = TestClient::connect(&bench.host);
    client.set_receipt_read_timeout();
    let terminal = projected_events(
        &mut client,
        EventQuery {
            correlation_id: Some(correlation_id),
            ..EventQuery::default()
        },
    )
    .iter()
    .filter_map(projected_task_semantic_fact)
    .find_map(|fact| match fact {
        TaskSemanticFact::TerminalCommitted {
            task_result,
            scheduling_disposition,
            outcome,
            ..
        } => Some((
            *task_result,
            scheduling_disposition
                .as_ref()
                .map(|disposition| disposition.outcome_key().to_owned()),
            outcome.is_none(),
        )),
        _ => None,
    })
    .expect("the run's terminal");
    drop(client);
    assert_eq!(
        terminal,
        (TaskOutcome::Success, Some("done".to_owned()), true)
    );
    assert!(bench.drifts(None).is_empty(), "nothing is compared");
    let warnings = warnings_of(&bench.host, UNWRITTEN);
    let [warning] = warnings.as_slice() else {
        panic!("one warning, {warnings:?}");
    };
    assert!(
        warning
            .causes()
            .iter()
            .any(|link| link.outcome().code().as_str() == "book_rules_unread_for_test"),
        "{warning:?}"
    );
    assert_eq!(bench.reading_of_a(), Some(47));
    let row = bench.row();
    assert_eq!(
        (row.state, row.base_value, row.value, row.runs),
        (ResourceBookState::InForce, 47, 52, 1)
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// The coordinator's rulings of 12-20 on B3, ruling 30, end to end: books are not in use on the host
// (no book in the store, no package that books prepared since the start). A run that publishes its
// reading of the key, its package booking nothing, reads no instance's book for the comparison and
// no key's record or rule; books stay out of use, the store holds no book and nothing is told. (With
// books in use and no row in force the book is read once and nothing more: `book_b3_e3`.)
#[test]
fn book_b3_e5_while_books_are_not_in_use_a_reading_reads_no_book() {
    let bench = ReadBench::with_books(&key_a_catalog_with(json!({"kind": "none"})), false);
    let reader = bench.package("reader", true, false);
    bench
        .host
        .publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    bench.at(POLICY_NOW_UNIX_MS + 1_000);
    let (receipt, _) = bench.run(&reader, 47);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(bench.reading_of_a(), Some(47), "the reading as it reads");
    assert_eq!(bench.reads(), (0, 0), "no book read, no key read");
    assert_eq!(
        bench.host.book_use_since_for_test().expect("book use"),
        None
    );
    assert_eq!(
        bench
            .host
            .resource_book_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the stored book"),
        None
    );
    assert!(bench.drifts(None).is_empty());
    assert!(warnings_of(&bench.host, UNWRITTEN).is_empty());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}
