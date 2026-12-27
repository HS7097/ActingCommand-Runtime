// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B2 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
// `contracts/resource-readings.md`, "Bookings"): what a run's end books on its instance's resource
// book `session.book` and what stops the book.
//
// - The plan of each end (`crate::resource_booking`): a success on a listed outcome books a run
//   (no confirmation still counts one); every other end of the design's table ends the row that
//   rests on the record the key held before the run; a run that failed at its entry changes
//   nothing; `max_runs`; an out-of-range step either side; an adjustment written back and booked
//   on the row in force (rulings 1 and 5); a row opens only on a real reading nothing moved after
//   (rulings 2 and 6), and a run's own reading it may have spent after is blocked (the second fix
//   round's ruling 11); a key its catalog task changes and a run of no catalog task (rulings 3 and
//   12); an event outside a run.
// - End to end, on a manual Runtime clock: a direct run books and a second one goes on; only
//   booked, never used: two hosts run the same package with its bookings and without, and the
//   run's records, its receipt (the terminal's ledger sequence read as its place among the run's
//   records) and the instance's facts read alike to the last member; once more with a package
//   that books nothing and adjusts a key another package's row is in force on, against a host
//   that holds no book (the second fix round's ruling 17); a restart ends the rows of every book
//   the store holds; a client's pause, its `Input`, a Lab operation's input and a resume; a row
//   the book's format cannot take and a book the store refuses leave the run's terminal as it
//   was; a scheduled run's end, through the host's own path, stops the row of a key its catalog
//   task produces; the host's own runs (a startup package, an idle return home) keep the rows a
//   direct run stops (the second fix round's ruling 12); a startup, return-home or prerequisite
//   package that books is refused.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock:
// the Runtime clock is a manual one; the fake device's own frames carry its capture instants.

use super::*;
use crate::resource_booking::{
    BookBase, BookChange, KeyTrail, RunBooking, TrailRoot, book_run, stop_book,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ContainedLabOperationRequest, EventId, LabOperationSelection, LabProjectionHint,
    ObservationFramePlan, RESOURCE_BOOK_FACT_KEY, ResourceAdjustmentDirection, ResourceBook,
    ResourceBookEndReason, ResourceBookRow, ResourceBookRowEnd, ResourceBookState,
    ResourceBookWrite, ResourceBookingDeclaration, RuntimePayload,
};
use actingcommand_runtime_client::{RuntimeChannel, RuntimeClient, RuntimeClientConfig};
use serde_json::{Value, json};

// Workflow #522 BOOK-B3: the gate of reconciliation (`gate_522_book_b3`) takes these fixtures as
// they are.
pub(super) const START_MS: u64 = 1_000_000;
pub(super) const NOW_MS: u64 = 2_000_000;
const HOUR_MS: u64 = 3_600_000;
pub(super) const KEY_A: &str = "resource.neutral_a";
pub(super) const KEY_B: &str = "inventory.neutral_b";
pub(super) const KEY_C: &str = "resource.neutral_c";

pub(super) fn spent(max_runs: u32) -> ResourceBookingDeclaration {
    serde_json::from_value(json!({
        "id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 30,
        "per": {"operation_id": "confirm"}, "on_outcomes": ["done", "empty"],
        "max_runs": max_runs
    }))
    .expect("booking")
}

fn claimed() -> ResourceBookingDeclaration {
    serde_json::from_value(json!({
        "id": "claimed", "fact_key": KEY_B, "direction": "gain", "amount": 5, "per": "run",
        "on_outcomes": ["done"], "max_runs": 4
    }))
    .expect("booking")
}

// A real reading of `value`, observed at `observed_at_unix_ms`, valid for an hour.
pub(super) fn base(event: &str, value: i64, observed_at_unix_ms: u64) -> BookBase {
    BookBase {
        event: event.to_owned(),
        value: Some(value),
        observed_at_unix_ms,
        expires_at_unix_ms: Some(observed_at_unix_ms + HOUR_MS),
        reading: true,
    }
}

// A record that is no real reading: an adjustment's write or a client's publication.
fn written(event: &str, value: i64, observed_at_unix_ms: u64) -> BookBase {
    BookBase {
        reading: false,
        ..base(event, value, observed_at_unix_ms)
    }
}

fn change(at_unix_ms: u64, direction: ResourceAdjustmentDirection, amount: u64) -> BookChange {
    BookChange {
        at_unix_ms,
        direction,
        amount,
    }
}

// A run `run` that ended on `outcome_key` (none: not a success), confirming `confirm` at each of
// `confirmed_at`, with `bookings`; a dispatch of a catalog task that changes nothing else, on an
// instance where nothing moved since the start.
pub(super) fn run(
    run: &str,
    outcome_key: Option<&str>,
    bookings: Vec<ResourceBookingDeclaration>,
    confirmed_at: &[u64],
) -> RunBooking {
    RunBooking {
        run: run.to_owned(),
        outcome_key: outcome_key.map(str::to_owned),
        bookings,
        confirmations: confirmed_at
            .iter()
            .map(|at| (*at, "confirm".to_owned()))
            .collect(),
        quiet_since_unix_ms: START_MS,
        own_quiet_since_unix_ms: START_MS,
        ..RunBooking::default()
    }
}

