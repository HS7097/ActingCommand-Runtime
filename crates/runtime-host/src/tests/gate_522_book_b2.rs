// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B2 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
// `contracts/resource-readings.md`, "Bookings"): what a run's end books on its instance's resource
// book `session.book` and what stops the book.
//
// - The plan of each end (`crate::resource_booking`): a success on a listed outcome books a run
//   (no confirmation still counts one); every other end of the design's table books nothing and
//   ends the row in force; a run that failed at its entry changes nothing; `max_runs`, an
//   underflow, an adjustment that went into the book, the run's own reading, a key the run changes
//   with no booking, a start, a takeover and a client's input.
// - End to end: a direct run that succeeded books its confirmations and its run on the rows of its
//   keys, and a second run goes on on them; only booked, never used: the same run of the package
//   without its bookings leaves the same receipt, the same run records and the same reading keys,
//   and the one record more is the book; a restart ends the rows in force; a client's pause of the
//   instance ends its row in force and holds a row whose record changed.
//
// The keys, the runs and the events are made up. The end-to-end runs follow the adjustment gate's
// fake device and Runtime; the book's own tests run on a manual Runtime clock; nothing sleeps.

use super::*;
use crate::resource_booking::{BookBase, BookChange, RunBooking, book_run, stop_book};
use actingcommand_contract::{
    EventId, RESOURCE_BOOK_FACT_KEY, ResourceAdjustmentDirection, ResourceBook,
    ResourceBookEndReason, ResourceBookRow, ResourceBookRowEnd, ResourceBookState,
    ResourceBookWrite, ResourceBookingDeclaration,
};

const START_MS: u64 = 1_000_000;
const NOW_MS: u64 = 2_000_000;
const KEY_A: &str = "resource.neutral_a";
const KEY_B: &str = "inventory.neutral_b";
const KEY_C: &str = "resource.neutral_c";

fn spent(max_runs: u32) -> ResourceBookingDeclaration {
    serde_json::from_value(serde_json::json!({
        "id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 30,
        "per": {"operation_id": "confirm"}, "on_outcomes": ["done", "empty"],
        "max_runs": max_runs
    }))
    .expect("booking")
}

fn claimed() -> ResourceBookingDeclaration {
    serde_json::from_value(serde_json::json!({
        "id": "claimed", "fact_key": KEY_B, "direction": "gain", "amount": 5, "per": "run",
        "on_outcomes": ["done"], "max_runs": 4
    }))
    .expect("booking")
}

fn base(event: &str, value: i64, observed_at_unix_ms: u64) -> BookBase {
    BookBase {
        event: event.to_owned(),
        value: Some(value),
        observed_at_unix_ms,
        own: false,
    }
}

// A run `run` that ended on `outcome_key` (none: not a success), confirming `confirm` at each of
// `confirmed_at`, with `bookings`.
fn run(
    run: &str,
    outcome_key: Option<&str>,
    bookings: Vec<ResourceBookingDeclaration>,
    confirmed_at: &[u64],
) -> RunBooking {
    RunBooking {
        run: run.to_owned(),
        outcome_key: outcome_key.map(str::to_owned),
        at_entry: false,
        bookings,
        confirmations: confirmed_at
            .iter()
            .map(|at| (*at, "confirm".to_owned()))
            .collect(),
        diverted: BTreeMap::new(),
        changed: BTreeSet::new(),
    }
}

// A row in force on `base_event` (`base_value`) after `runs` runs booked `gains` and `losses`, the
// first `first` and the latest `last`, the latest at `as_of`.
#[allow(clippy::too_many_arguments)]
fn in_force(
    base_event: &str,
    base_value: i64,
    base_observed_at_unix_ms: u64,
    gains: i64,
    losses: i64,
    runs: u32,
    runs_named: (&str, &str),
    as_of: u64,
) -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::InForce,
        base_event: base_event.to_owned(),
        base_value,
        base_observed_at_unix_ms,
        gains,
        losses,
        value: base_value + gains - losses,
        runs,
        first_run: (runs > 0).then(|| runs_named.0.to_owned()),
        last_run: (runs > 0).then(|| runs_named.1.to_owned()),
        as_of_unix_ms: as_of,
        end: None,
    }
}

fn stopped(
    row: &ResourceBookRow,
    state: ResourceBookState,
    reason: ResourceBookEndReason,
    by: Option<&str>,
) -> ResourceBookRow {
    ResourceBookRow {
        state,
        end: Some(ResourceBookRowEnd {
            reason,
            by: by.map(str::to_owned),
        }),
        ..row.clone()
    }
}

// A row held on `base` (its value `value`) by `reason` from `by`, at `as_of`.
fn held_on(
    base: &BookBase,
    value: i64,
    reason: ResourceBookEndReason,
    by: Option<&str>,
    as_of: u64,
) -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::Held,
        base_event: base.event.clone(),
        base_value: value,
        base_observed_at_unix_ms: base.observed_at_unix_ms,
        gains: 0,
        losses: 0,
        value,
        runs: 0,
        first_run: None,
        last_run: None,
        as_of_unix_ms: as_of,
        end: Some(ResourceBookRowEnd {
            reason,
            by: by.map(str::to_owned),
        }),
    }
}

