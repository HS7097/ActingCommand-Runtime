// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-2 (the coordinator's rulings of 12-26 on B4b, question 6 and 21:12, G;
// `contracts/resource-readings.md`, "Bookings" and "Reconciliation"): a key that regenerates, booked
// with what came back since its row was last set, and what a reading of it then proves.
//
// - The plan of a run's end: whole periods, up to the capacity, before each change; days of runs
//   lived twice, once as the key really goes (every phase of its period, both ways a period starts)
//   and once as its book says: what the book lets a run spend is never above the truth, no true
//   reading drifts, and one spend counted too few always does where the range is narrow enough to
//   prove; a key of no one rule books as before; what a match in a wide range does not prove.
// - End to end, on a manual Runtime clock: the rule and the run's begin the host reads for a run that
//   books a key it does not read.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock.

use super::gate_522_book_b2::{
    KEY_A, NOW_MS, START_MS, base, book_of, in_force, key_a_catalog, plan, policy_reading, run,
    spent, succeeded, warnings_of,
};
use super::gate_522_book_b3::{ReadBench, reader};
use super::*;
use crate::book_proof::BookProofs;
use crate::resource_booking::{
    BookBase, BookChange, BookRule, KeyTrail, RunBooking, TrailRoot, book_run, drift_of,
    expected_changes, expected_range, match_width, row_state,
};
use actingcommand_contract::{
    ResourceAdjustmentDirection, ResourceBook, ResourceBookEndReason, ResourceBookRow,
    ResourceBookState, ResourceBookingDeclaration,
};
use actingcommand_policy::GivenBookState;
use serde_json::{Value, json};
use std::num::NonZeroU64;

fn regenerating(amount: i64, per_ms: u64, capacity: i64) -> BookRule {
    BookRule::Regenerating {
        amount: amount.unsigned_abs(),
        per_ms: NonZeroU64::new(per_ms).expect("a period"),
        capacity: capacity.unsigned_abs(),
    }
}

// A booking of `amount` of `resource.neutral_a`, `per` a run or a confirmation.
fn declared(id: &str, direction: &str, amount: i64, per: Value) -> ResourceBookingDeclaration {
    serde_json::from_value(json!({
        "id": id, "fact_key": KEY_A, "direction": direction, "amount": amount, "per": per,
        "on_outcomes": ["done"], "max_runs": 1000
    }))
    .expect("booking")
}

// `booking` of a run begun at `began` of a key that regenerates by `rule`.
fn begun(mut booking: RunBooking, began: u64, rule: BookRule) -> RunBooking {
    booking.began_unix_ms = began;
    booking.rules = BTreeMap::from([(KEY_A.to_owned(), rule)]);
    booking
}

