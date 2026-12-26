// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4a-1 (the owner's plan for v1.0.0; the coordinator's rulings of 12-26, rulings
// 3 and 6; `contracts/resource-readings.md`, "Stopping" and "Reconciliation"): two places where the
// resource book did not say what the store holds, put right before anything reads the book.
//
// - The plan (`crate::resource_booking`): a row that stops while the run's adjustments wrote its key
//   rests on that write, and so does a row stopped before the run; a row that ended `drift` and one
//   no run booked on follow no write; a row based at or before a timeline reset of its key is not
//   compared with a reading after it.
// - End to end, on a manual Runtime clock: the reset read from the timeline of the catalog in force.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock.

use super::gate_522_book_b2::{
    KEY_A, KEY_C, NOW_MS, START_MS, base, book_of, event_text, in_force, plan, policy_reading, run,
    spent, stopped, succeeded, warnings_of, write_rows,
};
use super::gate_522_book_b3::{READ_AT, ReadBench, booked_forty, key_a_catalog_with, reader};
use super::*;
use crate::resource_booking::{BookBase, BookChange, BookRule, KeyTrail, RunBooking, TrailRoot};
use actingcommand_contract::{
    ResourceAdjustmentDirection, ResourceBookEndReason, ResourceBookRow, ResourceBookState,
    ResourceBookWrite,
};
use serde_json::{Value, json};

// `booking`, its run's adjustments having written `last_event` of `fact_key` over the record
// `replaced`, 5 less.
fn adjusting(
    mut booking: RunBooking,
    fact_key: &str,
    replaced: &str,
    last_event: &str,
) -> RunBooking {
    booking.adjusts.insert(fact_key.to_owned());
    booking.trails.insert(
        fact_key.to_owned(),
        KeyTrail {
            root: TrailRoot::PreRun(replaced.to_owned()),
            changes: vec![BookChange {
                at_unix_ms: NOW_MS - 3,
                direction: ResourceAdjustmentDirection::Consume,
                amount: 5,
            }],
            last_event: last_event.to_owned(),
        },
    );
    booking
}

// The record of an adjustment's write: no real reading.
fn write(event: &str, value: i64) -> BookBase {
    BookBase {
        reading: false,
        ..base(event, value, NOW_MS - 3)
    }
}

// `row` resting on `event`, nothing else of it changed.
fn resting_on(row: &ResourceBookRow, event: &str) -> ResourceBookRow {
    ResourceBookRow {
        base_event: event.to_owned(),
        ..row.clone()
    }
}