// A row in force on `base_event` (`base_value`) after `runs` runs booked `gains` and `losses`, the
// first `first` and the latest `last`, the latest at `as_of`.
#[allow(clippy::too_many_arguments)]
pub(super) fn in_force(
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
        regenerated: 0,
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

pub(super) fn stopped(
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

pub(super) fn book_of(rows: &[(&str, ResourceBookRow)]) -> ResourceBook {
    let mut book = ResourceBook::default();
    for (fact_key, row) in rows {
        book.set_row(fact_key, row.clone())
            .expect("a row the format holds");
    }
    book
}

// Plans `run` on `book` with `bases`, at `NOW_MS`.
pub(super) fn plan(
    book: &mut ResourceBook,
    run: &RunBooking,
    bases: &[(&str, BookBase)],
) -> Option<crate::resource_booking::BookWrite> {
    let bases = bases
        .iter()
        .map(|(fact_key, base)| ((*fact_key).to_owned(), base.clone()))
        .collect();
    book_run(book, run, &bases, NOW_MS, false).write
}

// A success on a listed outcome books its run: on a new row on each key's real reading observed
// after everything else moved, each confirmation of `confirm` a loss of 30 and the run a gain of 5
// on its own key; a run with no confirmation still counts one; a second success goes on on the
// rows in force; the declared amounts are never stored. A run that failed at its entry changes
// nothing.
#[test]
fn book_b2_p1_a_success_on_a_listed_outcome_books_a_run() {
    let bases = [
        (KEY_A, base("event-a", 100, START_MS + 10)),
        (KEY_B, base("event-b", 7, START_MS + 20)),
    ];
    let mut book = ResourceBook::default();
    let first = run(
        "run-1",
        Some("done"),
        vec![spent(8), claimed()],
        &[NOW_MS - 50, NOW_MS - 40],
    );
    let written = plan(&mut book, &first, &bases).expect("the run books");
    assert_eq!(written.write, Some(ResourceBookWrite::Booked));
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
    assert_eq!(book, book_of(&[(KEY_A, a1), (KEY_B, b1.clone())]));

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
}

// The coordinator's rulings of 12-20, rulings 2 and 6: a row opens only on a real reading that has
// not expired and was observed after everything else that moved on the instance, while no
// takeover holds it, and on which no row rests yet; otherwise the run books nothing and nothing is
// written. The run's own reading opens one whatever moved before the run. The second fix round's
// ruling 11: a run's own reading it did not book on, of a key it books, gets an ended row that
// keeps it from opening one for a later run; a recognition maintenance package's reading does not.
#[test]
fn book_b2_p7_a_row_opens_only_on_a_quiet_real_reading() {
    let reading = base("event-a", 100, START_MS + 10);
    let booking = || run("run-1", Some("done"), vec![spent(8)], &[NOW_MS - 1]);
    let refused = [
        ("an activity or an input after the reading", {
            let mut moved = booking();
            moved.quiet_since_unix_ms = START_MS + 10;
            (moved, reading.clone())
        }),
        ("a takeover holds the instance", {
            let mut taken = booking();
            taken.quiet_since_unix_ms = u64::MAX;
            (taken, reading.clone())
        }),
        (
            "an adjustment's write or a client's publication",
            (booking(), written("event-a", 100, START_MS + 10)),
        ),
        ("an expired reading", {
            let mut expired = reading.clone();
            expired.expires_at_unix_ms = Some(NOW_MS);
            (booking(), expired)
        }),
    ];
    for (case, (booking, record)) in refused {
        let mut book = ResourceBook::default();
        assert_eq!(
            plan(&mut book, &booking, &[(KEY_A, record)]),
            None,
            "{case}"
        );
        assert!(book.is_empty(), "{case}");
    }
    // A row that rests on the reading, ended, keeps a new row from opening on it.
    let ended = stopped(
        &in_force(
            "event-a",
            100,
            START_MS + 10,
            0,
            30,
            1,
            ("run-0", "run-0"),
            NOW_MS - 9,
        ),
        ResourceBookState::Ended,
        ResourceBookEndReason::MaxRuns,
        Some("run-0"),
    );
    let mut book = book_of(&[(KEY_A, ended.clone())]);
    assert_eq!(
        plan(&mut book, &booking(), &[(KEY_A, reading.clone())]),
        None
    );
    assert_eq!(book.row(KEY_A), Some(&ended));

    // The run's own reading at NOW_MS - 20, after the run began: a row on it, its confirmations
    // before and at it in the reading, the one after it booked; what moved before the run counts
    // nothing against it.
    let mut own = run(
        "run-3",
        Some("done"),
        vec![spent(8)],
        &[NOW_MS - 30, NOW_MS - 20, NOW_MS - 10],
    );
    own.quiet_since_unix_ms = u64::MAX;
    own.trails = BTreeMap::from([(
        KEY_A.to_owned(),
        KeyTrail {
            root: TrailRoot::Reading {
                value: Some(64),
                observed_at_unix_ms: NOW_MS - 20,
            },
            changes: Vec::new(),
            last_event: "event-own".to_owned(),
        },
    )]);
    let mut book = ResourceBook::default();
    plan(
        &mut book,
        &own,
        &[(KEY_A, base("event-own", 64, NOW_MS - 20))],
    )
    .expect("the run books on its own reading");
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
    // Anything that moved after the run began keeps its own reading from opening a row too. The
    // coordinator's rulings of 12-20, the second fix round's ruling 11: the run books the key and
    // may have spent it after its reading, so an ended row on the reading (its last record of the
    // key) is written, and a later run that books the key opens nothing on that reading.
    own.own_quiet_since_unix_ms = NOW_MS - 20;
    let own_reading = [(KEY_A, base("event-own", 64, NOW_MS - 20))];
    let mut book = ResourceBook::default();
    let written = plan(&mut book, &own, &own_reading).expect("the reading is blocked");
    assert_eq!(
        written.write,
        Some(ResourceBookWrite::Stopped(
            ResourceBookEndReason::RunUnbooked
        ))
    );
    let blocked = stopped(
        &in_force("event-own", 64, NOW_MS - 20, 0, 0, 0, ("", ""), NOW_MS),
        ResourceBookState::Ended,
        ResourceBookEndReason::RunUnbooked,
        Some("run-3"),
    );
    assert_eq!(book.row(KEY_A), Some(&blocked));
    assert_eq!(plan(&mut book, &booking(), &own_reading), None);
    assert_eq!(book.row(KEY_A), Some(&blocked));
    // A recognition maintenance package's own reading (it books, adjusts and changes nothing of the
    // key) is not blocked: its reading opens rows as before.
    let mut reader = own.clone();
    reader.bookings = Vec::new();
    let mut book = ResourceBook::default();
    assert_eq!(plan(&mut book, &reader, &own_reading), None);
    assert!(book.is_empty());
}

// Every end of the design's table that books nothing ends the row that rests on the record the key
// held before the run (`run_unbooked`, by the run): a failure, a cancellation, an end by a
// condition, a reading the store refused (each commits a terminal that is no success), a success
// on an outcome a booking does not list, and one whose confirmation could not be counted. A key no
// book holds and no run books is left alone, and so is a row whose record another reading
// replaced.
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
    let ends = [
        ("a failure", None, false),
        ("a cancellation", None, false),
        ("an end by a condition", None, false),
        ("a reading the store refused", None, false),
        ("an outcome a booking does not list", Some("other"), false),
        (
            "a confirmation that could not be counted",
            Some("done"),
            true,
        ),
    ];
    for (end, outcome_key, uncounted) in ends {
        let mut book = book_of(&[(KEY_A, live.clone())]);
        let mut ended = run("run-2", outcome_key, vec![spent(8)], &[NOW_MS - 1]);
        ended.uncounted = uncounted;
        let written = plan(&mut book, &ended, &bases).unwrap_or_else(|| panic!("{end}"));
        assert_eq!(
            written.write,
            Some(ResourceBookWrite::Stopped(
                ResourceBookEndReason::RunUnbooked
            )),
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
    other.adjusts = BTreeSet::from([KEY_C.to_owned()]);
    assert_eq!(
        plan(
            &mut book,
            &other,
            &[(KEY_C, base("event-c", 9, START_MS + 1))]
        ),
        None,
        "a key no book holds and no run books"
    );
    // A newer reading replaced the row's record: the row books nothing more and is left.
    let mut book = book_of(&[(KEY_A, live.clone())]);
    let failed = run("run-2", None, vec![spent(8)], &[]);
    assert_eq!(
        plan(
            &mut book,
            &failed,
            &[(KEY_A, base("event-a2", 90, START_MS + 30))]
        ),
        None
    );
    assert_eq!(book.row(KEY_A), Some(&live));
}

// The row ends without booking the run once the run would pass the fewest `max_runs` of the key's
// bookings (`max_runs`); a change that would take the value out of range at one of its steps,
// below 0 or (the coordinator's rulings of 12-20, ruling 4) past the largest integer, books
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
        Some(ResourceBookWrite::Stopped(ResourceBookEndReason::MaxRuns))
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
            vec![spent(8), gain.clone()],
            &[NOW_MS - 3, NOW_MS - 2],
        ),
        &bases,
    )
    .expect("an end");
    assert_eq!(
        written.write,
        Some(ResourceBookWrite::Stopped(ResourceBookEndReason::Underflow))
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

    // A gain past the largest integer is out of range too, with the same word.
    let top = in_force(
        "event-a",
        i64::MAX - 2,
        START_MS + 10,
        0,
        0,
        1,
        ("run-1", "run-1"),
        NOW_MS - 5,
    );
    let mut book = book_of(&[(KEY_A, top.clone())]);
    let written = plan(
        &mut book,
        &run("run-3", Some("done"), vec![gain], &[]),
        &[(KEY_A, base("event-a", i64::MAX - 2, START_MS + 10))],
    )
    .expect("an end");
    assert_eq!(written.underflows, vec![(KEY_A.to_owned(), 1)]);
    assert_eq!(
        book.row(KEY_A),
        Some(&stopped(
            &top,
            ResourceBookState::Ended,
            ResourceBookEndReason::Underflow,
            Some("run-3")
        ))
    );
}

// The coordinator's rulings of 12-20, rulings 1 and 5: an adjustment writes its key as before; when
// the key's row in force rests on the record it adjusted, its change is booked on the row in its
// order, as a run of the key, whether the run books the key or not, and the row then rests on the
// write, its base the reading it opened on. A failed run whose write was published ends the row,
// which rests on that write (Workflow #522 BOOK-B4a-1): the write holds nothing the row booked.
// The run's own reading followed by its own write opens a row on the reading that rests on the
// write; a run that books nothing of a key it read opens nothing.
#[test]
fn book_b2_p4_an_adjustment_in_force_and_the_run_s_own_reading() {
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
    let trail = KeyTrail {
        root: TrailRoot::PreRun("event-a".to_owned()),
        changes: vec![
            change(NOW_MS - 4, ResourceAdjustmentDirection::Gain, 20),
            change(NOW_MS - 3, ResourceAdjustmentDirection::Consume, 15),
        ],
        last_event: "event-w".to_owned(),
    };
    // The write is the key's record now: 100 + 20 - 15, as without a book.
    let bases = [(KEY_A, written("event-w", 105, NOW_MS - 3))];
    let mut adjusted = run("run-2", Some("other"), Vec::new(), &[]);
    adjusted.adjusts = BTreeSet::from([KEY_A.to_owned()]);
    adjusted.trails = BTreeMap::from([(KEY_A.to_owned(), trail.clone())]);
    let mut book = book_of(&[(KEY_A, live.clone())]);
    let written_book = plan(&mut book, &adjusted, &bases).expect("the run books");
    assert_eq!(written_book.write, Some(ResourceBookWrite::Booked));
    assert_eq!(
        book.row(KEY_A),
        Some(&ResourceBookRow {
            base_event: "event-w".to_owned(),
            ..in_force(
                "event-a",
                100,
                START_MS + 10,
                20,
                45,
                2,
                ("run-1", "run-2"),
                NOW_MS
            )
        })
    );

    // A failure after the write was published: the row on the record before the run ends, on the
    // write that replaced that record, its sums as they were.
    let mut failed = adjusted.clone();
    failed.outcome_key = None;
    let mut book = book_of(&[(KEY_A, live.clone())]);
    plan(&mut book, &failed, &bases).expect("an end");
    assert_eq!(
        book.row(KEY_A),
        Some(&stopped(
            &ResourceBookRow {
                base_event: "event-w".to_owned(),
                ..live.clone()
            },
            ResourceBookState::Ended,
            ResourceBookEndReason::RunUnbooked,
            Some("run-2")
        ))
    );

    // The run read the key at NOW_MS - 20 and wrote 5 less after: a row on the reading, resting on
    // the write, the write's change and the confirmation after the reading booked.
    let mut own = run(
        "run-3",
        Some("done"),
        vec![spent(8)],
        &[NOW_MS - 30, NOW_MS - 10],
    );
    own.trails = BTreeMap::from([(
        KEY_A.to_owned(),
        KeyTrail {
            root: TrailRoot::Reading {
                value: Some(64),
                observed_at_unix_ms: NOW_MS - 20,
            },
            changes: vec![change(NOW_MS - 15, ResourceAdjustmentDirection::Consume, 5)],
            last_event: "event-own-w".to_owned(),
        },
    )]);
    let own_write = BookBase {
        expires_at_unix_ms: Some(NOW_MS - 20 + HOUR_MS),
        ..written("event-own-w", 59, NOW_MS - 15)
    };
    let mut book = book_of(&[(KEY_A, live)]);
    plan(&mut book, &own, &[(KEY_A, own_write.clone())]).expect("the run books");
    assert_eq!(
        book.row(KEY_A),
        Some(&ResourceBookRow {
            base_event: "event-own-w".to_owned(),
            ..in_force(
                "event-own",
                64,
                NOW_MS - 20,
                0,
                35,
                1,
                ("run-3", "run-3"),
                NOW_MS
            )
        })
    );
    // A run that books nothing of the key it read and wrote opens nothing: its reading wins.
    let mut unbooked = own.clone();
    unbooked.bookings = Vec::new();
    let mut book = ResourceBook::default();
    assert_eq!(plan(&mut book, &unbooked, &[(KEY_A, own_write)]), None);
}

// The coordinator's rulings of 12-20, rulings 12 and 3: a key the run's catalog task consumes or
// produces, with no booking of it, ends the row that rests on the record before the run, an
// adjustment of it too (the ended row resting on that adjustment's write, Workflow #522
// BOOK-B4a-1); a run of no catalog task (a client's, the Lab's, the host's own) ends every
// row in force of a key its package does not book, whatever record it rests on, and books the key
// it does.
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
    let stale_c = in_force(
        "event-c",
        40,
        START_MS + 5,
        10,
        0,
        1,
        ("run-1", "run-1"),
        NOW_MS - 9,
    );
    let mut consuming = run("run-2", Some("done"), Vec::new(), &[]);
    consuming.catalog = BTreeSet::from([KEY_A.to_owned()]);
    consuming.trails = BTreeMap::from([(
        KEY_A.to_owned(),
        KeyTrail {
            root: TrailRoot::PreRun("event-a".to_owned()),
            changes: vec![change(NOW_MS - 3, ResourceAdjustmentDirection::Gain, 20)],
            last_event: "event-w".to_owned(),
        },
    )]);
    let mut book = book_of(&[(KEY_A, live.clone()), (KEY_C, stale_c.clone())]);
    let written_book = plan(
        &mut book,
        &consuming,
        &[
            (KEY_A, written("event-w", 120, NOW_MS - 3)),
            (KEY_C, base("event-c2", 55, START_MS + 30)),
        ],
    )
    .expect("the run stops");
    assert_eq!(
        written_book.write,
        Some(ResourceBookWrite::Stopped(
            ResourceBookEndReason::RunUnbooked
        ))
    );
    assert_eq!(
        book,
        book_of(&[
            (
                KEY_A,
                stopped(
                    &ResourceBookRow {
                        base_event: "event-w".to_owned(),
                        ..live.clone()
                    },
                    ResourceBookState::Ended,
                    ResourceBookEndReason::RunUnbooked,
                    Some("run-2")
                )
            ),
            (KEY_C, stale_c.clone()),
        ]),
        "a scheduled run touches no other key"
    );

    // A direct run of a package that books `resource.neutral_a` alone.
    let mut direct = run("run-3", Some("done"), vec![spent(8)], &[NOW_MS - 1]);
    direct.any_key = true;
    let mut book = book_of(&[(KEY_A, live.clone()), (KEY_C, stale_c.clone())]);
    plan(
        &mut book,
        &direct,
        &[
            (KEY_A, base("event-a", 100, START_MS + 10)),
            (KEY_C, base("event-c2", 55, START_MS + 30)),
        ],
    )
    .expect("the run books and stops");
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
                    60,
                    2,
                    ("run-1", "run-3"),
                    NOW_MS
                )
            ),
            (
                KEY_C,
                stopped(
                    &stale_c,
                    ResourceBookState::Ended,
                    ResourceBookEndReason::RunUnbooked,
                    Some("run-3")
                )
            ),
        ])
    );
}