// 2 every second up to 120, on the row in force of a run at `NOW_MS`. Before each change and up to
// the run's end the whole periods since the last are booked and what is left of one is dropped (one
// of 1.6 and one of 1.9); up to the capacity (3 of the 10 of five periods), nothing at or above it;
// before the spending, which so leaves the row in range; what is spent from a full key comes back
// after it alone; a frame stamped after the run's end counts to that end. A run's gain takes the key
// past the capacity: what came back before the run began is booked, nothing after, and with no begin
// known nothing at all. A row the run opens books since its reading, and the next run since that
// run's end. An adjustment's row books it too, and it is in what a spending gate may count on, where
// a gain no reading showed is not.
#[test]
fn book_b4b2_p1_what_regenerated_is_booked_whole_steps_up_to_the_capacity() {
    let rule = regenerating(2, 1_000, 120);
    let row = |value: i64, as_of: u64| {
        in_force(
            "event-a",
            value,
            START_MS + 10,
            0,
            0,
            1,
            ("run-1", "run-1"),
            as_of,
        )
    };
    let counts = |confirmed: &[u64]| run("run-2", Some("done"), vec![spent(8)], confirmed);
    let gains = || {
        let got = declared("got", "gain", 5, json!("run"));
        run("run-2", Some("done"), vec![got], &[])
    };
    let began = NOW_MS - 5_000;
    for (case, value, since, booking, began, regenerated, left) in [
        (
            "whole periods",
            50,
            3_500,
            counts(&[NOW_MS - 1_900]),
            began,
            4,
            24,
        ),
        ("up to the capacity", 117, 5_500, counts(&[]), began, 3, 120),
        ("at the capacity", 120, 5_500, counts(&[]), began, 0, 120),
        ("above it", 150, 5_500, counts(&[]), began, 0, 150),
        (
            "before spending",
            5,
            13_500,
            counts(&[NOW_MS - 100]),
            began,
            26,
            1,
        ),
        (
            "from a full key",
            120,
            9_000,
            counts(&[NOW_MS - 3_200]),
            began,
            6,
            96,
        ),
        (
            "a later frame",
            50,
            2_000,
            counts(&[NOW_MS + 5_000]),
            began,
            4,
            24,
        ),
        ("a gain", 118, 10_000, gains(), began, 2, 125),
        ("a gain, no begin known", 118, 10_000, gains(), 0, 0, 123),
    ] {
        let mut book = book_of(&[(KEY_A, row(value, NOW_MS - since))]);
        let bases = [(KEY_A, base("event-a", value, START_MS + 10))];
        let written = plan(&mut book, &begun(booking, began, rule), &bases).expect(case);
        assert!(written.underflows.is_empty(), "{case}");
        let booked = book.row(KEY_A).expect(case);
        assert_eq!(
            (
                booked.state,
                booked.regenerated,
                booked.value,
                booked.as_of_unix_ms
            ),
            (ResourceBookState::InForce, regenerated, left, NOW_MS),
            "{case}"
        );
    }

    let mut book = ResourceBook::default();
    let reading = base("event-a", 50, NOW_MS - 3_500);
    let opening = begun(counts(&[NOW_MS - 1_900]), began, rule);
    plan(&mut book, &opening, &[(KEY_A, reading.clone())]).expect("a row opens");
    let opened = ResourceBookRow {
        regenerated: 4,
        value: 24,
        ..in_force(
            "event-a",
            50,
            NOW_MS - 3_500,
            0,
            30,
            1,
            ("run-2", "run-2"),
            NOW_MS,
        )
    };
    assert_eq!(book.row(KEY_A), Some(&opened));
    let next = begun(counts(&[]), NOW_MS + 1_000, rule);
    let bases = BTreeMap::from([(KEY_A.to_owned(), reading)]);
    book_run(&mut book, &next, &bases, NOW_MS + 1_900, false);
    assert_eq!(
        book.row(KEY_A).map(|row| (row.regenerated, row.value)),
        Some((6, 26)),
        "one period of the 1.9 since the last run's end"
    );

    let mut adjusted = run("run-2", Some("other"), Vec::new(), &[]);
    adjusted.adjusts = BTreeSet::from([KEY_A.to_owned()]);
    adjusted.trails = BTreeMap::from([(
        KEY_A.to_owned(),
        KeyTrail {
            root: TrailRoot::PreRun("event-a".to_owned()),
            changes: vec![BookChange {
                at_unix_ms: NOW_MS - 400,
                direction: ResourceAdjustmentDirection::Consume,
                amount: 5,
            }],
            last_event: "event-w".to_owned(),
        },
    )]);
    let write = BookBase {
        reading: false,
        ..base("event-w", 45, NOW_MS - 400)
    };
    let gained = base("event-a", 118, START_MS + 10);
    for (case, before, booking, record, value, spendable) in [
        (
            "an adjustment",
            row(50, NOW_MS - 2_500),
            adjusted,
            write,
            49,
            49,
        ),
        (
            "a gain",
            row(118, NOW_MS - 10_000),
            gains(),
            gained,
            125,
            120,
        ),
    ] {
        let mut book = book_of(&[(KEY_A, before)]);
        let bases = [(KEY_A, record.clone())];
        plan(&mut book, &begun(booking, began, rule), &bases).expect(case);
        assert_eq!(
            row_state(book.row(KEY_A).expect(case), &record),
            Some(GivenBookState::InForce {
                value,
                spendable,
                as_of_unix_ms: NOW_MS,
            }),
            "{case}"
        );
    }
}