// The coordinator's rulings of 12-26, ruling 3. An adjustment writes the key from its record alone,
// so its write holds nothing the row booked: 100 read and 30 booked, the write says 95. However a
// run that wrote the key stops the row (a failure after the write, a key its catalog task changes, a
// run of no catalog task, past `max_runs`, an underflow), the row rests on that write, its sums as
// they were. A row stopped before the run, by a run or by anything else, goes with each later
// write too, whether that run succeeds or fails, and keeps its reason and what ended it; a write
// over another record leaves it. The write that only moved a row is named by the row's reason; one
// that booked another key is `booked`.
#[test]
fn book_b4a_p1_a_stopped_row_rests_on_the_write_that_replaced_its_record() {
    let live = in_force(
        "event-a",
        100,
        START_MS + 10,
        0,
        30,
        2,
        ("run-1", "run-2"),
        NOW_MS - 9,
    );
    let bases = [(KEY_A, write("event-w", 95))];
    let mut of_catalog = run("run-3", Some("done"), Vec::new(), &[]);
    of_catalog.catalog = BTreeSet::from([KEY_A.to_owned()]);
    let mut direct = run("run-3", Some("done"), Vec::new(), &[]);
    direct.any_key = true;
    let stops = [
        (
            "a failure after the write",
            run("run-3", None, vec![spent(8)], &[NOW_MS - 2]),
            ResourceBookEndReason::RunUnbooked,
        ),
        (
            "a key its catalog task changes",
            of_catalog,
            ResourceBookEndReason::RunUnbooked,
        ),
        (
            "a run of no catalog task",
            direct,
            ResourceBookEndReason::RunUnbooked,
        ),
        (
            "past max_runs",
            run("run-3", Some("done"), vec![spent(2)], &[NOW_MS - 2]),
            ResourceBookEndReason::MaxRuns,
        ),
        (
            "an underflow",
            run(
                "run-3",
                Some("done"),
                vec![spent(8)],
                &[NOW_MS - 2, NOW_MS - 1, NOW_MS],
            ),
            ResourceBookEndReason::Underflow,
        ),
    ];
    for (case, booking, reason) in stops {
        let mut book = book_of(&[(KEY_A, live.clone())]);
        let written = plan(
            &mut book,
            &adjusting(booking, KEY_A, "event-a", "event-w"),
            &bases,
        )
        .unwrap_or_else(|| panic!("{case}"));
        assert_eq!(
            written.write,
            Some(ResourceBookWrite::Stopped(reason)),
            "{case}"
        );
        assert_eq!(
            book.row(KEY_A),
            Some(&stopped(
                &resting_on(&live, "event-w"),
                ResourceBookState::Ended,
                reason,
                Some("run-3")
            )),
            "{case}"
        );
    }

    for (reason, by) in [
        (ResourceBookEndReason::RunUnbooked, Some("run-2")),
        (ResourceBookEndReason::MaxRuns, Some("run-2")),
        (ResourceBookEndReason::Underflow, Some("run-2")),
        (ResourceBookEndReason::Takeover, Some("request-1")),
        (ResourceBookEndReason::OutsideInput, Some("request-1")),
        (ResourceBookEndReason::Restart, None),
    ] {
        let ended = stopped(&live, ResourceBookState::Ended, reason, by);
        for outcome_key in [Some("other"), None] {
            let later = |run_id: &str, replaced: &str, last_event: &str| {
                adjusting(
                    run(run_id, outcome_key, Vec::new(), &[]),
                    KEY_A,
                    replaced,
                    last_event,
                )
            };
            let mut book = book_of(&[(KEY_A, ended.clone())]);
            let written = plan(&mut book, &later("run-4", "event-a", "event-w"), &bases)
                .unwrap_or_else(|| panic!("{reason:?}, {outcome_key:?}"));
            assert_eq!(written.write, Some(ResourceBookWrite::Stopped(reason)));
            assert!(written.underflows.is_empty() && written.unwritten.is_empty());
            assert_eq!(
                book.row(KEY_A),
                Some(&resting_on(&ended, "event-w")),
                "{reason:?}, {outcome_key:?}"
            );
            plan(
                &mut book,
                &later("run-5", "event-w", "event-w2"),
                &[(KEY_A, write("event-w2", 90))],
            )
            .unwrap_or_else(|| panic!("{reason:?}, {outcome_key:?}: the next write"));
            assert_eq!(book.row(KEY_A), Some(&resting_on(&ended, "event-w2")));
            assert_eq!(
                plan(
                    &mut book,
                    &later("run-6", "event-r", "event-w3"),
                    &[(KEY_A, write("event-w3", 80))]
                ),
                None,
                "{reason:?}, {outcome_key:?}: a write over another record"
            );
            assert_eq!(book.row(KEY_A), Some(&resting_on(&ended, "event-w2")));
        }
    }

    // One write that books a key and moves the stopped row of another.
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
    let mut book = book_of(&[(KEY_A, live), (KEY_C, ended_c.clone())]);
    let written = plan(
        &mut book,
        &adjusting(
            run("run-3", Some("done"), vec![spent(8)], &[NOW_MS - 2]),
            KEY_C,
            "event-c",
            "event-wc",
        ),
        &[
            (KEY_A, base("event-a", 100, START_MS + 10)),
            (KEY_C, write("event-wc", 35)),
        ],
    )
    .expect("the run books");
    assert_eq!(written.write, Some(ResourceBookWrite::Booked));
    assert_eq!(
        book.row(KEY_A).map(|row| (row.value, row.runs)),
        Some((40, 3))
    );
    assert_eq!(book.row(KEY_C), Some(&resting_on(&ended_c, "event-wc")));
}

