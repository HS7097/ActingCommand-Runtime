// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B5-1 gate tests (the coordinator's rulings of 12-26 on B5, B;
// contracts/runtime-interface.md, "The pools of an application"), over the world of
// `gate_522_book_b4a`: what a view of the pools says of the resource books an evaluation is given
// (`pool_view_books`), beside the rows of the records (`pool_view_rows`).
// - v1: the booked amount is the one the evaluation decides by, not one computed beside it;
// - v2: the rows are the records', whatever books are given;
// - v3: no book stands beside a reading that is not current, and one past a capacity is stopped;
// - v4: a gain no reading showed is said, one a reading showed is not.
//
// Every expected amount is computed from the rulings. Names and numbers are made up; no clock is
// read.

use super::*;
use crate::{PoolBooked, pool_view_books, pool_view_rows};
use actingcommand_contract::{PoolReadingPending, PoolViewRow};

/// A pool that gains one unit in six minutes up to a capacity read from [`STOCK_KEY`].
const SLOW: &str = "pool.slow";
const SLOW_KEY: &str = "resource.slow";
/// A pool that does not regenerate, its capacity read from [`STOCK_KEY`].
const KEPT: &str = "pool.kept";
const KEPT_KEY: &str = "resource.kept";
/// A static pool of capacity 1000, which an evaluation reads no fact for; its key it reads.
const FIXED: &str = "pool.fixed";
const FIXED_KEY: &str = "resource.fixed";
/// The capacity [`STOCK_KEY`] gives [`SLOW`] and [`KEPT`].
const ROOM: i64 = 200;

/// The world of `task_a`, due by `trigger`, over the parent's pools and the three above, with
/// `events`.
fn world(trigger: Value, events: Value) -> World {
    let by_stock = || json!({"type": "fact", "fact_key": STOCK_KEY, "offset": 0});
    let mut slow = declared_pool(SLOW, by_stock());
    slow["projection"] = json!({"amount": 1, "per_ms": STEP_MS});
    let mut fixed = declared_pool(FIXED, json!(1000));
    fixed
        .as_object_mut()
        .expect("a pool")
        .remove("value_source");
    let mut listed = pools();
    listed.as_array_mut().expect("the pools").extend([
        slow,
        declared_pool(KEPT, by_stock()),
        fixed,
    ]);
    World::of(catalog(
        vec![rule("task_a", trigger, json!([]), json!([]))],
        listed,
        events,
        None,
    ))
}

/// The rows of the view of `instance-a`'s pools now, and what its books say beside them, by pool.
fn viewed(world: &World) -> (Vec<PoolViewRow>, BTreeMap<String, PoolBooked>) {
    let (facts, given, at) = (world.facts(), world.given(), time(world.now));
    let instance = &facts.instances[0];
    (
        pool_view_rows(&world.catalog, &facts, &given, instance, at)
            .unwrap_or_else(|error| panic!("the rows: {error}")),
        pool_view_books(&world.catalog, &facts, &given, instance, at)
            .unwrap_or_else(|error| panic!("the books: {error}")),
    )
}

fn row_of<'r>(rows: &'r [PoolViewRow], pool: &str) -> &'r PoolViewRow {
    rows.iter()
        .find(|row| row.pool == pool)
        .unwrap_or_else(|| panic!("the row of {pool}: {rows:#?}"))
}