// ---- Days of runs, as the key really goes and as its book says. ----

// A period of the days' key: a millisecond of theirs stands for half a minute.
const PER: u64 = 12;
const BASE_AT: u64 = START_MS + 10;
const CLAIMED: i64 = 60;
const GIFT: i64 = 40;

/// What the key really holds at `at`, its next period ending at `next`.
#[derive(Debug, Clone)]
struct Truth {
    held: i64,
    at: u64,
    next: u64,
    amount: i64,
    capacity: i64,
    /// Spending from a full key starts a new period then; else its periods end at one beat, full or
    /// not.
    from_full: bool,
}

impl Truth {
    fn go_to(&mut self, to: u64) {
        while self.next <= to {
            if self.held < self.capacity {
                self.held = (self.held + self.amount).min(self.capacity);
            }
            self.next += PER;
        }
        self.at = to;
    }

    fn change(&mut self, by: i64) {
        let full = self.held >= self.capacity;
        self.held += by;
        if self.from_full && full && self.held < self.capacity {
            self.next = self.at + PER;
        }
    }
}

// Every world: a key that regenerates one or seven a period up to 130, either way its periods start,
// read at 60 or full as the day begins, that instant at each phase of a period. 96 of them.
fn worlds() -> Vec<(Truth, BookRule)> {
    let mut worlds = Vec::new();
    for (amount, capacity) in [(1, 130), (7, 130)] {
        for from_full in [false, true] {
            for held in [60, 130] {
                worlds.extend((1..=PER).map(|phase| {
                    let truth = Truth {
                        held,
                        at: BASE_AT,
                        next: BASE_AT + phase,
                        amount,
                        capacity,
                        from_full,
                    };
                    (truth, regenerating(amount, PER, capacity))
                }));
            }
        }
    }
    worlds
}