fn book_of(rows: &[(&str, ResourceBookRow)]) -> ResourceBook {
    let mut book = ResourceBook::default();
    for (fact_key, row) in rows {
        book.set_row(fact_key, row.clone())
            .expect("a row the format holds");
    }
    book
}

// Plans `run` on `book` with `bases`.
fn plan(
    book: &mut ResourceBook,
    run: &RunBooking,
    bases: &[(&str, BookBase)],
) -> Option<crate::resource_booking::BookWrite> {
    let bases = bases
        .iter()
        .map(|(fact_key, base)| ((*fact_key).to_owned(), base.clone()))
        .collect();
    book_run(book, run, &bases, NOW_MS, START_MS, false)
}

// A success on a listed outcome books its run: on a new row on the key's record observed since the
// start, each confirmation of `confirm` a loss of 30 and the run a gain of 5 on its own key; a run
// with no confirmation still counts one; a second success goes on on the rows in force; the declared
// amounts are never stored. A run that failed at its entry changes nothing.
#[test]
fn book_b2_p1_a_success_on_a_listed_outcome_books_a_run() {
    let base_a = base("event-a", 100, START_MS + 10);
    let base_b = base("event-b", 7, START_MS + 20);
    let bases = [(KEY_A, base_a.clone()), (KEY_B, base_b.clone())];
    let mut book = ResourceBook::default();
    let first = run(
        "run-1",
        Some("done"),
        vec![spent(8), claimed()],
        &[NOW_MS - 50, NOW_MS - 40],
    );
    let written = plan(&mut book, &first, &bases).expect("the run books");
    assert_eq!(written.write, ResourceBookWrite::Booked);
    assert!(written.underflows.is_empty() && written.unwritten.is_empty());
    let a1 = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        60,
        1,
        ("run-1", "run-1"),
        NOW_MS,
    );
    let b1 = in_force(
        "event-b",
        7,
        START_MS + 20,
        5,
        0,
        1,
        ("run-1", "run-1"),
        NOW_MS,
    );
    assert_eq!(book, book_of(&[(KEY_A, a1.clone()), (KEY_B, b1.clone())]));

    // No confirmation: the run counts, nothing changes the value.
    let quiet = run("run-2", Some("empty"), vec![spent(8)], &[]);
    plan(&mut book, &quiet, &bases).expect("the run books");
    let a2 = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        60,
        2,
        ("run-1", "run-2"),
        NOW_MS,
    );
    assert_eq!(book.row(KEY_A), Some(&a2));
    assert_eq!(book.row(KEY_B), Some(&b1));

    let again = run("run-3", Some("done"), vec![spent(8), claimed()], &[NOW_MS]);
    plan(&mut book, &again, &bases).expect("the run books");
    assert_eq!(
        book,
        book_of(&[
            (
                KEY_A,
                in_force(
                    "event-a",
                    100,
                    START_MS + 10,
                    0,
                    90,
                    3,
                    ("run-1", "run-3"),
                    NOW_MS
                )
            ),
            (
                KEY_B,
                in_force(
                    "event-b",
                    7,
                    START_MS + 20,
                    10,
                    0,
                    2,
                    ("run-1", "run-3"),
                    NOW_MS
                )
            ),
        ])
    );

    let mut entry = run("run-4", None, vec![spent(8), claimed()], &[]);
    entry.at_entry = true;
    let before = book.clone();
    assert_eq!(plan(&mut book, &entry, &bases), None);
    assert_eq!(book, before, "a failure at the entry changes nothing");

    // A record observed before this start opens no row: the run is unbooked there and the record
    // is held.
    let old = base("event-old", 50, START_MS - 1);
    let mut fresh = ResourceBook::default();
    let written = plan(&mut fresh, &first, &[(KEY_A, old.clone())]).expect("a hold");
    assert_eq!(
        written.write,
        ResourceBookWrite::Stopped(ResourceBookEndReason::RunUnbooked)
    );
    assert_eq!(
        fresh.row(KEY_A),
        Some(&held_on(
            &old,
            50,
            ResourceBookEndReason::RunUnbooked,
            Some("run-1"),
            NOW_MS
        ))
    );
}