// A row that ended `drift` rests on a new real reading, and a row no run booked on (a run's own
// reading kept from opening a row) holds nothing its record does not: an adjustment of either record
// writes a value as good as the record's, so neither row follows it, and nothing is written.
#[test]
fn book_b4a_p2_a_drifted_and_an_empty_row_follow_no_write() {
    let booked = in_force(
        "event-r",
        100,
        START_MS + 10,
        0,
        30,
        2,
        ("run-1", "run-2"),
        NOW_MS - 9,
    );
    let empty = in_force("event-r", 100, START_MS + 10, 0, 0, 0, ("", ""), NOW_MS - 9);
    for (case, row, reason) in [
        ("a drifted row", booked, ResourceBookEndReason::Drift),
        ("an empty row", empty, ResourceBookEndReason::RunUnbooked),
    ] {
        let ended = stopped(&row, ResourceBookState::Ended, reason, Some("run-3"));
        for outcome_key in [Some("other"), None] {
            let mut book = book_of(&[(KEY_A, ended.clone())]);
            assert_eq!(
                plan(
                    &mut book,
                    &adjusting(
                        run("run-4", outcome_key, Vec::new(), &[]),
                        KEY_A,
                        "event-r",
                        "event-w"
                    ),
                    &[(KEY_A, write("event-w", 95))]
                ),
                None,
                "{case}, {outcome_key:?}"
            );
            assert_eq!(book.row(KEY_A), Some(&ended), "{case}, {outcome_key:?}");
        }
    }
}

// The coordinator's rulings of 12-26, ruling 6: 40 booked, 120 read. With no reset of the key, and
// with one a millisecond before the row's base, the reading drifts by 80. With a reset at the very
// millisecond of the base (an evaluation takes the base as gone then) or after it, nothing is
// compared: no drift, and the row is left as for any reading that is not compared.
#[test]
fn book_b4a_p3_a_row_based_before_a_reset_is_not_compared() {
    let based_at = START_MS + 10;
    let live = in_force(
        "event-a",
        100,
        based_at,
        0,
        60,
        2,
        ("run-1", "run-2"),
        NOW_MS - 100,
    );
    for (reset, by) in [
        (None, Some(80)),
        (Some(based_at - 1), Some(80)),
        (Some(based_at), None),
        (Some(based_at + 1), None),
    ] {
        let mut read = reader("run-3", "event-a", "event-r", 120, Some(BookRule::Exact));
        read.resets = reset.map(|at| (KEY_A.to_owned(), at)).into_iter().collect();
        let mut book = book_of(&[(KEY_A, live.clone())]);
        let written = plan(&mut book, &read, &[(KEY_A, base("event-r", 120, READ_AT))]);
        assert_eq!(
            written.map(|written| {
                written
                    .drifts
                    .iter()
                    .map(|drift| drift.by)
                    .collect::<Vec<_>>()
            }),
            by.map(|by| vec![by]),
            "{reset:?}"
        );
        if by.is_none() {
            assert_eq!(book.row(KEY_A), Some(&live), "{reset:?}");
        }
    }
}