// An event outside a run (a start, a takeover, an input no run sent) ends every row in force with
// its reason, by what did it (nothing for a start), and leaves the held and ended rows; a second
// stop changes nothing.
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
    let held = stopped(
        &in_force("event-b", 7, START_MS + 20, 0, 0, 0, ("", ""), NOW_MS - 9),
        ResourceBookState::Held,
        ResourceBookEndReason::Drift,
        Some("event-b"),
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
    for (reason, by) in [
        (ResourceBookEndReason::Restart, None),
        (ResourceBookEndReason::Takeover, Some("request-1")),
        (ResourceBookEndReason::OutsideInput, Some("request-1")),
    ] {
        let mut book = book_of(&[
            (KEY_A, live.clone()),
            (KEY_B, held.clone()),
            (KEY_C, ended_c.clone()),
        ]);
        assert_eq!(stop_book(&mut book, reason, by), (true, Vec::new()));
        assert_eq!(
            book,
            book_of(&[
                (KEY_A, stopped(&live, ResourceBookState::Ended, reason, by)),
                (KEY_B, held.clone()),
                (KEY_C, ended_c.clone()),
            ]),
            "{reason:?}"
        );
        assert_eq!(stop_book(&mut book, reason, by), (false, Vec::new()));
    }
}

// ---- End to end: direct runs on the fake device, the Runtime clock a manual one. ----

const BOOK_ALIAS: &str = "neutral.instance";
const PACKAGE_ID: &str = "neutral.booking.task";

// A guarded tap `confirm` from `home` to `terminal` (outcome `done`). With `bookings`, it books a
// loss of 30 of `resource.neutral_a` per confirmation of `confirm` and a gain of 5 of
// `inventory.neutral_b` per run; with `adjusts`, `gained` adds the change the terminal page's
// first pixel shows ("+20") to `resource.neutral_c`, which, with `bookings` too, it also books a
// gain of 1 of per run. Every package has one id.
fn booking_package(bookings: bool, adjusts: bool) -> Vec<u8> {
    package_of(bookings, adjusts, true)
}

// The same tap with neither bookings nor adjustments and, without `mapped`, no
// `scheduling_outcome` either: a package the host may run as its own (a startup package maps no
// outcome of a schedule).
fn unmapped_package() -> Vec<u8> {
    package_of(false, false, false)
}

// [`booking_package`], its `scheduling_outcome` left out unless `mapped`.
fn package_of(bookings: bool, adjusts: bool, mapped: bool) -> Vec<u8> {
    let mut task = json!({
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
    if !mapped && let Some(members) = task.as_object_mut() {
        members.remove("scheduling_outcome");
    }
    if bookings {
        task["resource_bookings"] = json!([
            {"id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 30,
             "per": {"operation_id": "confirm"}, "on_outcomes": ["done"], "max_runs": 8},
            {"id": "claimed", "fact_key": KEY_B, "direction": "gain", "amount": 5,
             "per": "run", "on_outcomes": ["done"], "max_runs": 8}
        ]);
    }
    let mut targets = vec![
        json!({"type": "color", "id": "page/home",
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [255, 0, 0]}),
        json!({"type": "color", "id": "page/terminal",
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [0, 0, 255]}),
        json!({"type": "color", "id": "guard/ready",
               "region": {"x": 1, "y": 0, "width": 1, "height": 1}, "expected": [0, 255, 0]}),
    ];
    if adjusts {
        task["resource_adjustments"] = json!([
            {"id": "gained", "fact_key": KEY_C, "operation_id": "confirm",
             "amount": {"target_id": "count/gain", "direction": "gain"}}
        ]);
        if bookings {
            // A booking of the run on the adjusted key: the key is the package's own.
            task["resource_bookings"]
                .as_array_mut()
                .expect("the bookings")
                .push(
                    json!({"id": "kept", "fact_key": KEY_C, "direction": "gain", "amount": 1,
                             "per": "run", "on_outcomes": ["done"], "max_runs": 8}),
                );
        }
        targets.push(json!({
            "type": "ocr", "id": "count/gain",
            "region": {"x": 0, "y": 0, "width": 1, "height": 1},
            "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact", "expected": ["0"],
            "case_sensitive": false, "minimum_confidence": 0.9,
            "model_ref": "PP-OCRv6_medium",
            "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        }));
    }
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": PACKAGE_ID,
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
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": targets
    });
    let pages = json!({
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
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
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

// On the terminal page (blue first pixel) its first pixel reads "+20"; anything else reads "0".
#[derive(Debug, Default)]
struct TerminalGain;

impl VisionProvider for TerminalGain {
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
            "adjustments request execution evidence",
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
        let terminal = request.frame.rgb8_pixels.get(..3) == Some([0_u8, 0, 255].as_slice());
        let text = if terminal { "+20" } else { "0" }.to_owned();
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
                invocation_id: "book-ocr".to_owned(),
                session_id: "book-session".to_owned(),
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

/// One host of the fake device on its own root, on a manual Runtime clock.
struct RunBench {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    host: RuntimeHost,
}

impl RunBench {
    fn new() -> Self {
        Self::configured(|_, config| config)
    }

    // A bench whose host's configuration `configure` changes before it starts, given the bench's
    // root (the instance's startup package, say).
    fn configured(configure: impl FnOnce(&Path, RuntimeHostConfig) -> RuntimeHostConfig) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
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
            configure(root.path(), config(&root).with_runtime_clock(clock.clone())),
            Arc::new(
                FakeProvider::one(BOOK_ALIAS, instance_id(), Arc::clone(&state))
                    .with_vision_provider(Arc::new(TerminalGain)),
            ),
        )
        .expect("runtime host");
        Self {
            root,
            clock,
            state,
            host,
        }
    }

    fn at(&self, at: u64) -> u64 {
        advance_manual_clock_to(&self.clock, at);
        at
    }

    // From now on the fake device stamps each frame at the bench's Runtime clock, each capture a
    // millisecond on (as e12's device does), so a run's frames and the readings published at that
    // clock tell one time: an adjustment's write, observed at its confirmation frame, keeps the
    // expiry of the reading it adjusts. Turned on once the bench's clock was moved for the last
    // time by `at`, since a capture moves it too.
    fn frames_at_the_clock(&self) {
        *self.state.capture_clock.lock().expect("capture clock") = Some(Arc::clone(&self.clock));
        let clock = Arc::clone(&self.clock);
        *self.state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
            move |_capture: usize, _inputs: usize| -> Vec<(usize, [u8; 3])> {
                clock.advance(1);
                Vec::new()
            },
        ));
    }

    // The package written to `name` in the bench's root.
    fn package(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.root.path().join(name);
        fs::write(&path, bytes).expect("write the package");
        path
    }

    // One direct run of the package at `package`, the fake device turning to the terminal page at
    // the next input; its receipt and correlation.
    fn run(&self, package: &Path) -> (RuntimeReceipt, actingcommand_contract::CorrelationId) {
        let inputs = self.state.input_count.load(Ordering::Acquire);
        self.state
            .transition_capture_after_inputs
            .store(inputs + 1, Ordering::Release);
        let mut client = TestClient::connect(&self.host);
        // #71: the run's receipt is waited for with the support's 10 s receipt budget, as
        // `run_directly`'s is; the 2 s of `TestClient::connect` ran out on slow CI runners
        // (`test_receipt_missing`, Idle).
        client.set_receipt_read_timeout();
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

    fn book(&self) -> ResourceBook {
        stored_book(&self.host, BOOK_ALIAS)
    }

    fn record_of(&self, key: &str) -> Option<FactRecord> {
        facts_of(&self.host)
            .into_iter()
            .find(|record| record.key == key)
    }
}

// A real reading of `key` of the run instance holding `value`, observed at `at` and valid for an
// hour, as a recognition maintenance package's run publishes it. Each reading names its own source
// snapshot (the key and the instant): the store refuses one snapshot that names two records
// (`fact_source_snapshot_identity_conflict`, fatal), so a key read again at another instant is
// another snapshot, as another run's frame is.
fn real_reading(key: &str, value: i64, at: u64) -> FactRecord {
    FactRecord {
        scope: FactScope::Instance {
            instance_id: BOOK_ALIAS.to_owned(),
        },
        key: key.to_owned(),
        content: FactContent::Inline {
            value: ContractFactValue::Integer(value),
        },
        observed_at_unix_ms: at,
        expires_at_unix_ms: Some(at + HOUR_MS),
        ttl_policy: Some(FactTtlPolicy {
            minimum_ms: HOUR_MS,
            maximum_ms: HOUR_MS,
            source: FactTtlSource::DetectorContract,
        }),
        confidence_milli: 1_000,
        source_detector: format!(
            "{}refresh/{}",
            actingcommand_contract::RESOURCE_READING_DETECTOR_PREFIX,
            key.replace('.', "_")
        ),
        source_snapshot_id: format!(
            "run:run_fixture/frame:frm_fixture/{}_at_{at}",
            key.replace('.', "_")
        ),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "c".repeat(64),
        invalidate_on: Vec::new(),
    }
}

pub(super) fn event_text(event: &EventId) -> String {
    serde_json::to_value(event)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .expect("an event's text")
}

pub(super) fn stored_book(host: &RuntimeHost, alias: &str) -> ResourceBook {
    match host.resource_book_for_test(alias).expect("the stored book") {
        Some(Ok(book)) => book,
        other => panic!("a book the format reads, got {other:?}"),
    }
}

fn facts_of(host: &RuntimeHost) -> Vec<FactRecord> {
    host.instance_fact_snapshot(InstanceFactContext {
        instance_id: BOOK_ALIAS.to_owned(),
        server_id: "test".to_owned(),
        game_id: "neutral".to_owned(),
    })
    .expect("instance facts")
    .records
}

// The `fact.published` event of the latest record of `key` in the ledger, its text.
fn latest_event_of(host: &RuntimeHost, key: &str) -> String {
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger's records");
    let event = events
        .iter()
        .rev()
        .find(|event| match event.payload() {
            EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                payload.records().any(|record| record.key == key)
            }
            _ => false,
        })
        .expect("a record of the key");
    event_text(event.event_id())
}

// Every record of the ledger, in order: its type, and whether it publishes the book.
fn ledger_kinds(host: &RuntimeHost) -> Vec<(EventType, bool)> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger's records")
        .iter()
        .map(|event| {
            let of_book = match event.payload() {
                EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                    payload
                        .records()
                        .any(|record| record.key == RESOURCE_BOOK_FACT_KEY)
                }
                _ => false,
            };
            (event.event_type(), of_book)
        })
        .collect()
}

// The outcomes of the ledger's `runtime.failed` records whose code is `code`.
pub(super) fn warnings_of(host: &RuntimeHost, code: &str) -> Vec<Outcome> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeFailed),
        ..EventQuery::default()
    })
    .expect("the runtime's failures")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Runtime(RuntimePayload::Failed(failed))
            if failed.outcome().code().as_str() == code =>
        {
            Some(failed.outcome().clone())
        }
        _ => None,
    })
    .collect()
}