// Every end of the design's table that books nothing ends the row in force (`run_unbooked`, by the
// run): a failure, a cancellation, an end by a condition, a reading the store refused (each
// commits a terminal that is no success) and a success on an outcome a booking does not list. A
// key the book does not hold and the run does not book is left alone; a held row on the same
// record is left as it is.
#[test]
fn book_b2_p2_every_end_that_books_nothing_ends_the_row() {
    let bases = [(KEY_A, base("event-a", 100, START_MS + 10))];
    let live = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        30,
        1,
        ("run-1", "run-1"),
        NOW_MS - 5,
    );
    for (end, outcome_key) in [
        ("a failure", None),
        ("a cancellation", None),
        ("an end by a condition", None),
        ("a reading the store refused", None),
        ("an outcome a booking does not list", Some("other")),
    ] {
        let mut book = book_of(&[(KEY_A, live.clone())]);
        let ended = run("run-2", outcome_key, vec![spent(8)], &[NOW_MS - 1]);
        let written = plan(&mut book, &ended, &bases).unwrap_or_else(|| panic!("{end}"));
        assert_eq!(
            written.write,
            ResourceBookWrite::Stopped(ResourceBookEndReason::RunUnbooked),
            "{end}"
        );
        assert_eq!(
            book.row(KEY_A),
            Some(&stopped(
                &live,
                ResourceBookState::Ended,
                ResourceBookEndReason::RunUnbooked,
                Some("run-2")
            )),
            "{end}"
        );
    }

    let mut book = ResourceBook::default();
    let mut other = run("run-2", None, Vec::new(), &[]);
    other.changed = BTreeSet::from([KEY_C.to_owned()]);
    assert_eq!(
        plan(
            &mut book,
            &other,
            &[(KEY_C, base("event-c", 9, START_MS + 1))]
        ),
        None,
        "a key no book holds and no run books"
    );
    let held = held_on(
        &base("event-a", 100, START_MS + 10),
        100,
        ResourceBookEndReason::RunUnbooked,
        Some("run-0"),
        NOW_MS - 9,
    );
    let mut book = book_of(&[(KEY_A, held.clone())]);
    let failed = run("run-2", None, vec![spent(8)], &[]);
    assert_eq!(plan(&mut book, &failed, &bases), None);
    assert_eq!(book.row(KEY_A), Some(&held), "already held on that record");
}

// The row ends without booking the run once the run would pass the fewest `max_runs` of the key's
// bookings (`max_runs`); a change that would take the value below 0 at one of its steps books
// nothing of the run and ends the row (`underflow`, a warning naming the key and the runs).
#[test]
fn book_b2_p3_max_runs_and_an_underflow_end_the_row() {
    let bases = [(KEY_A, base("event-a", 100, START_MS + 10))];
    let two = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        60,
        2,
        ("run-1", "run-2"),
        NOW_MS - 5,
    );
    let mut book = book_of(&[(KEY_A, two.clone())]);
    let written = plan(
        &mut book,
        &run("run-3", Some("done"), vec![spent(2)], &[NOW_MS - 1]),
        &bases,
    )
    .expect("an end");
    assert_eq!(
        written.write,
        ResourceBookWrite::Stopped(ResourceBookEndReason::MaxRuns)
    );
    assert_eq!(
        book.row(KEY_A),
        Some(&stopped(
            &two,
            ResourceBookState::Ended,
            ResourceBookEndReason::MaxRuns,
            Some("run-3")
        ))
    );

    // 100 - 60 = 40 left: a second loss of 30 takes it below 0 at its step, though a gain of the
    // run would come after it.
    let mut book = book_of(&[(KEY_A, two.clone())]);
    let mut gain = claimed();
    gain.fact_key = KEY_A.to_owned();
    let written = plan(
        &mut book,
        &run(
            "run-3",
            Some("done"),
            vec![spent(8), gain],
            &[NOW_MS - 3, NOW_MS - 2],
        ),
        &bases,
    )
    .expect("an end");
    assert_eq!(
        written.write,
        ResourceBookWrite::Stopped(ResourceBookEndReason::Underflow)
    );
    assert_eq!(written.underflows, vec![(KEY_A.to_owned(), 2)]);
    assert_eq!(
        book.row(KEY_A),
        Some(&stopped(
            &two,
            ResourceBookState::Ended,
            ResourceBookEndReason::Underflow,
            Some("run-3")
        ))
    );
}

// The coordinator's rulings of 12-20, ruling 10: an adjustment's change of a key whose row is in
// force went into the book and is booked in its order with the run's confirmations, as a run of the
// key even without a booking of it. The run's own record (its reading) always wins: only the
// changes confirmed after it are booked, on a new row that rests on it.
#[test]
fn book_b2_p4_an_adjustment_in_force_and_the_run_s_own_reading() {
    let bases = [(KEY_A, base("event-a", 100, START_MS + 10))];
    let live = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        30,
        1,
        ("run-1", "run-1"),
        NOW_MS - 9,
    );
    let mut book = book_of(&[(KEY_A, live)]);
    let mut adjusted = run("run-2", Some("other"), Vec::new(), &[]);
    adjusted.diverted = BTreeMap::from([(
        KEY_A.to_owned(),
        vec![
            BookChange {
                at_unix_ms: NOW_MS - 4,
                direction: ResourceAdjustmentDirection::Gain,
                amount: 20,
            },
            BookChange {
                at_unix_ms: NOW_MS - 3,
                direction: ResourceAdjustmentDirection::Consume,
                amount: 15,
            },
        ],
    )]);
    adjusted.changed = BTreeSet::from([KEY_A.to_owned()]);
    let written = plan(&mut book, &adjusted, &bases).expect("the run books");
    assert_eq!(written.write, ResourceBookWrite::Booked);
    assert_eq!(
        book.row(KEY_A),
        Some(&in_force(
            "event-a",
            100,
            START_MS + 10,
            20,
            45,
            2,
            ("run-1", "run-2"),
            NOW_MS
        ))
    );

    // The run read the key at NOW_MS - 20: its confirmations before and at it are in the reading,
    // the one after it is booked on a new row on the reading.
    let own = BookBase {
        own: true,
        ..base("event-own", 64, NOW_MS - 20)
    };
    let mut book = book_of(&[(
        KEY_A,
        in_force(
            "event-a",
            100,
            START_MS + 10,
            0,
            30,
            1,
            ("run-1", "run-1"),
            NOW_MS - 9,
        ),
    )]);
    plan(
        &mut book,
        &run(
            "run-3",
            Some("done"),
            vec![spent(8)],
            &[NOW_MS - 30, NOW_MS - 20, NOW_MS - 10],
        ),
        &[(KEY_A, own.clone())],
    )
    .expect("the run books");
    assert_eq!(
        book.row(KEY_A),
        Some(&in_force(
            "event-own",
            64,
            NOW_MS - 20,
            0,
            30,
            1,
            ("run-3", "run-3"),
            NOW_MS
        ))
    );
    // A run that books nothing of the key it read holds nothing: its reading wins.
    let mut book = ResourceBook::default();
    assert_eq!(
        plan(
            &mut book,
            &run("run-4", None, vec![spent(8)], &[]),
            &[(KEY_A, own)],
        ),
        None
    );
}