// Workflow #522 BOOK-B4a-3 (what BOOK-B4a-1 left open): 100 read, 90 of it booked, and a run that spends
// 30 more before the next reading. With no reset of the key, and with one a millisecond before the
// row's base, the step leaves the range: `underflow`. With a reset at the very millisecond of the
// base or after it, what the row holds is of before the reset and says nothing of what there was to
// spend: no underflow, and the row ends `run_unbooked`, its sums kept. An adjustment's change is not
// booked on such a row either; the row ends on the write. Nor does a row open on such a reading,
// the run's own (which keeps a row that lets no other run open one) or the key's.
#[test]
fn book_b4a_p4_a_run_books_nothing_on_a_reading_a_reset_cleared() {
    let based_at = START_MS + 10;
    let live = in_force(
        "event-a",
        100,
        based_at,
        0,
        90,
        3,
        ("run-1", "run-3"),
        NOW_MS - 100,
    );
    let spending = |reset: Option<u64>| {
        let mut booking = run("run-4", Some("done"), vec![spent(8)], &[NOW_MS - 2]);
        booking.cleared = reset.map(|at| (KEY_A.to_owned(), at)).into_iter().collect();
        booking
    };
    let bases = [(KEY_A, base("event-a", 100, based_at))];
    for (reset, reason, underflows) in [
        (
            None,
            ResourceBookEndReason::Underflow,
            vec![(KEY_A.to_owned(), 3)],
        ),
        (
            Some(based_at - 1),
            ResourceBookEndReason::Underflow,
            vec![(KEY_A.to_owned(), 3)],
        ),
        (
            Some(based_at),
            ResourceBookEndReason::RunUnbooked,
            Vec::new(),
        ),
        (
            Some(based_at + 1),
            ResourceBookEndReason::RunUnbooked,
            Vec::new(),
        ),
    ] {
        let mut book = book_of(&[(KEY_A, live.clone())]);
        let written = plan(&mut book, &spending(reset), &bases)
            .unwrap_or_else(|| panic!("the run's end, {reset:?}"));
        assert_eq!(written.underflows, underflows, "{reset:?}");
        assert_eq!(
            written.write,
            Some(ResourceBookWrite::Stopped(reason)),
            "{reset:?}"
        );
        assert_eq!(
            book.row(KEY_A),
            Some(&stopped(
                &live,
                ResourceBookState::Ended,
                reason,
                Some("run-4")
            )),
            "{reset:?}"
        );
    }

    let cleared = Some(based_at + 1);
    let mut adjusted = adjusting(
        run("run-4", Some("done"), Vec::new(), &[]),
        KEY_A,
        "event-a",
        "event-w",
    );
    adjusted.cleared = spending(cleared).cleared;
    let mut book = book_of(&[(KEY_A, live.clone())]);
    plan(&mut book, &adjusted, &[(KEY_A, write("event-w", 95))]).expect("the adjustment's write");
    assert_eq!(
        book.row(KEY_A),
        Some(&stopped(
            &resting_on(&live, "event-w"),
            ResourceBookState::Ended,
            ResourceBookEndReason::RunUnbooked,
            Some("run-4")
        ))
    );

    let mut empty = book_of(&[]);
    assert_eq!(plan(&mut empty, &spending(cleared), &bases), None);
    assert!(empty.is_empty(), "no row opens on the key's reading");
    let mut own = spending(cleared);
    own.trails.insert(
        KEY_A.to_owned(),
        KeyTrail {
            root: TrailRoot::Reading {
                value: Some(100),
                observed_at_unix_ms: based_at,
            },
            changes: Vec::new(),
            last_event: "event-a".to_owned(),
        },
    );
    plan(&mut empty, &own, &bases).expect("the run's own reading");
    let row = empty.row(KEY_A).expect("the row on the run's own reading");
    assert_eq!(
        (row.state, row.runs, row.value),
        (ResourceBookState::Ended, 0, 100)
    );
}

// The minute of the day of the fixture's reset, ten minutes after the bench's start (noon UTC).
const RESET_MINUTE: u64 = 12 * 60 + 10;
const RESET_AT_UNIX_MS: u64 = POLICY_NOW_UNIX_MS + 600_000;

// The fixture catalog of `resource.neutral_a`, its pool not regenerating, with a daily reset of the
// policy instance's server at `RESET_MINUTE` that clears `resource.`.
fn catalog_with_a_reset() -> CatalogSources {
    let mut sources = key_a_catalog_with(json!({"kind": "none"}));
    let mut timeline: Value =
        serde_json::from_slice(&sources.timeline.bytes).expect("timeline JSON");
    let mut reset = timeline["events"][0].clone();
    reset["id"] = json!("fixture-daily-reset");
    reset["schedule"]["minutes_of_day"] = json!([RESET_MINUTE]);
    reset["invalidates_fact_prefixes"] = json!(["resource."]);
    timeline["events"]
        .as_array_mut()
        .expect("timeline events")
        .push(reset);
    sources.timeline.bytes = serde_json::to_vec_pretty(&timeline).expect("timeline bytes");
    sources
}