// The smallest number read as an instant: what a frame's capture or the clock writes.
const INSTANT_FLOOR: u64 = 1_000_000_000_000;

// `value` with each identifier and digest named by where it first appears in `names` (one that
// names a file too, its extension kept), and masked: each instant, the two parts of a wall-clock
// instant (`secs_since_epoch`, `nanos_since_epoch`), the whole value of each `*_ms` or `*_us`
// member that is a number or an object (a span, or a measured span with its state), a run's
// `task_timing` and `package_load_bytes`. Two hosts that took the same steps read alike, whatever
// identifiers they issued, whenever their frames were captured, however long each step took and
// however their threads met.
fn normalized(value: &Value, names: &mut BTreeMap<String, String>) -> Value {
    match value {
        Value::String(text) => Value::String(normalized_text(text, names)),
        Value::Number(number) if number.as_u64().is_some_and(|n| n >= INSTANT_FLOOR) => {
            Value::String("<instant>".to_owned())
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| normalized(item, names)).collect())
        }
        Value::Object(members) => Value::Object(
            members
                .iter()
                .map(|(member, item)| (member.clone(), normalized_member(member, item, names)))
                .collect(),
        ),
        other => other.clone(),
    }
}

// The member `member` holding `item`, read as [`normalized`] reads it.
fn normalized_member(member: &str, item: &Value, names: &mut BTreeMap<String, String>) -> Value {
    match member {
        "secs_since_epoch" | "nanos_since_epoch" => Value::String("<instant>".to_owned()),
        // The two hosts' packages differ by their declarations alone (in the first pass one books
        // and one does not), so each loads its own number of bytes: a difference the slice makes,
        // not one the run does.
        "package_load_bytes" => Value::String("<package bytes>".to_owned()),
        // A run's timing: besides its spans it says, in words, what the ledger's writer thread was
        // doing when each of the run's records reached it (`TaskTimingWriterObservation`: the
        // command before, and whether that work ended before the send or began after it). That is
        // how two threads met on the real clock, so two hosts that took the same steps differ by
        // it at random; a book changes nothing of it (`gate_live_view_s2` leaves it out alike).
        "task_timing" => Value::String("<task timing>".to_owned()),
        _ if (member.ends_with("_ms") || member.ends_with("_us"))
            && (item.is_number() || item.is_object()) =>
        {
            Value::String("<ms>".to_owned())
        }
        _ => normalized(item, names),
    }
}

fn normalized_text(text: &str, names: &mut BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut token = String::new();
    for letter in text.chars() {
        if letter == ':' || letter == '/' {
            out.push_str(&name_of(&token, names));
            token.clear();
            out.push(letter);
        } else {
            token.push(letter);
        }
    }
    out.push_str(&name_of(&token, names));
    out
}

// An identifier the host issued or a digest: eight or more hexadecimal digits, alone or after a
// lowercase kind and `_` (`run_…`, `artifact_…`).
fn opaque(token: &str) -> bool {
    let hex = |part: &str| part.len() >= 8 && part.chars().all(|letter| letter.is_ascii_hexdigit());
    hex(token)
        || token.split_once('_').is_some_and(|(kind, rest)| {
            !kind.is_empty() && kind.chars().all(|letter| letter.is_ascii_lowercase()) && hex(rest)
        })
}

fn name_of(token: &str, names: &mut BTreeMap<String, String>) -> String {
    // An identifier that names a file (an artifact's object key, `artifact_….png`): the identifier
    // is named as anywhere else and its extension kept.
    if let Some((stem, extension)) = token.rsplit_once('.')
        && opaque(stem)
        && !extension.is_empty()
        && extension
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric())
    {
        return format!("{}.{extension}", name_of(stem, names));
    }
    if !opaque(token) {
        return token.to_owned();
    }
    let next = names.len();
    names
        .entry(token.to_owned())
        .or_insert_with(|| format!("<{next}>"))
        .clone()
}

// What a run left to compare: its records (each one's type, severity, origin, links and payload),
// its receipt, and the instance's facts but the book, each read alike by `normalized`. The
// coordinator's rulings of 12-20, ruling 17: the receipt's terminal names its record by its place
// among the run's records instead of its ledger sequence (a book written before the terminal moves
// that sequence on, and only that); every other sequence is compared as it is.
fn run_content(
    bench: &RunBench,
    receipt: &RuntimeReceipt,
    correlation_id: actingcommand_contract::CorrelationId,
) -> Value {
    let mut names = BTreeMap::new();
    let mut client = TestClient::connect(&bench.host);
    client.set_receipt_read_timeout();
    let events = projected_events(
        &mut client,
        EventQuery {
            correlation_id: Some(correlation_id),
            ..EventQuery::default()
        },
    );
    let mut receipt = serde_json::to_value(receipt).expect("receipt JSON");
    if let Some(terminal) = receipt.get_mut("terminal").and_then(Value::as_object_mut) {
        let event_id = terminal.get("event_id").cloned();
        let place = events
            .iter()
            .position(|event| serde_json::to_value(event.event_id).ok() == event_id)
            .expect("the terminal among the run's records");
        assert!(
            terminal.remove("sequence").is_some(),
            "the terminal's sequence"
        );
        terminal.insert("place_in_run".to_owned(), json!(place));
    }
    let records = events
        .iter()
        .map(|event| {
            json!({
                "event_type": event.event_type,
                "severity": event.severity,
                "origin": event.origin,
                "links": event.links,
                "payload": event.payload,
            })
        })
        .collect::<Vec<_>>();
    let facts = facts_of(&bench.host)
        .into_iter()
        .filter(|record| record.key != RESOURCE_BOOK_FACT_KEY)
        .collect::<Vec<_>>();
    let content = json!({
        "records": records,
        "receipt": receipt,
        "facts": serde_json::to_value(&facts).expect("facts JSON"),
    });
    // Each host has a root of its own: a path under it reads as one under `<root>`.
    let root = bench.root.path().display().to_string();
    let text = serde_json::to_string(&content)
        .expect("content JSON")
        .replace(&root.replace('\\', "\\\\"), "<root>")
        .replace(&root.replace('\\', "/"), "<root>");
    normalized(
        &serde_json::from_str(&text).expect("content JSON"),
        &mut names,
    )
}