// The coordinator's rulings of 12-20, ruling 12: a key the run changes with no booking of it (its
// dispatch's task consumes the key's pool, or its package adjusts the key) ends the key's row in
// force; a key the book holds whose record changed since is held on that record.
#[test]
fn book_b2_p5_a_key_changed_with_no_booking_stops_its_row() {
    let live = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        30,
        1,
        ("run-1", "run-1"),
        NOW_MS - 9,
    );
    let ended_b = stopped(
        &in_force(
            "event-b",
            7,
            START_MS + 20,
            5,
            0,
            1,
            ("run-1", "run-1"),
            NOW_MS - 9,
        ),
        ResourceBookState::Ended,
        ResourceBookEndReason::MaxRuns,
        Some("run-1"),
    );
    let mut book = book_of(&[(KEY_A, live.clone()), (KEY_B, ended_b)]);
    let mut consuming = run("run-2", Some("done"), Vec::new(), &[]);
    consuming.changed = BTreeSet::from([KEY_A.to_owned(), KEY_B.to_owned()]);
    let new_b = base("event-b2", 12, START_MS + 30);
    let written = plan(
        &mut book,
        &consuming,
        &[
            (KEY_A, base("event-a", 100, START_MS + 10)),
            (KEY_B, new_b.clone()),
        ],
    )
    .expect("the run stops");
    assert_eq!(
        written.write,
        ResourceBookWrite::Stopped(ResourceBookEndReason::RunUnbooked)
    );
    assert_eq!(
        book,
        book_of(&[
            (
                KEY_A,
                stopped(
                    &live,
                    ResourceBookState::Ended,
                    ResourceBookEndReason::RunUnbooked,
                    Some("run-2")
                )
            ),
            (
                KEY_B,
                held_on(
                    &new_b,
                    12,
                    ResourceBookEndReason::RunUnbooked,
                    Some("run-2"),
                    NOW_MS
                )
            ),
        ])
    );
}

// A start ends every row in force (`restart`, by nothing) and leaves the others; a takeover and a
// client's own input end the row in force on its record and hold a row whose record changed on it,
// each by the request; a row on its key's record that is not in force stays.
#[test]
fn book_b2_p6_a_start_a_takeover_and_an_input_stop_the_book() {
    let live = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        30,
        1,
        ("run-1", "run-1"),
        NOW_MS - 9,
    );
    let old_b = held_on(
        &base("event-b", 7, START_MS + 20),
        7,
        ResourceBookEndReason::RunUnbooked,
        Some("run-1"),
        NOW_MS - 9,
    );
    let ended_c = stopped(
        &in_force(
            "event-c",
            40,
            START_MS + 5,
            10,
            0,
            1,
            ("run-1", "run-1"),
            NOW_MS - 9,
        ),
        ResourceBookState::Ended,
        ResourceBookEndReason::MaxRuns,
        Some("run-2"),
    );
    let rows = [
        (KEY_A, live.clone()),
        (KEY_B, old_b.clone()),
        (KEY_C, ended_c.clone()),
    ];
    let new_b = base("event-b2", 12, START_MS + 30);
    let bases = [
        (KEY_A.to_owned(), base("event-a", 100, START_MS + 10)),
        (KEY_B.to_owned(), new_b.clone()),
        (KEY_C.to_owned(), base("event-c", 40, START_MS + 5)),
    ]
    .into_iter()
    .collect::<BTreeMap<_, _>>();

    let mut book = book_of(&rows);
    assert!(stop_book(
        &mut book,
        ResourceBookEndReason::Restart,
        None,
        false,
        &BTreeMap::new(),
        NOW_MS
    ));
    assert_eq!(
        book,
        book_of(&[
            (
                KEY_A,
                stopped(
                    &live,
                    ResourceBookState::Ended,
                    ResourceBookEndReason::Restart,
                    None
                )
            ),
            (KEY_B, old_b.clone()),
            (KEY_C, ended_c.clone()),
        ])
    );
    assert!(!stop_book(
        &mut book,
        ResourceBookEndReason::Restart,
        None,
        false,
        &BTreeMap::new(),
        NOW_MS
    ));

    for reason in [
        ResourceBookEndReason::Takeover,
        ResourceBookEndReason::OutsideInput,
    ] {
        let mut book = book_of(&rows);
        assert!(stop_book(
            &mut book,
            reason,
            Some("request-1"),
            true,
            &bases,
            NOW_MS
        ));
        assert_eq!(
            book,
            book_of(&[
                (
                    KEY_A,
                    stopped(&live, ResourceBookState::Ended, reason, Some("request-1"))
                ),
                (
                    KEY_B,
                    held_on(&new_b, 12, reason, Some("request-1"), NOW_MS)
                ),
                (KEY_C, ended_c.clone()),
            ]),
            "{reason:?}"
        );
    }
}