// Ruling 6, end to end: the reset is a daily event of the instance's server in the catalog in force,
// at 12:10. A run that reads the key and gains 5 of it a run. At 12:00:01, a second after its row's
// base, it reads 47 where 40 is booked: the latest reset is yesterday's, and it drifts by 7. A row
// based at 12:05 with 70 booked, read as 99 at 12:11, past the reset: no drift, and the reading opens
// its row as any reading does (99, 104 with the run's gain). At 12:12, that row's base past the
// reset, 120 read where 104 is booked drifts by 16.
#[test]
fn book_b4a_e1_a_key_a_timeline_reset_cleared_since_its_base_is_not_compared() {
    let bench = ReadBench::new(&catalog_with_a_reset());
    let both = bench.package("both", true, true);
    let drifted_by = |correlation_id| {
        bench
            .drifts(Some(correlation_id))
            .iter()
            .map(|warning| warning.value("drift_by").cloned())
            .collect::<Vec<_>>()
    };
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
    let (receipt, correlation_id) = bench.run(&both, 47);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(
        drifted_by(correlation_id),
        vec![Some(json!(7))],
        "no reset since the base"
    );

    let at = bench.at(RESET_AT_UNIX_MS - 300_000);
    let event_b = bench
        .host
        .publish_fact(policy_reading(KEY_A, 70, at))
        .expect("a reading of a before the reset");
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
    bench.at(RESET_AT_UNIX_MS + 60_000);
    let (receipt, correlation_id) = bench.run(&both, 99);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert!(
        drifted_by(correlation_id).is_empty(),
        "a reset since the base"
    );
    let row = bench.row();
    assert_eq!(
        (row.state, row.base_value, row.value, row.runs),
        (ResourceBookState::InForce, 99, 104, 1),
        "the reading opens its row"
    );
    assert!(row.base_observed_at_unix_ms > RESET_AT_UNIX_MS);

    bench.at(RESET_AT_UNIX_MS + 120_000);
    let (receipt, correlation_id) = bench.run(&both, 120);
    assert!(succeeded(&receipt), "{receipt:?}");
    assert_eq!(
        drifted_by(correlation_id),
        vec![Some(json!(16))],
        "a base past the reset is compared"
    );
    assert_eq!(bench.drifts(None).len(), 2);
    assert!(warnings_of(&bench.host, "resource_book_unwritten").is_empty());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// Workflow #522 BOOK-B4a-3, end to end: the reset is read from the catalog in force for a run that
// books the key and does not read it. A row based at 12:05 with 70 booked takes the 5 a run gains at
// 12:06 (75). At 12:11, the reset of 12:10 past and the key not read since, the same package's run
// books nothing: the row ends `run_unbooked` at 75, with no warning.
#[test]
fn book_b4a_e2_a_run_after_a_reset_ends_the_row_it_would_have_booked_on() {
    let bench = ReadBench::new(&catalog_with_a_reset());
    let gains = bench.package("gains", false, true);
    let at = bench.at(RESET_AT_UNIX_MS - 300_000);
    let event = bench
        .host
        .publish_fact(policy_reading(KEY_A, 70, at))
        .expect("a reading of a before the reset");
    write_rows(
        &bench.host,
        POLICY_INSTANCE_ALIAS,
        "run-1",
        &[(
            KEY_A,
            in_force(&event_text(&event), 70, at, 0, 0, 1, ("run-1", "run-1"), at),
        )],
    );
    for (run_at, state) in [
        (RESET_AT_UNIX_MS - 240_000, ResourceBookState::InForce),
        (RESET_AT_UNIX_MS + 60_000, ResourceBookState::Ended),
    ] {
        bench.at(run_at);
        let (receipt, _) = bench.run(&gains, 0);
        assert!(succeeded(&receipt), "{receipt:?}");
        let row = bench.row();
        assert_eq!(
            (row.state, row.value, row.runs),
            (state, 75, 2),
            "the run at {run_at}"
        );
    }
    assert_eq!(
        bench.row().end.map(|end| end.reason),
        Some(ResourceBookEndReason::RunUnbooked)
    );
    for code in ["resource_book_underflow", "resource_book_unwritten"] {
        assert!(warnings_of(&bench.host, code).is_empty(), "{code}");
    }
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}