/// One run of a day: when each step (`spend` or `claim`) happened and the frame that confirmed it, and
/// when a gain it books at its end came.
#[derive(Debug, Clone)]
struct Ran {
    began: u64,
    ended: u64,
    steps: Vec<(&'static str, u64, u64)>,
    gift: Option<u64>,
}

#[derive(Debug, Clone)]
struct Day {
    spent: i64,
    runs: Vec<Ran>,
    /// A spend the book cannot pay for as its run begins is not sent.
    paced: bool,
}

// A day of 24 hours of ten periods, 10 spent in each.
fn hourly() -> Day {
    let runs = (1..=24).map(|hour| {
        let ended = BASE_AT + hour * 10 * PER;
        Ran {
            began: ended - 20,
            ended,
            steps: vec![("spend", ended - 9, ended - 8)],
            gift: None,
        }
    });
    Day {
        spent: 10,
        runs: runs.collect(),
        paced: false,
    }
}

// Sixty runs after gaps from none to past a refill, of up to three steps each confirmed at once or
// later, some with a gain booked at the end though it came first.
fn varied() -> Day {
    let mut runs = Vec::new();
    let mut at = BASE_AT;
    for turn in 0..60 {
        at += [7, 31, 1, 64, 12, 230, 45][turn % 7];
        let began = at;
        let mut steps = Vec::new();
        for step in 0..turn % 4 {
            let happened = at + [2, 11, 25][(turn + step) % 3];
            at = happened + [0, 1, 5][step % 3];
            let claims = (turn + step) % 5 == 4;
            steps.push((if claims { "claim" } else { "spend" }, happened, at));
        }
        at += [1, 13, 4][turn % 3];
        runs.push(Ran {
            began,
            ended: at,
            steps,
            gift: (turn % 11 == 5).then_some(began + 1),
        });
    }
    Day {
        spent: 30,
        runs,
        paced: true,
    }
}

/// One run as it was lived.
struct Lived {
    run: Ran,
    booking: RunBooking,
    before: ResourceBook,
    after: ResourceBook,
    /// What the key really held on the frame of each confirmation.
    frames: Vec<(u64, i64)>,
    /// The key as the run ended.
    truth: Truth,
}

// The reading of the key as the day begins.
fn first_reading(start: &Truth) -> BookBase {
    base("event-a", start.held, start.at)
}

// What an evaluation at `at` reads of the key: the booked value and what a spending gate may count on,
// each projected as the evaluator projects it.
fn read_by(book: &ResourceBook, reading: &BookBase, rule: BookRule, at: u64) -> (i64, i64) {
    let held = reading.value.expect("a reading").unsigned_abs();
    let (value, spendable, since) = match book.row(KEY_A).map(|row| row_state(row, reading)) {
        None => (held, held, reading.observed_at_unix_ms),
        Some(Some(GivenBookState::InForce {
            value,
            spendable,
            as_of_unix_ms,
        })) => (value, spendable, as_of_unix_ms),
        other => panic!("a row in force, {other:?}"),
    };
    let projected = |value: u64| {
        let now = match rule {
            BookRule::Regenerating {
                amount,
                per_ms,
                capacity,
            } if value < capacity => (value + (at - since) / per_ms * amount).min(capacity),
            _ => value,
        };
        i64::try_from(now).expect("an amount")
    };
    (projected(value), projected(spendable))
}

// `day` on the key `truth`, each run booked by `rule`: until its row ends. A gain that does not come
// (`gains_come` false) is booked all the same.
fn lived(day: &Day, rule: BookRule, mut truth: Truth, gains_come: bool) -> Vec<Lived> {
    let reading = first_reading(&truth);
    let bases = BTreeMap::from([(KEY_A.to_owned(), reading.clone())]);
    let mut book = ResourceBook::default();
    let mut lives = Vec::new();
    for (turn, ran) in day.runs.iter().enumerate() {
        let mut ran = ran.clone();
        if day.paced {
            let (_, mut left) = read_by(&book, &reading, rule, ran.began);
            ran.steps.retain(|(step, _, _)| {
                if *step == "spend" {
                    left -= day.spent;
                }
                *step != "spend" || left >= 0
            });
        }
        // What changed the key, and the frames, in their order.
        let mut moments = Vec::new();
        for (step, happened, confirmed) in &ran.steps {
            let by = if *step == "spend" {
                -day.spent
            } else {
                CLAIMED
            };
            moments.extend([(*happened, Some(by)), (*confirmed, None)]);
        }
        moments.extend(ran.gift.map(|came| (came, Some(GIFT))));
        moments.sort_by_key(|(at, by)| (*at, by.is_none()));
        let mut frames = Vec::new();
        for (at, by) in moments {
            truth.go_to(at);
            match by {
                Some(by) if by < 0 || gains_come => truth.change(by),
                Some(_) => {}
                None => frames.push((at, truth.held)),
            }
        }
        truth.go_to(ran.ended);

        let mut bookings = vec![
            declared(
                "spent",
                "consume",
                day.spent,
                json!({"operation_id": "spend"}),
            ),
            declared("claimed", "gain", CLAIMED, json!({"operation_id": "claim"})),
        ];
        if ran.gift.is_some() {
            bookings.push(declared("gift", "gain", GIFT, json!("run")));
        }
        let mut booking = run(&format!("run-{turn}"), Some("done"), bookings, &[]);
        booking.confirmations = ran
            .steps
            .iter()
            .map(|(step, _, confirmed)| (*confirmed, (*step).to_owned()))
            .collect();
        let booking = begun(booking, ran.began, rule);
        let before = book.clone();
        book_run(&mut book, &booking, &bases, ran.ended, false);
        let stands = row_of(&book).state == ResourceBookState::InForce;
        lives.push(Lived {
            run: ran,
            booking,
            before,
            after: book.clone(),
            frames,
            truth: truth.clone(),
        });
        if !stands {
            break;
        }
    }
    lives
}

fn row_of(book: &ResourceBook) -> &ResourceBookRow {
    book.row(KEY_A).expect("the row of a")
}

// The property that lets this merge. In every world, over a day that spends each hour what comes back
// in it and over one of uneven runs with gains that take the key past its capacity, at every instant
// between two runs: what the book lets a run spend is never above what the key really holds, though
// the gains it booked never came; and where they did, neither is its booked value. No run underflows,
// as the hourly day did by its seventh run or its fourteenth (`p4`), and each of its entries leaves out
// one period at most.
#[test]
fn book_b4b2_p2_no_day_of_runs_reads_above_the_truth() {
    let mut met = 0;
    for (start, rule) in worlds() {
        let reading = first_reading(&start);
        for (day, gains_come) in [(hourly(), true), (varied(), true), (varied(), false)] {
            let lives = lived(&day, rule, start.clone(), gains_come);
            assert_eq!(lives.len(), day.runs.len(), "no row ends: {start:?}");
            for (turn, live) in lives.iter().enumerate() {
                assert_eq!(
                    row_of(&live.after).state,
                    ResourceBookState::InForce,
                    "{turn}, {start:?}"
                );
                let until = day
                    .runs
                    .get(turn + 1)
                    .map_or(live.run.ended + 3 * PER, |next| next.began);
                let mut truth = live.truth.clone();
                for at in live.run.ended..=until {
                    truth.go_to(at);
                    let (value, spendable) = read_by(&live.after, &reading, rule, at);
                    assert!(
                        spendable <= truth.held,
                        "{spendable} may be spent at {at} after run {turn}, {truth:?}"
                    );
                    if gains_come {
                        assert!(
                            value <= truth.held,
                            "{value} booked at {at} after run {turn}, {truth:?}"
                        );
                        met += usize::from(value == truth.held);
                    }
                }
                if !day.paced {
                    // Two entries a run: up to its spending, and from there to its end.
                    let entries = i64::try_from(2 * (turn + 1)).expect("a count");
                    assert!(
                        live.truth.held - row_of(&live.after).value <= entries * start.amount,
                        "run {turn}, {start:?}"
                    );
                }
            }
        }
    }
    assert!(
        met > 0,
        "the book is the truth where no part of a period was left out"
    );
}

impl Lived {
    /// The row had the last spend of the run not been counted; `None` for a run that spent nothing.
    fn one_spend_short(&self, reading: &BookBase) -> Option<ResourceBookRow> {
        let mut booking = self.booking.clone();
        let last = booking
            .confirmations
            .iter()
            .rposition(|(_, step)| step == "spend")?;
        booking.confirmations.remove(last);
        let bases = BTreeMap::from([(KEY_A.to_owned(), reading.clone())]);
        let mut book = self.before.clone();
        book_run(&mut book, &booking, &bases, self.run.ended, false);
        Some(row_of(&book).clone())
    }
}

// In every world, after each run of both days: a true reading, at once and up to sixty periods later,
// lies in its range; so does one on the frame of each confirmation of a run that reads the key itself
// (one whose gain is booked at its end reads none, as the contract says). And had one spend of the run
// not been counted, the reading drifts wherever the range is narrower than that spend, the
// condition for a proof: which it is in every world where one is regenerated a period.
#[test]
fn book_b4b2_p3_the_range_holds_every_true_reading_and_not_one_turn_less() {
    for (start, rule) in worlds() {
        let reading = first_reading(&start);
        let mut told = 0;
        for day in [hourly(), varied()] {
            for live in lived(&day, rule, start.clone(), true) {
                let short = live.one_spend_short(&reading);
                for delay in [0, 3, PER, 5 * PER + 7, 60 * PER] {
                    let at = live.run.ended + delay;
                    let mut truth = live.truth.clone();
                    truth.go_to(at);
                    let range = |row: &ResourceBookRow| expected_range(row, &[], rule, at, at);
                    assert_eq!(
                        drift_of(truth.held, range(row_of(&live.after))),
                        None,
                        "{delay} after {:?}, {truth:?}",
                        live.run
                    );
                    let Some(short) = &short else {
                        continue;
                    };
                    if match_width(short, &[], rule, at, at) < day.spent.unsigned_abs() {
                        told += 1;
                        assert!(
                            drift_of(truth.held, range(short)).is_some_and(|by| by < 0),
                            "{delay} after {:?}, one spend short, {truth:?}",
                            live.run
                        );
                    }
                }

                let Some(row) = live.before.row(KEY_A).filter(|_| live.run.gift.is_none()) else {
                    continue;
                };
                let bookings = live.booking.bookings.iter().collect::<Vec<_>>();
                for (at, held) in &live.frames {
                    let changes = expected_changes(&live.booking, &bookings, *at).expect("counted");
                    assert_eq!(
                        drift_of(
                            *held,
                            expected_range(row, &changes, rule, live.run.began, *at)
                        ),
                        None,
                        "on the frame at {at} of {:?}, {start:?}",
                        live.run
                    );
                }
            }
        }
        assert!(told > 0 || start.amount > 1, "{start:?}");
    }
}

// A key no one rule regenerates (`book_b3_p5`: pools of two rules, one of a wider scope; `book_b3_p9`:
// a capacity that cannot be read), and one that does not regenerate: the hourly day books its changes
// alone, each run 10 less, and its row ends `underflow` at the seventh from 60 and the fourteenth from
// 130, as every such key did.
#[test]
fn book_b4b2_p4_a_key_of_no_one_rule_books_as_before() {
    for (held, runs) in [(60, 7), (130, 14)] {
        let (start, _) = worlds()
            .into_iter()
            .find(|(start, _)| start.held == held)
            .expect("a world");
        let lives = lived(&hourly(), BookRule::Exact, start.clone(), true);
        assert_eq!(lives.len(), runs, "{held}");
        let mut left = held;
        for live in &lives[..runs - 1] {
            left -= 10;
            let row = row_of(&live.after);
            assert_eq!((row.regenerated, row.value), (0, left), "{held}");
            // The host gives such a key no rule at all.
            let mut unruled = live.booking.clone();
            unruled.rules.clear();
            let bases = BTreeMap::from([(KEY_A.to_owned(), first_reading(&start))]);
            let mut book = live.before.clone();
            book_run(&mut book, &unruled, &bases, live.run.ended, false);
            assert_eq!(book, live.after, "{held}");
        }
        assert_eq!(
            row_of(&lives[runs - 1].after)
                .end
                .as_ref()
                .map(|end| end.reason),
            Some(ResourceBookEndReason::Underflow),
            "{held}"
        );
    }
}

// ---- What a match proves. ----

const ALIAS: &str = "neutral.instance";

/// One instance's book of a key that regenerates 1 every second up to 130, and which packages'
/// bookings are proved on it.
#[derive(Default)]
struct Kept {
    book: ResourceBook,
    proofs: BookProofs,
}

impl Kept {
    // The end of `booking`, a run of `content` begun 100 ms before `at` and ended 100 ms after it, the
    // key's record then `on`: by how far a reading of its drifted.
    fn end(
        &mut self,
        content: &str,
        booking: RunBooking,
        on: (&str, i64, u64),
        at: u64,
    ) -> Vec<i64> {
        let booking = begun(booking, at - 100, regenerating(1, 1_000, 130));
        let bases = BTreeMap::from([(KEY_A.to_owned(), base(on.0, on.1, on.2))]);
        let plan = book_run(&mut self.book, &booking, &bases, at + 100, false);
        self.proofs.note(ALIAS, Some(content), &plan.proof, false);
        plan.write
            .into_iter()
            .flat_map(|written| written.drifts)
            .map(|drift| drift.by)
            .collect()
    }