// v1. A property over the kinds of pools: one that does not regenerate, two that do (their capacity
// written, and read from a fact), one that does not whose capacity is read from a fact, and a static
// one; and over rows: losses, a gain only booked, an adjustment a page showed, an amount that reaches
// its capacity on the way. The view gives an amount: a trigger at that line is due and one above it is
// not, read through the pool's projection (of the static one, by its key). The amount is the row's
// value and, for a pool that regenerates, five steps more since the row was last set half an hour ago,
// up to its capacity, not the ten since the record was read. A row that stopped gives none, and the
// evaluation waits for the key.
#[test]
fn b5_v1_the_booked_amount_is_the_one_an_evaluation_decides_by() {
    for (pool, key, steps, capacity) in [
        (STOCK, STOCK_KEY, 0, 1000),
        (REGEN, REGEN_KEY, 5, 1000),
        (SLOW, SLOW_KEY, 5, ROOM),
        (KEPT, KEPT_KEY, 0, ROOM),
        (FIXED, FIXED_KEY, 0, 1000),
    ] {
        let due_at = |line: i64| {
            if pool == FIXED {
                read_at_least(key, line)
            } else {
                projected_at_least(pool, unsigned(line))
            }
        };
        let of = |trigger: Value, record: i64, state: GivenBookState| {
            let mut world = world(trigger, json!([]));
            world.read(STOCK_KEY, ROOM);
            world.read(key, record);
            world.book(key, state);
            world
        };
        for (record, base, gains, losses) in [
            (150, 150, 0, 40),
            (150, 150, 20, 0),
            (150, 150, 30, 60),
            (110, 150, 0, 40),
            (150, 150, 47, 0),
        ] {
            let value = base + gains - losses;
            let state = GivenBookState::in_force(
                unsigned(record),
                unsigned(base),
                unsigned(losses),
                unsigned(value),
                SET_AT,
            );
            let case = format!("{pool}: {record} on {base} + {gains} - {losses}");
            let (rows, books) = viewed(&of(hourly(), record, state));
            let Some(&PoolBooked::InForce {
                current,
                as_of_unix_ms,
                ..
            }) = books.get(pool)
            else {
                panic!("{case}: in force: {books:?}");
            };
            assert_eq!(current, (value + steps).min(capacity), "{case}");
            assert_eq!(as_of_unix_ms, SET_AT, "{case}");
            assert_eq!(
                row_of(&rows, pool).current,
                Some((record + 2 * steps).min(capacity)),
                "{case}: the reading"
            );
            for (line, due) in [(current, true), (current + 1, false)] {
                let evaluation = of(due_at(line), record, state).evaluate();
                assert_eq!(
                    dispatched(&evaluation) == [("task_a", A)],
                    due,
                    "{case}: due at {line}: {evaluation:#?}"
                );
            }
        }

        let waiting = of(due_at(1), 150, stopped());
        assert_eq!(
            viewed(&waiting).1.get(pool),
            Some(&PoolBooked::Stopped {
                as_of_unix_ms: SET_AT
            }),
            "{pool}"
        );
        assert_eq!(
            suggested(&waiting.evaluate(), "task_a"),
            [(key.to_owned(), "fact_stale".to_owned())],
            "{pool}"
        );
    }
}

// v2. The rows with books given, in force and stopped, on keys of every kind of pool, are the rows
// without: each its record's reading, none with a `book` of its own. Without books nothing stands
// beside them, and with the books in use and no row given nothing does either.
#[test]
fn b5_v2_the_row_beside_a_book_is_the_record_s() {
    let mut bare = world(hourly(), json!([]));
    for (key, value) in [
        (STOCK_KEY, ROOM),
        (REGEN_KEY, 100),
        (SLOW_KEY, 100),
        (KEPT_KEY, 100),
        (FIXED_KEY, 100),
        (LINED_KEY, 100),
    ] {
        bare.read(key, value);
    }
    let (rows, books) = viewed(&bare);
    assert!(books.is_empty(), "{books:?}");
    assert_eq!(row_of(&rows, STOCK).current, Some(ROOM));
    assert_eq!(row_of(&rows, REGEN).current, Some(110));
    assert!(rows.iter().all(|row| row.book.is_none()), "{rows:#?}");

    let mut switched = GivenBooks::default();
    switched.use_on(A);
    bare.books = Some(switched);
    assert_eq!(viewed(&bare), (rows.clone(), BTreeMap::new()));

    for (key, state) in [
        (STOCK_KEY, in_force(60, 60)),
        (REGEN_KEY, in_force(60, 40)),
        (SLOW_KEY, stopped()),
        (KEPT_KEY, in_force(60, 60)),
        (FIXED_KEY, in_force(60, 60)),
        (LINED_KEY, stopped()),
    ] {
        bare.book(key, state);
    }
    let (beside, books) = viewed(&bare);
    assert_eq!(beside, rows);
    assert_eq!(
        books.keys().map(String::as_str).collect::<Vec<_>>(),
        [FIXED, KEPT, LINED, REGEN, SLOW, STOCK]
    );
}