// A direct run that succeeded on `done` books on new rows of its keys, each resting on a real
// reading nothing moved after (its fact.published event): a loss of 30 for its one confirmation
// and a gain of 5 for the run; the readings stay as they were and the book's record names the run.
// A second run goes on on the same rows; the book is one record per run that booked. Rulings 2 and
// 6, end to end: the first run of a package that books brings books into use and opens nothing on
// a reading from before; a reading that another run began after opens nothing either.
#[test]
fn book_b2_e1_a_run_that_succeeded_books_its_changes() {
    let bench = RunBench::new();
    let package = bench.package("booking.zip", &booking_package(true, false));
    let plain = bench.package("plain.zip", &booking_package(false, false));
    let at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
    let publish = |at: u64| {
        (
            bench
                .host
                .publish_fact(real_reading(KEY_A, 100, at))
                .expect("publish the reading of a"),
            bench
                .host
                .publish_fact(real_reading(KEY_B, 7, at))
                .expect("publish the reading of b"),
        )
    };
    publish(at);
    bench.at(at + 1_000);
    let (receipt, _) = bench.run(&package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(
        bench
            .host
            .resource_book_for_test(BOOK_ALIAS)
            .expect("the stored book"),
        None,
        "a reading from before books came into use opens nothing"
    );
    bench.at(at + 2_000);
    publish(at + 2_000);
    bench.at(at + 2_500);
    let (receipt, _) = bench.run(&plain);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    bench.at(at + 3_000);
    let (receipt, _) = bench.run(&package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(
        bench
            .host
            .resource_book_for_test(BOOK_ALIAS)
            .expect("the stored book"),
        None,
        "a reading another run began after opens nothing"
    );

    bench.at(at + 4_000);
    let (event_a, event_b) = publish(at + 4_000);
    let (a_before, b_before) = (
        bench.record_of(KEY_A).expect("a"),
        bench.record_of(KEY_B).expect("b"),
    );
    bench.at(at + 5_000);
    let (receipt, _) = bench.run(&package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "the run's outcome: {:?}; the Runtime's fatal error: {:?}",
        receipt.outcome(),
        bench.host.fatal_error()
    );
    let book = bench.book();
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
    assert_eq!(row_a.as_of_unix_ms, at + 5_000, "the Runtime clock");
    let run_name = row_a.last_run.clone().expect("the run");
    assert!(run_name.starts_with("run_"), "{run_name}");
    assert_eq!(row_a.first_run.as_deref(), Some(run_name.as_str()));
    assert_eq!(row_b.last_run.as_deref(), Some(run_name.as_str()));
    let record = bench
        .record_of(RESOURCE_BOOK_FACT_KEY)
        .expect("the book's record");
    assert_eq!(
        record.source_snapshot_id,
        format!("resource_book:booked:{run_name}")
    );
    assert_eq!(bench.record_of(KEY_A), Some(a_before), "the reading stays");
    assert_eq!(bench.record_of(KEY_B), Some(b_before), "the reading stays");

    bench.at(at + 6_000);
    let (receipt, _) = bench.run(&package);
    assert_eq!(receipt.state(), RuntimeReceiptState::Completed);
    let book = bench.book();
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
    assert_eq!(
        ledger_kinds(&bench.host)
            .iter()
            .filter(|(_, of_book)| *of_book)
            .count(),
        2,
        "one record of the book per run"
    );
    assert!(warnings_of(&bench.host, "resource_book_unwritten").is_empty());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// Only booked, never used (the coordinator's rulings of 12-20, rulings 5, 9 and 17): two hosts take
// the same steps and run the same package, one with its bookings and one without. The run's records
// (type, severity, origin, links and payload of each), its receipt (its terminal by its place among
// the run's records) and the instance's facts but the book read alike to the last member; the
// ledgers differ only by the book's records. Once more as the first review's item 1 put it: a
// package that books nothing adjusts `resource.neutral_c` on two hosts, one whose instance holds a
// row in force on that key that another package opened, one whose instance holds no book at all
// (its one book record is another instance's, so both ledgers are as long before the run). The run
// reads, writes and records alike on both (the key written back as the reading + 20); on the one
// with the row, the run of no catalog task stops it (ruling 10), its sums as they were, the row
// resting on the run's write of the key (Workflow #522 BOOK-B4a-1). Both
// hosts' devices stamp the runs' frames at their manual Runtime clocks (`frames_at_the_clock`).
#[test]
fn book_b2_e2_only_booked_never_used() {
    const OTHER_ALIAS: &str = "neutral.other";
    for adjusts in [false, true] {
        let plain = RunBench::new();
        let booking = RunBench::new();
        let mut rested_on = None;
        let mut earlier_row = None;
        for (bench, with_book) in [(&plain, false), (&booking, true)] {
            // Books in use on both hosts from before the readings, as after a start that found
            // one: the plain host's run reads that its instance holds none.
            bench
                .host
                .begin_book_use_for_test(bench.at(POLICY_NOW_UNIX_MS + 30_000))
                .expect("books in use");
            let at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
            let mut event_c = None;
            for (key, value) in [(KEY_A, 100), (KEY_B, 7), (KEY_C, 40)] {
                let event = bench
                    .host
                    .publish_fact(real_reading(key, value, at))
                    .expect("publish a reading");
                if key == KEY_C {
                    event_c = Some(event_text(&event));
                }
            }
            if adjusts {
                // A row in force on the reading of `resource.neutral_c` that another package
                // opened: on the run's instance where it has the row, on another one where the
                // run's instance holds no book.
                let event_c = event_c.expect("the reading of c");
                let row = in_force(
                    &event_c,
                    40,
                    at,
                    0,
                    0,
                    1,
                    ("run-earlier", "run-earlier"),
                    at,
                );
                bench
                    .host
                    .write_resource_book_rows_for_test(
                        if with_book { BOOK_ALIAS } else { OTHER_ALIAS },
                        "run-earlier",
                        vec![(KEY_C.to_owned(), row.clone())],
                    )
                    .expect("the earlier run's book");
                if with_book {
                    rested_on = Some(event_c);
                    earlier_row = Some(row);
                }
            }
            bench.at(at + 1_000);
            bench.frames_at_the_clock();
        }
        // The first pass: the same package with its bookings and without. The second: one package
        // that books nothing and adjusts, on both hosts.
        let plain_package = plain.package("task.zip", &booking_package(false, adjusts));
        let booking_package_path = booking.package("task.zip", &booking_package(!adjusts, adjusts));
        let before_plain = ledger_kinds(&plain.host);
        let before_booking = ledger_kinds(&booking.host);
        let (plain_receipt, plain_run) = plain.run(&plain_package);
        let (booking_receipt, booking_run) = booking.run(&booking_package_path);
        assert_eq!(
            plain_receipt.state(),
            RuntimeReceiptState::Completed,
            "adjusts {adjusts}: {plain_receipt:?}"
        );
        assert_eq!(
            run_content(&booking, &booking_receipt, booking_run),
            run_content(&plain, &plain_receipt, plain_run),
            "adjusts {adjusts}: the same records, receipt and facts"
        );
        let added = |before: &[(EventType, bool)], after: Vec<(EventType, bool)>| {
            after[before.len()..].to_vec()
        };
        let plain_added = added(before_plain.as_slice(), ledger_kinds(&plain.host));
        let booking_added = added(before_booking.as_slice(), ledger_kinds(&booking.host));
        assert!(
            plain_added.iter().all(|(_, of_book)| !of_book),
            "no book without bookings"
        );
        assert_eq!(
            booking_added
                .iter()
                .filter(|(_, of_book)| !of_book)
                .collect::<Vec<_>>(),
            plain_added.iter().collect::<Vec<_>>(),
            "adjusts {adjusts}: the same records but the book's"
        );
        assert_eq!(
            booking_added.iter().filter(|(_, of_book)| *of_book).count(),
            1,
            "adjusts {adjusts}: one record of the book"
        );
        let book = booking.book();
        if adjusts {
            let written = booking.record_of(KEY_C).expect("the write of c");
            assert_eq!(
                written.content,
                FactContent::Inline {
                    value: ContractFactValue::Integer(60)
                },
                "the adjustment writes the key as before"
            );
            assert_eq!(
                plain.record_of(KEY_C).map(|record| record.content),
                Some(written.content)
            );
            assert!(
                plain
                    .host
                    .resource_book_for_test(BOOK_ALIAS)
                    .expect("the plain instance's book")
                    .is_none(),
                "the plain host's instance holds no book"
            );
            let row_c = book.row(KEY_C).expect("the row of c");
            let earlier = earlier_row.as_ref().expect("the earlier row");
            assert_eq!(row_c.state, ResourceBookState::Ended);
            assert_eq!(
                row_c.end.as_ref().map(|end| end.reason),
                Some(ResourceBookEndReason::RunUnbooked),
                "a run of no catalog task stops the row of a key it does not book"
            );
            assert_eq!(
                (row_c.gains, row_c.value, row_c.runs),
                (earlier.gains, earlier.value, earlier.runs),
                "nothing of the run is booked"
            );
            let write = latest_event_of(&booking.host, KEY_C);
            assert_ne!(
                Some(write.as_str()),
                rested_on.as_deref(),
                "the run wrote the key"
            );
            assert_eq!(
                row_c.base_event, write,
                "the stopped row rests on the run's write of the key"
            );
            assert!(book.row(KEY_A).is_none());
        } else {
            assert_eq!(
                book.row(KEY_A).map(|row| (row.losses, row.runs)),
                Some((30, 1))
            );
        }
        for bench in [&plain, &booking] {
            assert!(warnings_of(&bench.host, "resource_book_unwritten").is_empty());
            assert!(bench.host.fatal_error().expect("runtime health").is_none());
        }
        plain.host.close().expect("close the plain host");
        booking.host.close().expect("close the booking host");
    }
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

// A real reading of `key` of the policy instance holding `value`, observed at `at`.
pub(super) fn policy_reading(key: &str, value: i64, at: u64) -> FactRecord {
    FactRecord {
        scope: FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        ..real_reading(key, value, at)
    }
}

pub(super) fn write_rows(
    host: &RuntimeHost,
    alias: &str,
    subject: &str,
    rows: &[(&str, ResourceBookRow)],
) {
    host.write_resource_book_rows_for_test(
        alias,
        subject,
        rows.iter()
            .map(|(fact_key, row)| ((*fact_key).to_owned(), row.clone()))
            .collect(),
    )
    .expect("the Runtime's write of the book");
}

// The coordinator's rulings of 12-20, rulings 7 and 11: the start ends every row in force of every
// book the store holds (`restart`, by nothing, its sums and times kept), the book of an instance
// no device registers at this start too, in one record of its own each, and leaves the held row
// as it was.
#[test]
fn book_b2_e3_a_restart_ends_the_rows_in_force() {
    const UNATTACHED: &str = "neutral.unattached";
    let bench = Bench::new();
    let host = bench.start();
    let at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
    let live = in_force("event-a", 100, at - 10, 0, 30, 1, ("run-1", "run-1"), at);
    let held = stopped(
        &in_force("event-b", 7, at - 20, 0, 0, 0, ("", ""), at),
        ResourceBookState::Held,
        ResourceBookEndReason::Drift,
        Some("event-b"),
    );
    write_rows(
        &host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(KEY_A, live.clone()), (KEY_B, held.clone())],
    );
    write_rows(&host, UNATTACHED, "run-2", &[(KEY_C, live.clone())]);
    host.close().expect("close the first host");

    bench.at(at + HOUR_MS);
    let restarted = bench.start();
    assert!(
        restarted
            .fatal_error()
            .expect("read the fatal state")
            .is_none()
    );
    let restarted_row = stopped(
        &live,
        ResourceBookState::Ended,
        ResourceBookEndReason::Restart,
        None,
    );
    assert_eq!(
        stored_book(&restarted, POLICY_INSTANCE_ALIAS),
        book_of(&[(KEY_A, restarted_row.clone()), (KEY_B, held)])
    );
    assert_eq!(
        stored_book(&restarted, UNATTACHED),
        book_of(&[(KEY_C, restarted_row)]),
        "an instance no device registers"
    );
    assert_eq!(
        ledger_kinds(&restarted)
            .iter()
            .filter(|(_, of_book)| *of_book)
            .count(),
        4,
        "the start wrote one record of each book"
    );
    assert!(
        restarted
            .book_use_since_for_test()
            .expect("book use")
            .is_some()
    );
    assert!(warnings_of(&restarted, "resource_book_unwritten").is_empty());
    restarted.close().expect("close the restarted host");
}

// A client's pause of the instance takes it over: its row in force ends (`takeover`, by the pause's
// request) and the held and ended rows stay; a resume ends the takeover. A client's `Input` that
// reached the device ends the row in force (`outside_input`, by the input's request), through the
// path every input no run sent takes.
#[test]
fn book_b2_e4_a_takeover_and_an_input_stop_the_book() {
    let bench = Bench::new();
    let host = bench.start();
    let at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
    let event_a = host
        .publish_fact(policy_reading(KEY_A, 100, at))
        .expect("the reading of a");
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
    let ended_c = stopped(
        &in_force("event-c", 40, at - 30, 10, 0, 1, ("run-1", "run-1"), at),
        ResourceBookState::Ended,
        ResourceBookEndReason::MaxRuns,
        Some("run-2"),
    );
    write_rows(
        &host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(KEY_A, live.clone()), (KEY_C, ended_c.clone())],
    );

    bench.at(at + 1_000);
    let mut client = TestClient::connect(&host);
    client.set_receipt_read_timeout();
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
    let by = event_text_of(&pause.request_id());
    assert_eq!(client.send(&pause).state(), RuntimeReceiptState::Completed);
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
            (KEY_C, ended_c.clone()),
        ])
    );
    let resume = client.request(RuntimeOperation::ResumeScheduling {
        scope: actingcommand_contract::SchedulingPauseScope::Instance {
            instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        expected: None,
        person_dealt_with: false,
    });
    assert_eq!(client.send(&resume).state(), RuntimeReceiptState::Completed);
    drop(client);

    write_rows(
        &host,
        POLICY_INSTANCE_ALIAS,
        "run-3",
        &[(KEY_A, live.clone())],
    );
    let mut input_client = TestClient::connect(&host);
    input_client.set_receipt_read_timeout();
    let (_, token) = input_client.acquire(POLICY_INSTANCE_ALIAS);
    let input = input_client.request(RuntimeOperation::Input {
        frame: None,
        token: token.clone(),
        action: InputAction::Tap { x: 10, y: 20 },
    });
    let by = event_text_of(&input.request_id());
    assert_eq!(
        input_client.send(&input).state(),
        RuntimeReceiptState::Completed
    );
    assert_eq!(
        stored_book(&host, POLICY_INSTANCE_ALIAS).row(KEY_A),
        Some(&stopped(
            &live,
            ResourceBookState::Ended,
            ResourceBookEndReason::OutsideInput,
            Some(by.as_str())
        ))
    );
    assert!(warnings_of(&host, "resource_book_unwritten").is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(input_client);
    host.close().expect("close the host");
}

fn event_text_of(identifier: &impl serde::Serialize) -> String {
    serde_json::to_value(identifier)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .expect("an identifier's text")
}

// The terminal of the run of `correlation_id`: its result, the outcome key its disposition
// selected, and whether it carries no outcome.
fn terminal_of(
    bench: &RunBench,
    correlation_id: actingcommand_contract::CorrelationId,
) -> (TaskOutcome, Option<String>, bool) {
    let mut client = TestClient::connect(&bench.host);
    client.set_receipt_read_timeout();
    projected_events(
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
    .expect("the run's terminal")
}

// A made-up fact of the run instance, observed at `at`, that fills its own facts.
fn filler(index: usize, at: u64) -> FactRecord {
    FactRecord {
        scope: FactScope::Instance {
            instance_id: BOOK_ALIAS.to_owned(),
        },
        key: format!("session.example.fill_{index:03}"),
        content: FactContent::Inline {
            value: ContractFactValue::Integer(1),
        },
        observed_at_unix_ms: at,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: "detector.fixture".to_owned(),
        source_snapshot_id: format!("snapshot:book-fill-{index:03}"),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "a".repeat(64),
        invalidate_on: Vec::new(),
    }
}

// The coordinator's rulings of 12-20, rulings 5, 8 and 17: a run whose book cannot be written ends
// as it would without a book: its receipt completed and its terminal a success on `done` with no
// outcome; nothing is latched. A book the format cannot take whole (a row past the bound of 256
// keys) keeps what it held, and one Warning `resource_book_unwritten` names each key it could not
// take. The store refusing the book: the instance's own facts at their bound, the instance's first
// book (a new key) is refused `fact_store_capacity_exceeded`, not fatal; no book is stored and one
// Warning `resource_book_unwritten` is caused by that refusal.
#[test]
fn book_b2_e6_a_book_it_cannot_write_leaves_the_terminal_as_it_was() {
    let bench = RunBench::new();
    let package = bench.package("booking.zip", &booking_package(true, false));
    let at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
    // 256 rows ended on keys of their own: the bound of the format, none in force.
    let full = (0..actingcommand_contract::MAX_RESOURCE_BOOK_KEYS)
        .map(|key| {
            (
                format!("resource.neutral_full_{key:03}"),
                stopped(
                    &in_force("event-f", 1, at, 0, 0, 0, ("", ""), at),
                    ResourceBookState::Ended,
                    ResourceBookEndReason::Restart,
                    None,
                ),
            )
        })
        .collect::<Vec<_>>();
    bench
        .host
        .write_resource_book_rows_for_test(BOOK_ALIAS, "run-full", full)
        .expect("a full book");
    let before = bench.book();
    // Readings after books came into use (the full book's write): the run would open their rows.
    let read_at = bench.at(at + 500);
    for (key, value) in [(KEY_A, 100), (KEY_B, 7)] {
        bench
            .host
            .publish_fact(real_reading(key, value, read_at))
            .expect("publish a reading");
    }
    bench.at(at + 1_000);
    let (receipt, correlation_id) = bench.run(&package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(
        terminal_of(&bench, correlation_id),
        (TaskOutcome::Success, Some("done".to_owned()), true)
    );
    assert_eq!(bench.book(), before, "the book keeps what it held");
    let mut keys = warnings_of(&bench.host, "resource_book_unwritten")
        .iter()
        .map(|outcome| outcome.value("fact_key").cloned())
        .collect::<Vec<_>>();
    keys.sort_by_key(|key| key.as_ref().map(ToString::to_string));
    assert_eq!(keys, vec![Some(json!(KEY_B)), Some(json!(KEY_A))]);
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    // The store refuses the book: books in use; a run of the package without its bookings first, so
    // that whatever a run writes of the instance besides the book is there; the readings the run
    // would open its rows on; then the instance's own facts filled until the store refuses one
    // more key.
    let bench = RunBench::new();
    let package = bench.package("booking.zip", &booking_package(true, false));
    let plain = bench.package("plain.zip", &booking_package(false, false));
    bench
        .host
        .begin_book_use_for_test(bench.at(POLICY_NOW_UNIX_MS + 30_000))
        .expect("books in use");
    bench.at(POLICY_NOW_UNIX_MS + 40_000);
    let (receipt, _) = bench.run(&plain);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let read_at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
    for (key, value) in [(KEY_A, 100), (KEY_B, 7)] {
        bench
            .host
            .publish_fact(real_reading(key, value, read_at))
            .expect("publish a reading");
    }
    let refusal = (0..=crate::fact_store::MAX_INSTANCE_FACTS)
        .find_map(|index| bench.host.publish_fact(filler(index, read_at)).err())
        .expect("the instance's bound refuses a key");
    assert_eq!(
        refusal.code(),
        "fact_store_capacity_exceeded",
        "{refusal:?}"
    );
    assert!(!refusal.is_fatal(), "{refusal:?}");
    bench.at(read_at + 1_000);
    let (receipt, correlation_id) = bench.run(&package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(
        terminal_of(&bench, correlation_id),
        (TaskOutcome::Success, Some("done".to_owned()), true)
    );
    assert_eq!(
        bench
            .host
            .resource_book_for_test(BOOK_ALIAS)
            .expect("the stored book"),
        None,
        "the store took no book"
    );
    let warnings = warnings_of(&bench.host, "resource_book_unwritten");
    let [warning] = warnings.as_slice() else {
        panic!("one warning, {warnings:?}");
    };
    assert!(
        warning
            .causes()
            .iter()
            .any(|link| link.outcome().code().as_str() == "fact_store_capacity_exceeded"),
        "{warning:?}"
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// The coordinator's rulings of 12-20, rulings 7 and 17: a Lab operation's input on the instance (a
// `do` of coordinates) is an input no run sent: through the path every such input takes, it ends
// the row in force of the instance's book (`outside_input`, by the operation's request). The host
// runs on a manual Runtime clock.
#[test]
fn book_b2_e7_a_lab_input_stops_the_book() {
    const LAB_ALIAS: &str = "node.a";
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        |_capture: usize, _inputs: usize| -> Vec<(usize, [u8; 3])> {
            vec![(0, [255, 0, 0]), (1, [0, 0, 0])]
        },
    ));
    let host = RuntimeHost::start(
        config(&root).with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0))),
        Arc::new(FakeProvider::one(
            LAB_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let live = in_force("event-a", 100, 1, 0, 30, 1, ("run-1", "run-1"), 1);
    write_rows(&host, LAB_ALIAS, "run-1", &[(KEY_A, live.clone())]);
    let entries = [
        (
            "control.json",
            json!({"game": "neutral", "server": "test", "package_id": "neutral.book_lab",
                   "entry_task_id": "task"}),
        ),
        ("resources/manifest.json", json!({"entry_task_id": "task"})),
        (
            "resources/operations/task/task.json",
            json!({"task_id": "task"}),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            json!({
                "schema_version": "0.7", "game": "neutral", "server": "test",
                "coordinate_space": {"width": 2, "height": 1},
                "defaults": {"color_max_distance": 0.0},
                "targets": [{"type": "color", "id": "page/home",
                             "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                             "expected": [255, 0, 0]}]
            }),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json!({"schema_version": "0.6",
                   "pages": [{"id": "neutral/home", "required": ["page/home"]}]}),
        ),
        (
            "resources/navigation/neutral.test.navigation.json",
            json!({"navigation": []}),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in &entries {
        zip.start_file(*path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(value).expect("JSON"))
            .expect("zip bytes");
    }
    let package = root.path().join("book-lab.zip");
    fs::write(&package, zip.finish().expect("finish zip").into_inner()).expect("write package");
    let client = RuntimeClient::connect(RuntimeClientConfig::new(
        root.path(),
        RuntimeChannel::Lab,
        EventActor::Lab,
        EventSource::Lab,
    ))
    .expect("Lab client");
    let verified = client
        .begin_debug_session()
        .expect("debug session")
        .run_contained_lab_operation(
            LAB_ALIAS,
            ContainedLabOperationRequest {
                package_path: package.to_str().expect("path").to_owned(),
                selection: LabOperationSelection::Coordinates {
                    action: InputAction::Tap { x: 1, y: 0 },
                },
                projection_hint: LabProjectionHint {
                    sequence: None,
                    content_sha256: None,
                },
                after: None,
            },
            ObservationFramePlan::new(1, 1).expect("one frame"),
        )
        .expect("the client verifies the operation");
    let by = event_text_of(&verified.operation().record.prepared.request_id);
    assert_eq!(
        stored_book(&host, LAB_ALIAS).row(KEY_A),
        Some(&stopped(
            &live,
            ResourceBookState::Ended,
            ResourceBookEndReason::OutsideInput,
            Some(by.as_str())
        ))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the host");
}

pub(super) const SCHEDULED_GAME: &str = "fixture-game-a";
pub(super) const SCHEDULED_SERVER: &str = "fixture-server-a";

// A `linear_steps` package of the policy instance's game: one unguarded tap `leave` from `home`
// (red) to `done` (white). It declares no booking.
fn scheduled_package() -> Vec<u8> {
    policy_package("neutral.booking.scheduled", false, false)
}

// The package of [`scheduled_package`] as `package_id`. With `reads`, a reading mark of
// `resource.neutral_a` on `home` (its first pixel read by OCR: "0" on red); with `books`, a booking
// of a gain of 5 of that key per run on `done`; with either, the mapping `done` of `done`.
pub(super) fn policy_package(package_id: &str, reads: bool, books: bool) -> Vec<u8> {
    let got = json!({"id": "got", "fact_key": KEY_A, "direction": "gain", "amount": 5, "per": "run",
                     "on_outcomes": ["done"], "max_runs": 8});
    policy_package_booking(package_id, reads, books.then_some(got))
}

// [`policy_package`] whose one booking is `booking`, when it is given one.
pub(super) fn policy_package_booking(
    package_id: &str,
    reads: bool,
    booking: Option<Value>,
) -> Vec<u8> {
    written_policy_package(policy_package_parts(package_id, reads, booking))
}

/// What a package of the policy instance's game is written from, which a test may change first: its
/// control and task documents, its pack's targets and the names of its pages, each page's own target
/// `page/<name>`.
pub(super) struct PolicyPackageParts {
    pub(super) control: Value,
    pub(super) task: Value,
    pub(super) targets: Vec<Value>,
    pub(super) pages: Vec<&'static str>,
}

// The parts of [`policy_package_booking`].
pub(super) fn policy_package_parts(
    package_id: &str,
    reads: bool,
    booking: Option<Value>,
) -> PolicyPackageParts {
    let space = json!({"width": 2, "height": 1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_id,
        "execution_mode": "linear_steps",
        "game": SCHEDULED_GAME,
        "server": SCHEDULED_SERVER,
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 2_000,
        "timeout_ms": 20_000,
        "max_steps": 1
    });
    let mut task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": SCHEDULED_GAME,
        "server_scope": [SCHEDULED_SERVER],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "done",
        "max_steps": 1,
        "operations": [{"id": "leave", "from": "home", "to": "done",
                        "click": {"kind": "point", "x": 1, "y": 0},
                        "unguarded_trusted_coordinate": true,
                        "expect_after": {"page_id": "done", "timeout_ms": 1_000}}]
    });
    let color = |id: &str, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let mut targets = vec![
        color("page/home", [255, 0, 0]),
        color("page/done", [255, 255, 255]),
    ];
    if reads || booking.is_some() {
        task["scheduling_outcome"] = json!({"mappings": [
            {"outcome_key": "done", "effect": "no_designated_effect", "terminal_pages": ["done"]}
        ]});
    }
    if reads {
        task["resource_readings"] = json!([{
            "id": "read_a", "fact_key": KEY_A, "page_id": "home", "target_id": "count/a",
            "trim": "whitespace_v1", "value": {"type": "unsigned_integer", "min": 0, "max": 100000},
            "minimum_confidence_milli": 900, "valid_for_ms": HOUR_MS
        }]);
        targets.push(json!({
            "type": "ocr", "id": "count/a",
            "region": {"x": 0, "y": 0, "width": 1, "height": 1},
            "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact", "expected": ["0"],
            "case_sensitive": false, "minimum_confidence": 0.9,
            "model_ref": "PP-OCRv6_medium",
            "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        }));
    }
    if let Some(booking) = booking {
        task["resource_bookings"] = json!([booking]);
    }
    PolicyPackageParts {
        control,
        task,
        targets,
        pages: vec!["home", "done"],
    }
}

// The package of `parts`.
pub(super) fn written_policy_package(parts: PolicyPackageParts) -> Vec<u8> {
    let PolicyPackageParts {
        control,
        task,
        targets,
        pages,
    } = parts;
    let pack = json!({
        "schema_version": "0.7",
        "game": SCHEDULED_GAME,
        "server": SCHEDULED_SERVER,
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": targets
    });
    let pages = pages
        .into_iter()
        .map(|id| {
            json!({"id": format!("{SCHEDULED_GAME}/{id}"), "required": [format!("page/{id}")],
                   "optional": [], "forbidden": []})
        })
        .collect::<Vec<_>>();
    let pages = json!({"schema_version": "0.3", "pages": pages});
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, value) in [
        ("control.json".to_owned(), control),
        (
            "resources/manifest.json".to_owned(),
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json".to_owned(), task),
        (
            format!("resources/recognition/{SCHEDULED_GAME}.{SCHEDULED_SERVER}.pack.json"),
            pack,
        ),
        (
            format!("resources/recognition/{SCHEDULED_GAME}.{SCHEDULED_SERVER}.pages.json"),
            pages,
        ),
    ] {
        zip.start_file(name, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

// The fixture catalog whose task `fixture.observe` produces the policy instance's pool read from
// `resource.neutral_a` (a `ledger_fact` pool).
pub(super) fn key_a_catalog() -> CatalogSources {
    let mut sources = policy_sources(1);
    let mut pools: Value = serde_json::from_slice(&sources.pools.bytes).expect("pools JSON");
    pools["pools"][0]["observation"] = json!({"kind": "fact", "fact_key": KEY_A});
    pools["pools"][0]["value_source"] =
        json!({"kind": "ledger_fact", "minimum_confidence_milli": 900});
    sources.pools.bytes = serde_json::to_vec_pretty(&pools).expect("pools bytes");
    sources
}

// A dispatch of `fixture.observe` on the policy instance, evaluated at the Runtime clock's
// `POLICY_NOW_UNIX_MS` with the pool read from the real reading of `resource.neutral_a` the caller
// published (100), and admitted as the scheduler admits it (capacity sampled, its approval
// recorded) with the request of the package at `package`. The pool reads a `ledger_fact`, so the
// evaluation's inputs hold no reading of the pool and no fact of its key: either would be a second
// authority beside the store (`policy_pool_authority_conflict`).
pub(super) fn admitted_key_a_run(
    host: &RuntimeHost,
    package: &Path,
) -> (Box<PolicyRunContext>, ContainedTaskRequest) {
    let mut resources = policy_resources();
    resources.pools.clear();
    let evaluation = host
        .evaluate_policy_cycle_with_test_inputs(
            &policy_facts(),
            &resources,
            EvaluationTime {
                unix_ms: POLICY_NOW_UNIX_MS,
                monotonic_ms: POLICY_NOW_UNIX_MS,
            },
            7,
            PolicyTrigger::FactsChanged,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("a full evaluation");
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == "fixture.observe")
        .unwrap_or_else(|| panic!("a dispatch of the catalog task: {evaluation:#?}"))
        .clone();
    let chain = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the intent's reason chain")
        .clone();
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    record_policy_approval(host, &intent);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &chain, &policy_context(host, &intent), &request)
        .expect("policy admission")
    else {
        panic!("expected one policy run context")
    };
    (context, request)
}

// The procedure binding of `fixture.observe`'s procedure to the package at `package`.
pub(super) fn key_a_manifest(package: &Path) -> ProcedureManifest {
    ProcedureManifest::new([ProcedureBinding::new(
        "procedure.observe",
        "operation.observe",
        vec!["after_observation".to_owned()],
    )
    .expect("procedure binding")
    .with_package_path(package.to_string_lossy())])
    .expect("procedure manifest")
}

// The coordinator's rulings of 12-20, rulings 12 and 17, through the host's own path of a scheduled
// contained task (`run_scheduled_contained_task`, its terminal's end as every scheduled run's): the
// active catalog's task `fixture.observe` produces the instance's pool read from
// `resource.neutral_a`. Evaluated, admitted and run as the scheduler runs it on a manual Runtime
// clock, a run of it whose package books nothing ends the row in force on the key's reading
// (`run_unbooked`, by the run), its sums kept, the catalog read at the run's end; no warning.
#[test]
fn book_b2_e8_a_catalog_task_s_key_stops_its_row() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("scheduled.zip");
    fs::write(&package, scheduled_package()).expect("write the package");
    let state = Arc::new(FakeState::default());
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            vec![(
                0,
                if inputs == 0 {
                    [255, 0, 0]
                } else {
                    [255, 255, 255]
                },
            )]
        },
    ));
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
            .with_procedure_manifest(key_a_manifest(&package)),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(&state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&key_a_catalog())
        .expect("the fixture catalog");
    let event_a = host
        .publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    let live = in_force(
        &event_text(&event_a),
        100,
        POLICY_NOW_UNIX_MS,
        0,
        30,
        1,
        ("run-1", "run-1"),
        POLICY_NOW_UNIX_MS,
    );
    write_rows(
        &host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(KEY_A, live.clone())],
    );

    // The evaluation reads the pool from the key's reading, as the store holds it.
    let (context, request) = admitted_key_a_run(&host, &package);
    let receipt = host
        .run_scheduled_contained_task(&context, &request)
        .expect("the scheduled run");
    host.complete_scheduled_policy_run(&context, &receipt)
        .expect("the run settles");

    let row = stored_book(&host, POLICY_INSTANCE_ALIAS)
        .row(KEY_A)
        .cloned()
        .expect("the row of a");
    let by = row
        .end
        .as_ref()
        .and_then(|end| end.by.clone())
        .expect("the run that ended the row");
    assert!(by.starts_with("run_"), "{by}");
    assert_eq!(
        row,
        stopped(
            &live,
            ResourceBookState::Ended,
            ResourceBookEndReason::RunUnbooked,
            Some(by.as_str())
        ),
        "{receipt:?}"
    );
    assert!(warnings_of(&host, "resource_book_unwritten").is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// ---- The host's own runs (the coordinator's rulings of 12-20, rulings 12 and 17). ----

// A bench whose instance's startup package is `startup` (written in its root).
fn startup_bench(startup: Vec<u8>) -> RunBench {
    RunBench::configured(move |root, config| {
        let path = root.join("startup.zip");
        fs::write(&path, startup).expect("write the startup package");
        config.with_startup_packages(BTreeMap::from([(
            BOOK_ALIAS.to_owned(),
            ContainedTaskRequest::new(path.display().to_string()).expect("startup package"),
        )]))
    })
}

// The bench's startup package run on a key the test holds, as a granted startup claim runs it, the
// device turning to its terminal page at the next input: the run's failure code when it failed.
fn run_startup(bench: &RunBench) -> Result<(), &'static str> {
    let inputs = bench.state.input_count.load(Ordering::Acquire);
    bench
        .state
        .transition_capture_after_inputs
        .store(inputs + 1, Ordering::Release);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let acquire = runtime_request(
        &ids,
        RuntimeOperation::acquire_lease(BOOK_ALIAS, ids.mint_holder_id().expect("holder")),
    );
    let connection = ConnectionId::new(522).expect("connection");
    let granted = bench
        .host
        .process_request_for_test(&acquire, connection)
        .expect("the key's receipt");
    let Some(RuntimeResult::LeaseGranted { token }) = granted.result() else {
        panic!("the key: {granted:?}");
    };
    let token = token.clone();
    bench
        .host
        .run_startup_package_on_key_for_test(BOOK_ALIAS, acquire, token, connection)
        .expect("no Runtime failure")
}

// A row in force on the run instance's book, of no reading of the store.
fn live_row(at: u64) -> ResourceBookRow {
    in_force("event-a", 100, at, 0, 30, 1, ("run-1", "run-1"), at)
}

// The second fix round's ruling 12: a run the host starts itself books nothing and stops nothing.
// With a row in force, the instance's startup package (a package that books nothing) runs on its
// key and completes, and the row is as it was: nothing of the book is written. A direct run of the
// same package submitted by a client stops the row (`run_unbooked`, ruling 3).
#[test]
fn book_b2_e9_a_startup_package_keeps_the_rows_a_direct_run_stops_them() {
    let bench = startup_bench(unmapped_package());
    let at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
    let live = live_row(at);
    write_rows(&bench.host, BOOK_ALIAS, "run-1", &[(KEY_A, live.clone())]);
    let books = ledger_kinds(&bench.host)
        .iter()
        .filter(|(_, of_book)| *of_book)
        .count();
    bench.at(at + 1_000);
    assert_eq!(run_startup(&bench), Ok(()), "the startup package completes");
    assert_eq!(bench.book().row(KEY_A), Some(&live), "the row is as it was");
    assert_eq!(
        ledger_kinds(&bench.host)
            .iter()
            .filter(|(_, of_book)| *of_book)
            .count(),
        books,
        "the host's own run writes nothing of the book"
    );
    assert!(warnings_of(&bench.host, "resource_book_unwritten").is_empty());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    let bench = RunBench::new();
    let package = bench.package("plain.zip", &unmapped_package());
    let at = bench.at(POLICY_NOW_UNIX_MS + 60_000);
    write_rows(&bench.host, BOOK_ALIAS, "run-1", &[(KEY_A, live_row(at))]);
    bench.at(at + 1_000);
    let (receipt, _) = bench.run(&package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let row = bench.book().row(KEY_A).cloned().expect("the row of a");
    assert_eq!(row.state, ResourceBookState::Ended);
    assert_eq!(
        row.end.as_ref().map(|end| end.reason),
        Some(ResourceBookEndReason::RunUnbooked),
        "a client's direct run stops the row"
    );
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// The second fix round's ruling 12: the idle check's rest (`idle.action` `auto`, a gap of the
// return-home tier) runs the return-home package the instance's game declares, a run the host
// starts itself, on a manual Runtime clock (`gate_idle2_auto_host`'s host): with a row in force on
// the instance's book, the rest runs the package and ends, and the row is as it was.
#[test]
fn book_b2_e10_an_idle_return_home_keeps_the_rows() {
    use super::gate_369_s6c::head;
    use super::gate_373_nav3a::{AWAY, MENU, RETURN_HOME, screens};
    use super::gate_idle1p::{NOW_UNIX_MS, X_ALIAS, x_state};
    use super::gate_idle2_auto_host::{
        REST_GAP_MS, admitted, packs, start_auto, x_identity, x_plan_in,
    };
    const GATE_WAIT: Duration = Duration::from_secs(60);
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let x = instance_id();
    let state = x_state();
    screens(&state, vec![AWAY, MENU]);
    let host = start_auto(
        &root,
        &clock,
        x,
        &state,
        Some(packs(root.path(), true)),
        false,
    );
    let live = live_row(NOW_UNIX_MS);
    write_rows(&host, X_ALIAS, "run-1", &[(KEY_A, live.clone())]);
    let before = head(&host);
    host.check_idle_instances_with_identities_for_test(
        &x_plan_in(NOW_UNIX_MS, REST_GAP_MS),
        &x_identity(),
    )
    .expect("the idle check");
    assert_eq!(
        host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest ended"
    );
    assert!(
        admitted(&host, before, RETURN_HOME),
        "the rest ran the return-home package"
    );
    assert_eq!(
        stored_book(&host, X_ALIAS).row(KEY_A),
        Some(&live),
        "the row is as it was"
    );
    assert!(warnings_of(&host, "resource_book_unwritten").is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// The task file of the package in `directory` maps its page `page` (no designated operation, which
// a layer is allowed and has ignored) and, with `bookings`, books one unit of `resource.neutral_a`
// a run on that outcome.
fn map_layer(directory: &Path, page: &str, bookings: bool) {
    let path = directory.join("resources/operations/task/task.json");
    let mut task: Value =
        serde_json::from_slice(&fs::read(&path).expect("read the task")).expect("task JSON");
    task["scheduling_outcome"] = json!({"mappings": [
        {"outcome_key": "layer_done", "effect": "no_designated_effect", "terminal_pages": [page]}
    ]});
    if bookings {
        task["resource_bookings"] = json!([
            {"id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 1,
             "per": "run", "on_outcomes": ["layer_done"], "max_runs": 1}
        ]);
    }
    fs::write(&path, serde_json::to_vec_pretty(&task).expect("task JSON")).expect("write the task");
}

// A host of the NAV-3a fixtures (`gate_373_nav3a`: the first pixel is the screen) over the
// standard-pack root `root`, on the Runtime's own clock, as `gate_373_nav3a::start` runs the same
// fixtures. #71: this host had a manual clock that nothing moved while a layered run was under
// way, and twice in CI the first layered run that completes did not answer within the support's
// 10 s (`test_receipt_missing`, Idle), at that same run both times; a wait bounded by a clock
// that stands still cannot end. Nothing e11 asserts of these runs is a time.
fn layer_host(temp: &TempDir, state: &Arc<FakeState>, root: PathBuf) -> RuntimeHost {
    state.physical_task_geometry.store(true, Ordering::Release);
    RuntimeHost::start(
        config(temp).with_standard_packs_root(Some(root)),
        Arc::new(FakeProvider::one(
            BOOK_ALIAS,
            instance_id(),
            Arc::clone(state),
        )),
    )
    .expect("runtime host")
}

// A direct run of the package at `package` on the instance `alias`: its receipt.
fn run_directly(host: &RuntimeHost, alias: &str, package: &Path) -> RuntimeReceipt {
    let mut client = TestClient::connect(host);
    client.set_receipt_read_timeout();
    let request = client.request(RuntimeOperation::run_contained_task(
        alias,
        client.ids.mint_holder_id().expect("holder"),
        ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
    ));
    client.send(&request)
}

// Whether `receipt` is a run that completed with a success.
pub(super) fn succeeded(receipt: &RuntimeReceipt) -> bool {
    receipt.state() == RuntimeReceiptState::Completed
        && matches!(
            receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        )
}

// Rulings 7 and 17, through the host: a package that books is refused where the host would run it
// as its own run or as a layer, never run with its bookings left unbooked. The instance's startup
// package that books is refused before any input (`contained_task_resource_reading_run_kind_
// unsupported`). The game root's return-home package, taken by a page-graph run that starts away
// from its entry, and a page-graph run's declared prerequisite package: each maps its last page and,
// with bookings, is refused before any input (`contained_task_prerequisite_incompatible`); the same
// package without bookings runs as the layer and the run completes.
#[test]
fn book_b2_e11_a_startup_return_home_or_prerequisite_package_that_books_is_refused() {
    use super::gate_373_nav3a::{
        AWAY, DONE, LEAD, LEAD_STEPS, MAIN, MENU, OPEN, Pack, RETURN_HOME, StandardRoot, route,
        screens,
    };
    const INCOMPATIBLE: &str = "contained_task_prerequisite_incompatible";

    let bench = startup_bench(booking_package(true, false));
    bench.at(POLICY_NOW_UNIX_MS + 60_000);
    assert_eq!(
        run_startup(&bench),
        Err("contained_task_resource_reading_run_kind_unsupported"),
        "a startup package that books"
    );
    assert_eq!(bench.state.input_count.load(Ordering::Acquire), 0);
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    for (layer, bookings) in [
        ("return home", true),
        ("return home", false),
        ("prerequisite", true),
        ("prerequisite", false),
    ] {
        let temp = TempDir::new().expect("tempdir");
        let state = Arc::new(FakeState::default());
        screens(&state, vec![AWAY, MENU, DONE]);
        let mut root = StandardRoot::new(temp.path());
        let package = temp.path().join("main");
        if layer == "return home" {
            let recovery = root.list(RETURN_HOME);
            route(RETURN_HOME, "away", "menu", LEAD_STEPS, None).write(&recovery);
            map_layer(&recovery, "menu", bookings);
            root.return_home(RETURN_HOME);
            Pack {
                package_id: MAIN,
                mode: "navigable_route",
                prerequisite: None,
                entry: json!(["menu"]),
                target: "done",
                operations: OPEN,
            }
            .write(&package);
        } else {
            let lead = root.list(LEAD);
            route(LEAD, "away", "menu", LEAD_STEPS, None).write(&lead);
            map_layer(&lead, "menu", bookings);
            route(MAIN, "menu", "done", OPEN, Some(LEAD)).write(&package);
        }
        root.write_bundle();
        let host = layer_host(&temp, &state, root.root.clone());
        let receipt = run_directly(&host, BOOK_ALIAS, &package);
        let inputs = state.input_count.load(Ordering::Acquire);
        if bookings {
            assert!(!succeeded(&receipt), "{layer}: {receipt:?}");
            assert!(
                format!("{:?}", receipt.outcome()).contains(INCOMPATIBLE),
                "{layer}: {receipt:?}"
            );
            assert_eq!(inputs, 0, "{layer}: no input");
        } else {
            assert!(succeeded(&receipt), "{layer}: {receipt:?}");
            assert_eq!(inputs, 2, "{layer}: the layer's and the run's");
        }
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the host");
    }
}

// The coordinator's rulings of 12-20, ruling 19, end to end on a manual Runtime clock (the fake
// device stamps its frames at that clock, each capture a millisecond on): books in use on the host,
// the policy instance holds no book. A run of the catalog's task `fixture.observe`, whose pool is
// read from `resource.neutral_a`, evaluated, admitted and run as the scheduler runs it, reads the
// key itself (its package's reading mark, published at its end) and taps on after it, booking
// nothing: no book is made. A direct run of a package that books a gain of the key then opens no
// row on that reading and writes no book; once a new real reading of the key is published, the same
// package's next run opens a row on it (100, a gain of 5, one run).
#[test]
fn book_b2_e12_an_unbooked_run_s_own_reading_opens_no_row_where_no_book_is() {
    let root = TempDir::new().expect("tempdir");
    let reading = root.path().join("reading.zip");
    fs::write(
        &reading,
        policy_package("neutral.booking.reading", true, false),
    )
    .expect("write the reading package");
    let booking = root.path().join("booking.zip");
    fs::write(
        &booking,
        policy_package("neutral.booking.gain", false, true),
    )
    .expect("write the booking package");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let state = Arc::new(FakeState::default());
    // A direct run needs a device instance whose display is observed (Workflow #392 DA-A).
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    *state.capture_clock.lock().expect("capture clock") = Some(Arc::clone(&clock));
    // `home` (red) until the input count passes `base`, then `done` (white); `base` is moved to the
    // count before each run, so every run starts on `home`. Each capture moves the clock on.
    let base = Arc::new(AtomicUsize::new(0));
    let (seen, captures_clock) = (Arc::clone(&base), Arc::clone(&clock));
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |_capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            captures_clock.advance(1);
            let home = inputs <= seen.load(Ordering::Acquire);
            vec![(0, if home { [255, 0, 0] } else { [255, 255, 255] })]
        },
    ));
    let next_run = || {
        base.store(state.input_count.load(Ordering::Acquire), Ordering::Release);
    };
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(key_a_manifest(&reading)),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(&state))
                .with_vision_provider(Arc::new(TerminalGain)),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&key_a_catalog())
        .expect("the fixture catalog");
    host.begin_book_use_for_test(POLICY_NOW_UNIX_MS)
        .expect("books in use");
    let no_book = |host: &RuntimeHost| {
        host.resource_book_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the stored book")
            .is_none()
    };
    let reading_of_a = |host: &RuntimeHost| {
        host.instance_fact_snapshot(InstanceFactContext {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
            server_id: SCHEDULED_SERVER.to_owned(),
            game_id: SCHEDULED_GAME.to_owned(),
        })
        .expect("instance facts")
        .records
        .into_iter()
        .find(|record| record.key == KEY_A)
    };

    // The pool's reading the evaluation reads (observed as books came into use, not after, so no
    // row opens on it); the scheduled run reads the key (0 on `home`) and taps on.
    host.publish_fact(policy_reading(KEY_A, 100, POLICY_NOW_UNIX_MS))
        .expect("the reading of a");
    let (context, request) = admitted_key_a_run(&host, &reading);
    next_run();
    let receipt = host
        .run_scheduled_contained_task(&context, &request)
        .expect("the scheduled run");
    host.complete_scheduled_policy_run(&context, &receipt)
        .expect("the run settles");
    let read = reading_of_a(&host).expect("the run's reading of a");
    assert_eq!(
        read.content,
        FactContent::Inline {
            value: ContractFactValue::Integer(0)
        },
        "{receipt:?}"
    );
    assert!(
        read.source_detector
            .starts_with(actingcommand_contract::RESOURCE_READING_DETECTOR_PREFIX),
        "{read:?}"
    );
    assert!(
        no_book(&host),
        "no book is made for a run that books nothing"
    );

    // A run of the package that books: no row on that reading.
    next_run();
    let receipt = run_directly(&host, POLICY_INSTANCE_ALIAS, &booking);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert!(no_book(&host), "no row opens on the unbooked run's reading");

    // A new real reading, five minutes after the run's own (the clock ten minutes on, so it is no
    // reading of the future), then the same package: a row on it.
    clock.advance(600_000);
    let at = read.observed_at_unix_ms + 300_000;
    let event = host
        .publish_fact(policy_reading(KEY_A, 100, at))
        .expect("a new reading of a");
    next_run();
    let receipt = run_directly(&host, POLICY_INSTANCE_ALIAS, &booking);
    assert!(succeeded(&receipt), "{receipt:?}");
    let row = stored_book(&host, POLICY_INSTANCE_ALIAS)
        .row(KEY_A)
        .cloned()
        .expect("the row of a");
    assert_eq!(row.state, ResourceBookState::InForce);
    assert_eq!(row.base_event, event_text(&event));
    assert_eq!(
        (row.base_value, row.gains, row.losses, row.value, row.runs),
        (100, 5, 0, 105, 1)
    );
    assert!(warnings_of(&host, "resource_book_unwritten").is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