    // A run of `content` on the record `on` that spends `amount`, confirmed at `at`.
    fn spends(&mut self, content: &str, amount: i64, on: (&str, i64, u64), at: u64) {
        let spent = declared(
            "spent",
            "consume",
            amount,
            json!({"operation_id": "confirm"}),
        );
        let booking = run(&format!("run-at-{at}"), Some("done"), vec![spent], &[at]);
        assert!(self.end(content, booking, on, at).is_empty(), "{content}");
    }

    // A run of `content` that reads `on` in place of `replaced`, 10 spent by it 10 ms before when it
    // `spends`.
    fn reads(
        &mut self,
        content: &str,
        replaced: &str,
        on: (&str, i64, u64),
        spends: bool,
    ) -> Vec<i64> {
        let mut reading = reader("run-reading", replaced, on.0, on.1, None);
        for read in reading.readings.values_mut() {
            read.observed_at_unix_ms = on.2;
        }
        for trail in reading.trails.values_mut() {
            if let TrailRoot::Reading {
                observed_at_unix_ms,
                ..
            } = &mut trail.root
            {
                *observed_at_unix_ms = on.2;
            }
        }
        if spends {
            let per = json!({"operation_id": "confirm"});
            reading.bookings = vec![declared("spent", "consume", 10, per)];
            reading.confirmations = vec![(on.2 - 10, "confirm".to_owned())];
        }
        self.end(content, reading, on, on.2)
    }