// v3. A reading that has expired, one a reset cleared, one below the pool's confidence and one that is
// no amount are none, and no row, in force or stopped, gives one in their place. A row that rests on
// another record says nothing of the one the key holds now. A booked amount past the pool's constant
// capacity is a key not known, as the evaluation takes it, and no error.
#[test]
fn b5_v3_no_book_stands_beside_a_reading_that_is_not_current() {
    let reading = |value: i64| fact(A, STOCK_KEY, value, READ_AT, None);
    let mut faint = reading(ROOM);
    faint.confidence_milli = 499;
    for (record, events, on, current, pending) in [
        (
            fact(A, STOCK_KEY, ROOM, READ_AT, Some(NOW - 1)),
            json!([]),
            READ_AT,
            None,
            Some(PoolReadingPending::Expired),
        ),
        (
            reading(ROOM),
            json!([reset_at(NOW - 10 * MINUTE_MS)]),
            READ_AT,
            None,
            Some(PoolReadingPending::Missing),
        ),
        (
            faint,
            json!([]),
            READ_AT,
            None,
            Some(PoolReadingPending::LowConfidence),
        ),
        (
            reading(-1),
            json!([]),
            READ_AT,
            None,
            Some(PoolReadingPending::InvalidValue),
        ),
        (reading(ROOM), json!([]), READ_AT - 1, Some(ROOM), None),
    ] {
        for state in [in_force(110, 110), stopped()] {
            let mut world = world(hourly(), events.clone());
            world.readings.push(record.clone());
            world.book_on(STOCK_KEY, on, state);
            let (rows, books) = viewed(&world);
            let row = row_of(&rows, STOCK);
            assert_eq!((row.current, row.pending), (current, pending));
            assert!(books.is_empty(), "{pending:?}: {books:?}");
        }
    }

    let mut world = world(hourly(), json!([]));
    world.read(STOCK_KEY, 900);
    world.book(STOCK_KEY, in_force(1001, 900));
    let (rows, books) = viewed(&world);
    assert_eq!(row_of(&rows, STOCK).current, Some(900));
    assert_eq!(
        books.get(STOCK),
        Some(&PoolBooked::Stopped {
            as_of_unix_ms: SET_AT
        })
    );
    world.book(STOCK_KEY, in_force(1000, 900));
    assert!(
        matches!(
            viewed(&world).1.get(STOCK),
            Some(PoolBooked::InForce { current: 1000, .. })
        ),
        "at its capacity"
    );
}

// v4. The record opened at 200. A gain only booked is said, with losses above it too; a gain an
// adjustment read is in the record and is not, nor is a loss, read or booked.
#[test]
fn b5_v4_a_gain_no_page_showed_is_said() {
    for (case, record, losses, value, said) in [
        ("a gain only booked", 200, 0, 250, true),
        ("a gain below the losses", 200, 90, 160, true),
        ("a gain a page showed", 240, 0, 240, false),
        ("one a page showed and one booked", 240, 0, 260, true),
        ("a loss booked", 200, 90, 110, false),
        ("a loss a page showed", 170, 30, 170, false),
    ] {
        let mut world = world(hourly(), json!([]));
        world.read(STOCK_KEY, record);
        world.book(
            STOCK_KEY,
            GivenBookState::in_force(unsigned(record), 200, losses, value, SET_AT),
        );
        let books = viewed(&world).1;
        let Some(PoolBooked::InForce {
            unconfirmed_gain, ..
        }) = books.get(STOCK)
        else {
            panic!("{case}: in force: {books:?}");
        };
        assert_eq!(*unconfirmed_gain, said, "{case}");
    }
}