// ---- End to end: a direct run on the adjustment gate's fake device and Runtime. ----

const BOOK_ALIAS: &str = "neutral.instance";

// A guarded tap `confirm` from `home` to `terminal` (outcome `done`); with `bookings`, it books a
// loss of 30 of `resource.neutral_a` per confirmation of `confirm` and a gain of 5 of
// `inventory.neutral_b` per run. It reads and adjusts nothing.
fn booking_package(bookings: bool) -> Vec<u8> {
    let mut task = serde_json::json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": 2, "height": 1},
        "entry_page": "home",
        "target_page": "terminal",
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "done", "effect": "no_designated_effect",
             "terminal_pages": ["terminal"]}
        ]},
        "operations": [{
            "id": "confirm",
            "from": "home",
            "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "guard": {
                "page_id": "home",
                "target_id": "guard/ready",
                "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                "color_probe": "guard/ready"
            },
            "retryable": false
        }]
    });
    if bookings {
        task["resource_bookings"] = serde_json::json!([
            {"id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 30,
             "per": {"operation_id": "confirm"}, "on_outcomes": ["done"], "max_runs": 8},
            {"id": "claimed", "fact_key": KEY_B, "direction": "gain", "amount": 5,
             "per": "run", "on_outcomes": ["done"], "max_runs": 8}
        ]);
    }
    let control = serde_json::json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": if bookings { "neutral.booking.task" } else { "neutral.plain.task" },
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 2, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 50,
        "timeout_ms": 5000,
        "max_steps": 2
    });
    let pack = serde_json::json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [255, 0, 0]},
            {"type": "color", "id": "page/terminal",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [0, 0, 255]},
            {"type": "color", "id": "guard/ready",
             "region": {"x": 1, "y": 0, "width": 1, "height": 1}, "expected": [0, 255, 0]}
        ]
    });
    let pages = serde_json::json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home"], "optional": [], "forbidden": []},
            {"id": "neutral/terminal", "required": ["page/terminal"], "optional": [],
             "forbidden": []}
        ]
    });
    let files = [
        ("control.json", control),
        (
            "resources/manifest.json",
            serde_json::json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", pack),
        ("resources/recognition/neutral.test.pages.json", pages),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in files {
        zip.start_file(path, options)
            .expect("booking package entry");
        zip.write_all(&serde_json::to_vec(&contents).expect("booking package JSON"))
            .expect("booking package content");
    }
    zip.finish().expect("finish booking package").into_inner()
}

// A host of the fake device whose capture turns to the terminal page after `inputs` inputs.
fn booking_host(root: &TempDir) -> (RuntimeHost, Arc<FakeState>) {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    state
        .transition_capture_after_inputs
        .store(1, Ordering::Release);
    let host = RuntimeHost::start(
        config(root),
        Arc::new(FakeProvider::one(
            BOOK_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    (host, state)
}

// One manual run of the package at `package`; its receipt and correlation.
fn run_package(
    host: &RuntimeHost,
    package: &Path,
) -> (RuntimeReceipt, actingcommand_contract::CorrelationId) {
    let mut client = TestClient::connect(host);
    let correlation = client.ids.mint_correlation_id().expect("correlation");
    let correlation_id = *correlation.transport();
    let request = client.request_with_correlation(
        correlation,
        RuntimeOperation::run_contained_task(
            BOOK_ALIAS,
            client.ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
    );
    (client.send(&request), correlation_id)
}

// A reading of `key` holding `value`, observed now (after the start), valid for an hour.
fn reading(key: &str, value: i64, snapshot: &str) -> FactRecord {
    let observed_at_unix_ms = unix_ms_now().expect("the clock");
    FactRecord {
        scope: FactScope::Instance {
            instance_id: BOOK_ALIAS.to_owned(),
        },
        key: key.to_owned(),
        content: FactContent::Inline {
            value: ContractFactValue::Integer(value),
        },
        observed_at_unix_ms,
        expires_at_unix_ms: Some(observed_at_unix_ms + 3_600_000),
        ttl_policy: Some(FactTtlPolicy {
            minimum_ms: 3_600_000,
            maximum_ms: 3_600_000,
            source: FactTtlSource::DetectorContract,
        }),
        confidence_milli: 1_000,
        source_detector: "fixture.reading".to_owned(),
        source_snapshot_id: snapshot.to_owned(),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "c".repeat(64),
        invalidate_on: Vec::new(),
    }
}

fn event_text(event: &EventId) -> String {
    serde_json::to_value(event)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .expect("an event's text")
}

fn stored_book(host: &RuntimeHost, alias: &str) -> ResourceBook {
    match host.resource_book_for_test(alias).expect("the stored book") {
        Some(Ok(book)) => book,
        other => panic!("a book the format reads, got {other:?}"),
    }
}

// The `fact.published` records in the ledger, and those of them that carry the book's key.
fn publications(host: &RuntimeHost) -> (usize, usize) {
    let published = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::FactPublished),
            ..EventQuery::default()
        })
        .expect("the published facts");
    let of_book = published
        .iter()
        .filter(|event| match event.payload() {
            EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => payload
                .records()
                .any(|record| record.key == RESOURCE_BOOK_FACT_KEY),
            _ => false,
        })
        .count();
    (published.len(), of_book)
}

// The record of `key` the instance holds.
fn record_of(host: &RuntimeHost, key: &str) -> Option<FactRecord> {
    host.instance_fact_snapshot(InstanceFactContext {
        instance_id: BOOK_ALIAS.to_owned(),
        server_id: "test".to_owned(),
        game_id: "neutral".to_owned(),
    })
    .expect("instance facts")
    .records
    .into_iter()
    .find(|record| record.key == key)
}

// A direct run that succeeded on `done` books on the rows of its keys, each resting on the reading
// published before it: a loss of 30 for its one confirmation of `confirm` and a gain of 5 for the
// run; the readings stay as they were and the book's record names the run. A second run goes on on
// the same rows.
#[test]
fn book_b2_e1_a_run_that_succeeded_books_its_changes() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("booking.zip");
    fs::write(&package, booking_package(true)).expect("write the package");
    let (host, state) = booking_host(&root);
    let event_a = host
        .publish_fact(reading(KEY_A, 100, "snapshot:book-b2-a"))
        .expect("publish the reading of a");
    let event_b = host
        .publish_fact(reading(KEY_B, 7, "snapshot:book-b2-b"))
        .expect("publish the reading of b");
    let (a_before, b_before) = (
        record_of(&host, KEY_A).expect("a"),
        record_of(&host, KEY_B).expect("b"),
    );

    let (receipt, _) = run_package(&host, &package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "the run's outcome: {:?}; the Runtime's fatal error: {:?}",
        receipt.outcome(),
        host.fatal_error()
    );
    let book = stored_book(&host, BOOK_ALIAS);
    let row_a = book.row(KEY_A).expect("the row of a");
    let row_b = book.row(KEY_B).expect("the row of b");
    assert_eq!(row_a.state, ResourceBookState::InForce);
    assert_eq!(row_a.base_event, event_text(&event_a));
    assert_eq!(
        (
            row_a.base_value,
            row_a.gains,
            row_a.losses,
            row_a.value,
            row_a.runs
        ),
        (100, 0, 30, 70, 1)
    );
    assert_eq!(row_b.base_event, event_text(&event_b));
    assert_eq!(
        (
            row_b.base_value,
            row_b.gains,
            row_b.losses,
            row_b.value,
            row_b.runs
        ),
        (7, 5, 0, 12, 1)
    );
    let run_name = row_a.last_run.clone().expect("the run");
    assert!(run_name.starts_with("run_"), "{run_name}");
    assert_eq!(row_a.first_run.as_deref(), Some(run_name.as_str()));
    assert_eq!(row_b.last_run.as_deref(), Some(run_name.as_str()));
    let record = record_of(&host, RESOURCE_BOOK_FACT_KEY).expect("the book's record");
    assert_eq!(
        record.source_snapshot_id,
        format!("resource_book:booked:{run_name}")
    );
    assert_eq!(record_of(&host, KEY_A), Some(a_before), "the reading stays");
    assert_eq!(record_of(&host, KEY_B), Some(b_before), "the reading stays");

    state
        .transition_capture_after_inputs
        .store(2, Ordering::Release);
    let (receipt, _) = run_package(&host, &package);
    assert_eq!(receipt.state(), RuntimeReceiptState::Completed);
    let book = stored_book(&host, BOOK_ALIAS);
    let row_a = book.row(KEY_A).expect("the row of a");
    assert_eq!(
        (row_a.losses, row_a.value, row_a.runs),
        (60, 40, 2),
        "the second run went on on the row"
    );
    assert_eq!(row_a.first_run.as_deref(), Some(run_name.as_str()));
    assert_ne!(row_a.last_run.as_deref(), Some(run_name.as_str()));
    assert_eq!(
        book.row(KEY_B).map(|row| (row.gains, row.runs)),
        Some((10, 2))
    );
    assert_eq!(publications(&host).1, 2, "one record of the book per run");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// Only booked, never used: the same run of the package with its bookings and without them leaves
// the same receipt, the same kinds of run records in the same order, the same readings and the same
// keys in the instance's facts but the book; the one `fact.published` the run with bookings writes
// more is the book's.
#[test]
fn book_b2_e2_only_booked_never_used() {
    let root = TempDir::new().expect("tempdir");
    let with = root.path().join("with.zip");
    let without = root.path().join("without.zip");
    fs::write(&with, booking_package(true)).expect("write the package with bookings");
    fs::write(&without, booking_package(false)).expect("write the package without");
    let (host, state) = booking_host(&root);
    host.publish_fact(reading(KEY_A, 100, "snapshot:book-b2-pin-a"))
        .expect("publish the reading of a");
    host.publish_fact(reading(KEY_B, 7, "snapshot:book-b2-pin-b"))
        .expect("publish the reading of b");
    let context = InstanceFactContext {
        instance_id: BOOK_ALIAS.to_owned(),
        server_id: "test".to_owned(),
        game_id: "neutral".to_owned(),
    };
    let readings = |host: &RuntimeHost| {
        [KEY_A, KEY_B]
            .map(|key| record_of(host, key).expect("the reading"))
            .to_vec()
    };
    let keys = |host: &RuntimeHost| {
        host.instance_fact_snapshot(context.clone())
            .expect("instance facts")
            .records
            .into_iter()
            .map(|record| record.key)
            .filter(|key| key != RESOURCE_BOOK_FACT_KEY)
            .collect::<BTreeSet<_>>()
    };
    let run_records = |host: &RuntimeHost, correlation_id| {
        let mut client = TestClient::connect(host);
        projected_events(
            &mut client,
            EventQuery {
                correlation_id: Some(correlation_id),
                ..EventQuery::default()
            },
        )
        .iter()
        .map(|event| event.event_type)
        .collect::<Vec<_>>()
    };

    // A first run of the package without bookings settles what a first run on the instance
    // publishes; the two runs compared come after it.
    let (first, _) = run_package(&host, &without);
    assert_eq!(first.state(), RuntimeReceiptState::Completed, "{first:?}");
    state
        .transition_capture_after_inputs
        .store(2, Ordering::Release);
    let readings_before = readings(&host);
    let published_before = publications(&host);
    let (plain, plain_correlation) = run_package(&host, &without);
    let published_plain = publications(&host);
    let plain_keys = keys(&host);
    state
        .transition_capture_after_inputs
        .store(3, Ordering::Release);
    let (booking, booking_correlation) = run_package(&host, &with);
    let published_booking = publications(&host);

    assert_eq!(plain.state(), RuntimeReceiptState::Completed, "{plain:?}");
    assert_eq!(booking.state(), plain.state(), "{booking:?}");
    assert_eq!(
        run_records(&host, booking_correlation),
        run_records(&host, plain_correlation),
        "the same run records"
    );
    assert_eq!(
        readings(&host),
        readings_before,
        "no reading key is written"
    );
    assert_eq!(keys(&host), plain_keys, "the same facts but the book");
    assert_eq!(
        published_plain.1, published_before.1,
        "no book without bookings"
    );
    assert_eq!(
        published_booking.0 - published_plain.0,
        published_plain.0 - published_before.0 + 1,
        "one publication more"
    );
    assert_eq!(
        published_booking.1,
        published_plain.1 + 1,
        "and it is the book's"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// ---- The book's own events, on the manual Runtime clock of the policy instance. ----

/// One host on `root` and its pieces, which a restart reuses.
struct Bench {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    instance: InstanceId,
}

impl Bench {
    fn new() -> Self {
        Self {
            root: TempDir::new().expect("tempdir"),
            clock: Arc::new(ManualRuntimeClock::new(
                POLICY_NOW_UNIX_MS,
                POLICY_NOW_UNIX_MS,
            )),
            instance: instance_id(),
        }
    }

    fn start(&self) -> RuntimeHost {
        RuntimeHost::start(
            config(&self.root).with_runtime_clock(self.clock.clone()),
            Arc::new(FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                self.instance,
                Arc::new(FakeState::default()),
            )),
        )
        .expect("the runtime host")
    }

    fn at(&self, at: u64) -> u64 {
        advance_manual_clock_to(&self.clock, at);
        at
    }
}

// A reading of `key` of the policy instance holding `value`, observed at `at`.
fn policy_reading(key: &str, value: i64, at: u64, snapshot: &str) -> FactRecord {
    FactRecord {
        scope: FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        key: key.to_owned(),
        content: FactContent::Inline {
            value: ContractFactValue::Integer(value),
        },
        observed_at_unix_ms: at,
        expires_at_unix_ms: Some(at + 3_600_000),
        ttl_policy: Some(FactTtlPolicy {
            minimum_ms: 3_600_000,
            maximum_ms: 3_600_000,
            source: FactTtlSource::DetectorContract,
        }),
        confidence_milli: 1_000,
        source_detector: "fixture.reading".to_owned(),
        source_snapshot_id: snapshot.to_owned(),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "c".repeat(64),
        invalidate_on: Vec::new(),
    }
}

fn write_rows(host: &RuntimeHost, subject: &str, rows: &[(&str, ResourceBookRow)]) {
    host.write_resource_book_rows_for_test(
        POLICY_INSTANCE_ALIAS,
        subject,
        rows.iter()
            .map(|(fact_key, row)| ((*fact_key).to_owned(), row.clone()))
            .collect(),
    )
    .expect("the Runtime's write of the book");
}

// The coordinator's rulings of 12-20, ruling 11: the start ends every row in force of the book
// (`restart`, by nothing, its sums and times kept) in one record of its own, and leaves the held
// row as it was.
#[test]
fn book_b2_e3_a_restart_ends_the_rows_in_force() {
    let bench = Bench::new();
    let host = bench.start();
    let at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
    let live = in_force("event-a", 100, at - 10, 0, 30, 1, ("run-1", "run-1"), at);
    let held = held_on(
        &base("event-b", 7, at - 20),
        7,
        ResourceBookEndReason::RunUnbooked,
        Some("run-0"),
        at,
    );
    write_rows(
        &host,
        "run-1",
        &[(KEY_A, live.clone()), (KEY_B, held.clone())],
    );
    host.close().expect("close the first host");

    bench.at(at + 3_600_000);
    let restarted = bench.start();
    assert!(
        restarted
            .fatal_error()
            .expect("read the fatal state")
            .is_none()
    );
    assert_eq!(
        stored_book(&restarted, POLICY_INSTANCE_ALIAS),
        book_of(&[
            (
                KEY_A,
                stopped(
                    &live,
                    ResourceBookState::Ended,
                    ResourceBookEndReason::Restart,
                    None
                )
            ),
            (KEY_B, held),
        ])
    );
    assert_eq!(publications(&restarted).1, 2, "the start wrote one record");
    let record = restarted
        .instance_fact_snapshot(InstanceFactContext {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
            server_id: "fixture-server-a".to_owned(),
            game_id: "fixture-game-a".to_owned(),
        })
        .expect("the instance's facts")
        .records
        .into_iter()
        .find(|record| record.key == RESOURCE_BOOK_FACT_KEY)
        .expect("the book's record");
    assert!(
        record
            .source_snapshot_id
            .starts_with("resource_book:restart:start-"),
        "{}",
        record.source_snapshot_id
    );
    restarted.close().expect("close the restarted host");
}

// A client's pause of the instance takes it over: the row in force on its key's record ends
// (`takeover`, by the pause's request), the held row whose record changed since is held on the new
// record, and the ended row stays. A client's own input ends the row in force as well
// (`outside_input`); its request path calls the same stop.
#[test]
fn book_b2_e4_a_takeover_and_an_input_stop_the_book() {
    let bench = Bench::new();
    let host = bench.start();
    let at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
    let event_a = host
        .publish_fact(policy_reading(
            KEY_A,
            100,
            at,
            "snapshot:book-b2-takeover-a",
        ))
        .expect("the reading of a");
    let event_b = host
        .publish_fact(policy_reading(KEY_B, 12, at, "snapshot:book-b2-takeover-b"))
        .expect("the reading of b");
    let live = in_force(
        &event_text(&event_a),
        100,
        at,
        0,
        30,
        1,
        ("run-1", "run-1"),
        at,
    );
    let old_b = held_on(
        &base("event-b-old", 7, at - 20),
        7,
        ResourceBookEndReason::RunUnbooked,
        Some("run-0"),
        at,
    );
    let ended_c = stopped(
        &in_force("event-c", 40, at - 30, 10, 0, 1, ("run-1", "run-1"), at),
        ResourceBookState::Ended,
        ResourceBookEndReason::MaxRuns,
        Some("run-2"),
    );
    write_rows(
        &host,
        "run-1",
        &[
            (KEY_A, live.clone()),
            (KEY_B, old_b),
            (KEY_C, ended_c.clone()),
        ],
    );

    let paused_at = bench.at(at + 1_000);
    let mut client = TestClient::connect(&host);
    let pause = client.request(RuntimeOperation::PauseScheduling {
        scope: actingcommand_contract::SchedulingPauseScope::Instance {
            instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        pause_reason: actingcommand_contract::SchedulingPauseReason::new("book_b2_takeover")
            .expect("pause reason"),
        drain_timeout_ms: 1_000,
        pause_mode: actingcommand_contract::SchedulingPauseMode::Stand,
        expires_at_unix_ms: None,
    });
    let by = serde_json::to_value(pause.request_id())
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .expect("the pause's request");
    assert_eq!(client.send(&pause).state(), RuntimeReceiptState::Completed);
    let new_b = BookBase {
        event: event_text(&event_b),
        value: Some(12),
        observed_at_unix_ms: at,
        own: false,
    };
    assert_eq!(
        stored_book(&host, POLICY_INSTANCE_ALIAS),
        book_of(&[
            (
                KEY_A,
                stopped(
                    &live,
                    ResourceBookState::Ended,
                    ResourceBookEndReason::Takeover,
                    Some(by.as_str())
                )
            ),
            (
                KEY_B,
                held_on(
                    &new_b,
                    12,
                    ResourceBookEndReason::Takeover,
                    Some(by.as_str()),
                    paused_at
                )
            ),
            (KEY_C, ended_c),
        ])
    );

    write_rows(&host, "run-3", &[(KEY_A, live.clone())]);
    host.stop_resource_book_for_test(
        POLICY_INSTANCE_ALIAS,
        ResourceBookEndReason::OutsideInput,
        "request-input",
    )
    .expect("the input's stop");
    assert_eq!(
        stored_book(&host, POLICY_INSTANCE_ALIAS).row(KEY_A),
        Some(&stopped(
            &live,
            ResourceBookState::Ended,
            ResourceBookEndReason::OutsideInput,
            Some("request-input")
        ))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the host");
}