    fn proved(&self) -> Vec<String> {
        self.proofs.proved(ALIAS, KEY_A)
    }
}

// The coordinator's rulings of 12-26 on B4b, 21:12, G. A range of 44 to 47 with 10 booked proves the
// content that booked it. Full for a minute, the row's range is 64 wide after it (10 to 74): a match
// proves the content whose one change was 100 and neither one of 10, the row's nor the reading's own
// run's, and takes nothing back. A key full again since, 10 booked of a spending that may have been
// 90, matches at 130 alone and proves nothing: it would read 130 either way. In a narrow range again, a
// spending of 30 booked as 10 drifts by 20, and that content's proof is taken back, not another's.
#[test]
fn book_b4b2_p5_a_match_in_a_range_wider_than_a_change_does_not_prove_it() {
    let at = |seconds: u64| START_MS + 10_000 + seconds * 1_000;
    let mut kept = Kept::default();
    kept.spends("content-1", 10, ("event-a", 50, at(0)), at(0) + 200);
    let drifted = kept.reads("content-r", "event-a", ("event-b", 45, at(5)), false);
    assert!(drifted.is_empty(), "{drifted:?}");
    assert_eq!(kept.proved(), ["content-1"], "narrow");

    let full = ("event-c", 130, at(10));
    kept.spends("content-2", 10, full, at(70));
    kept.spends("content-3", 100, full, at(70) + 500);
    let own = ("event-d", 10, at(70) + 800);
    let drifted = kept.reads("content-4", "event-c", own, true);
    assert!(drifted.is_empty(), "{drifted:?}");
    assert_eq!(kept.proved(), ["content-1", "content-3"], "wide");

    kept.spends("content-5", 10, ("event-e", 100, at(100)), at(100) + 200);
    let drifted = kept.reads("content-r", "event-e", ("event-f", 130, at(300)), false);
    assert!(drifted.is_empty(), "{drifted:?}");
    assert_eq!(kept.proved(), ["content-1", "content-3"], "full since");

    kept.spends("content-1", 10, ("event-g", 100, at(400)), at(400) + 200);
    let drifted = kept.reads("content-r", "event-g", ("event-h", 74, at(405)), false);
    assert_eq!(drifted, [-20], "spent 30, booked 10");
    assert_eq!(kept.proved(), ["content-3"], "taken back");
}

// ---- End to end: direct runs on the policy instance, on a manual Runtime clock. ----

const MINUTE_MS: u64 = 60_000;

// `key_a_catalog`'s pool of `resource.neutral_a` regenerates 1 every six minutes up to 120, and a
// package gains 5 of it a run without reading it. Read at 103 and run 13, 7, 31 and 7 minutes apart:
// two periods, one, the four to the capacity (the gain after them, as the run began after them) and
// none above it. With a second pool of another rule on the key, the gains alone.
#[test]
fn book_b4b2_e1_a_run_books_what_its_pool_regenerated() {
    let mut two_rules = key_a_catalog();
    let mut pools: Value = serde_json::from_slice(&two_rules.pools.bytes).expect("pools JSON");
    let mut faster = pools["pools"][0].clone();
    faster["id"] = json!("fixture-pool-b");
    faster["projection"]["amount"] = json!(2);
    pools["pools"]
        .as_array_mut()
        .expect("the pools")
        .push(faster);
    two_rules.pools.bytes = serde_json::to_vec_pretty(&pools).expect("pools bytes");

    for (case, catalog, booked) in [
        (
            "one rule",
            key_a_catalog(),
            [(2, 110), (3, 116), (7, 125), (7, 130)],
        ),
        (
            "two rules",
            two_rules,
            [(0, 108), (0, 113), (0, 118), (0, 123)],
        ),
    ] {
        let bench = ReadBench::new(&catalog);
        let gains = bench.package("gains", false, true);
        let at = bench.at(POLICY_NOW_UNIX_MS + 1_000);
        bench
            .host
            .publish_fact(policy_reading(KEY_A, 103, at))
            .expect("the reading of a");
        for (minutes, expected) in [13, 7, 31, 7].into_iter().zip(booked) {
            bench.clock.advance(minutes * MINUTE_MS);
            let (receipt, _) = bench.run(&gains, 0);
            assert!(succeeded(&receipt), "{case}: {receipt:?}");
            let row = bench.row();
            assert_eq!(row.state, ResourceBookState::InForce, "{case}");
            assert_eq!((row.regenerated, row.value), expected, "{case}");
        }
        assert_eq!((bench.row().gains, bench.row().runs), (20, 4), "{case}");
        for code in ["resource_book_underflow", "resource_book_unwritten"] {
            assert!(warnings_of(&bench.host, code).is_empty(), "{case}: {code}");
        }
        assert!(bench.host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// The same pool, runs of a package that reads the key and gains 5 of it and of one that only gains. The
// first's bookings are proved by its next reading. Four runs of the second eleven minutes apart leave
// out most of a period each: 84 booked, 86 read, in a range at least 5 wide. No drift, and nothing
// proved. The next, booked and read at once, proves it.
#[test]
fn book_b4b2_e2_a_reading_proves_a_package_only_in_a_narrow_range() {
    let bench = ReadBench::new(&key_a_catalog());
    let both = bench.package("both", true, true);
    let gains = bench.package("gains", false, true);
    bench.at(POLICY_NOW_UNIX_MS + 1_000);
    let ran = |package: &Path, shows: u64, proved: usize| {
        let (receipt, _) = bench.run(package, shows);
        assert!(succeeded(&receipt), "{shows}: {receipt:?}");
        let contents = bench
            .host
            .proved_book_contents_for_test(POLICY_INSTANCE_ALIAS, KEY_A)
            .expect("the proofs");
        assert_eq!(contents.len(), proved, "{shows}: {contents:?}");
    };
    ran(&both, 50, 0);
    ran(&both, 55, 1);
    for _ in 0..4 {
        bench.clock.advance(11 * MINUTE_MS);
        ran(&gains, 0, 1);
    }
    let row = bench.row();
    assert_eq!((row.regenerated, row.value, row.runs), (4, 84, 5));
    ran(&both, 86, 1);
    ran(&gains, 0, 1);
    ran(&both, 96, 2);
    assert!(bench.drifts(None).is_empty());
    assert!(warnings_of(&bench.host, "resource_book_unwritten").is_empty());
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}
