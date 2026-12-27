// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-3 gate tests (the coordinator's rulings of 12-26 on B4b;
// contracts/scheduling/README.md, "Pool lines", *A run its row covers*, and "Fact Refresh", *A hold its
// row would lift*), over the world of `gate_522_book_b4a`: what the mark that a key's row covers the
// runs before it changes of an evaluation, and what it does not.
// - t1: without the mark, nothing;
// - t2, t3: what a spending gate lets through, in the ruling's two parts;
// - t4, t8: which run a row covers, of a chain too;
// - t5: what a run gave, counted once;
// - t6: the reading a held candidate asks for when what the row holds would let it run;
// - t7: a run that took nothing is not sent again.
//
// Every expected amount is computed from the rulings, never from what the code does. Names and numbers
// are made up; no clock is read.

use super::*;
use crate::{GivenPoolReading, GivenReadingState};

/// A pool of capacity 1000 without a valuation that gains one unit in six minutes.
const TOPPED: &str = "pool.topped";
const TOPPED_KEY: &str = "resource.topped";
/// A valued pool of capacity 1000 that gains one unit in six minutes: stop 900, hard 100.
const REFILL: &str = "pool.refill";
const REFILL_KEY: &str = "resource.refill";

/// What a dispatch told `turns` turns and the gaps `gaps` (production entry and amount) recorded.
fn told(turns: Option<u64>, gaps: &[(usize, u64)]) -> Outcome {
    SpendValues {
        spend_allowances: Vec::new(),
        gaps_remaining: gaps.to_vec(),
        run_cap: turns,
    }
    .add_to(Outcome::new(PolicyCode::PolicyDispatchParameters))
}

/// `task_b`, never due, which spends 30 of `pool` a run.
fn beside(pool: &str) -> Value {
    rule(
        "task_b",
        read_at_least(NEVER_KEY, 1),
        json!([consume(pool, 30)]),
        json!([]),
    )
}

/// The run of `task_id` dispatched at `at`, by the identifier the host notes it by and a row names it
/// by.
fn run_of(task_id: &str, at: u64) -> String {
    format!("run.{task_id}.{at}")
}

/// A run the host notes nowhere: what last set a row where a test names no other.
const ANOTHER_RUN: &str = "run.another";

impl World {
    /// [`World::book`] of a row the host marks as covering the runs before it, last set by a run beside
    /// those it notes.
    fn cover(&mut self, key: &str, state: GivenBookState) {
        self.cover_by(key, state, ANOTHER_RUN);
    }

    /// [`Self::cover`] of a row `run` last set.
    fn cover_by(&mut self, key: &str, state: GivenBookState, run: &str) {
        self.books.get_or_insert_default().give_covering(
            A,
            key,
            GivenBook {
                record_observed_at_unix_ms: READ_AT,
                state,
            },
            run,
        );
    }

    /// The host notes a dispatch of `task_id` on `instance-a` that recorded `outcome`, with when it was
    /// admitted and when its run ended.
    fn note(&mut self, task_id: &str, (at, ended): (u64, Option<u64>), outcome: &Outcome) {
        let run = run_of(task_id, at);
        self.handed
            .note_dispatch_at(task_id, A, &run, at, ended, [outcome]);
    }

    /// The latest run of `task_id` on `instance-a`, told `turns`, was dispatched at `at` and ended at
    /// `ended` (`None` while it goes on): in the pair's snapshot and the host's notes.
    fn latest_run(&mut self, task_id: &str, (at, ended): (u64, Option<u64>), turns: Option<u64>) {
        let mut state = ran(task_id, at);
        if ended.is_none() {
            state.terminal_state = None;
        }
        self.tasks.retain(|held| held.task_id != task_id);
        self.tasks.push(state);
        self.note(task_id, (at, ended), &told(turns, &[]));
    }
}

// t1. Without the mark every evaluation is BOOK-B4a's. With no row, rows in force and rows stopped on
// the keys of a reserve, written lines, a line in effect and a goal, two runs told their turns or a
// gap ended before the rows were set: the round and the needs' holding are the same bytes whether the
// host notes when the runs were dispatched or not. And they are B4a's: the pool such a run spent from
// is unread and asked for, its row in force or not; a reserve that a gain only booked would let pass is
// held with the row's amount, `book`, and asks for nothing.
#[test]
fn t1_without_the_mark_every_evaluation_is_b4a_s() {
    let (spent, gave) = (told(Some(3), &[]), told(None, &[(0, 10)]));
    for row in [None, Some(in_force(250, 110)), Some(stopped())] {
        let round = |timed: bool| {
            let mut world = World::new(vec![
                reserving("task_a", STOCK, 20, 100),
                beside(STOCK),
                judged("task_lined", hourly(), json!([consume(LINED, 20)])),
                judged_of(1, "task_line", hourly(), json!([consume(CURRENCY, 20)])),
                producer(100),
            ])
            .with_goals(vec![goal("line", CURRENCY, 100), goal("stock", GOAL, 300)]);
            for key in [STOCK_KEY, LINED_KEY, CURRENCY_KEY, GOAL_KEY] {
                world.read(key, 200);
                if let Some(row) = row {
                    world.book(key, row);
                }
            }
            let (at, ended) = (SET_AT - 20 * MINUTE_MS, Some(SET_AT));
            for (task_id, outcome) in [("task_b", &spent), ("task_p", &gave)] {
                if timed {
                    world.note(task_id, (at, ended), outcome);
                } else {
                    world.handed.note_dispatch(task_id, A, ended, [outcome]);
                }
            }
            (bytes(&world.evaluate()), world.holding(GOAL))
        };
        assert_eq!(round(true), round(false), "{row:?}");
        assert_eq!(round(true).1, NeedHolding::Unread, "{row:?}");
    }

    let mut world = World::new(vec![reserving("task_a", STOCK, 20, 100), beside(STOCK)]);
    world.read(STOCK_KEY, 200);
    world.book(STOCK_KEY, in_force(250, 110));
    let held = world.evaluate();
    assert_values(
        last(decision(&held, "task_a", A)),
        &[
            ("pool_id", json!(STOCK)),
            ("reserve_at_least", json!(100)),
            ("amount_after", json!(90)),
            ("pool_amount_source", json!("book")),
        ],
    );
    assert!(requested(&held).is_empty(), "{held:#?}");
    world.note("task_b", (SET_AT - 20 * MINUTE_MS, Some(SET_AT)), &spent);
    assert_asked(
        &world.evaluate(),
        "task_a",
        "resource_reserve_insufficient",
        (STOCK_KEY, "fact_stale"),
        "a run told its turns",
    );
}

/// One gate of t2: the pool `task_a` spends 20 of a run, the floor the gate keeps, whether its turns
/// are bounded by that pool, and whether the pool regenerates.
struct Gate {
    name: &'static str,
    pool: &'static str,
    key: &'static str,
    floor: i64,
    bounds: bool,
    refills: bool,
    task: Value,
}

fn gates() -> Vec<Gate> {
    let gate = |name, pool, key, floor, task| Gate {
        name,
        pool,
        key,
        floor,
        bounds: pool != PLAIN,
        refills: [TOPPED, REFILL].contains(&pool),
        task,
    };
    let spending = |pool: &str| judged("task_a", hourly(), json!([consume(pool, 20)]));
    // The default lines tell no turns: the pool beside, with written lines, does.
    let by_default = judged(
        "task_a",
        hourly(),
        json!([consume(PLAIN, 20), consume(LINED, 1)]),
    );
    // Worth 1 milli: the least pressing below the line holds it.
    let mut on_a_line = judged_of(1, "task_a", hourly(), json!([consume(CURRENCY, 20)]));
    on_a_line["reserves"] = json!([{"pool_id": CURRENCY, "at_least": 10}]);
    vec![
        gate(
            "a reserve",
            STOCK,
            STOCK_KEY,
            100,
            reserving("task_a", STOCK, 20, 100),
        ),
        gate(
            "a reserve of a pool that regenerates",
            TOPPED,
            TOPPED_KEY,
            100,
            reserving("task_a", TOPPED, 20, 100),
        ),
        gate("written lines", LINED, LINED_KEY, 100, spending(LINED)),
        gate(
            "written lines of a pool that regenerates",
            REFILL,
            REFILL_KEY,
            100,
            spending(REFILL),
        ),
        gate("the default lines", PLAIN, PLAIN_KEY, 0, by_default),
        gate("a line in effect", CURRENCY, CURRENCY_KEY, 100, on_a_line),
    ]
}

/// What a key truly holds, unseen by the evaluation, and the row the host books beside it: what each
/// run really took, and a gain whether it was real or not. As the host books today, what the pool
/// regenerates between two bookings is not on the row.
struct Kept {
    key: &'static str,
    /// The amount at `anchor`; one more each step since, when it refills.
    amount: i64,
    anchor: u64,
    refills: bool,
    base: i64,
    gains: i64,
    losses: i64,
    as_of: Option<u64>,
}

impl Kept {
    /// `start` when the record was read, the pool's own step half gone then.
    fn new(key: &'static str, start: i64, refills: bool) -> Self {
        Self {
            key,
            amount: start,
            anchor: READ_AT - STEP_MS / 2,
            refills,
            base: start,
            gains: 0,
            losses: 0,
            as_of: None,
        }
    }

    fn at(&self, now: u64) -> i64 {
        let steps = (now - self.anchor) / STEP_MS;
        let gained = if self.refills {
            i64::try_from(steps).expect("a few steps")
        } else {
            0
        };
        self.amount + gained
    }

    /// What a run that would take `wanted` takes at `at`: no more than the key holds, nor than its row
    /// does, which the host would stop rather than book below 0.
    fn taken(&self, wanted: i64, at: u64) -> i64 {
        wanted
            .min(self.at(at))
            .min(self.base + self.gains - self.losses)
    }

    /// The run that ends at `at` took `amount`, and is booked so.
    fn take(&mut self, amount: i64, at: u64) {
        self.amount -= amount;
        self.losses += amount;
        self.as_of = Some(at);
    }

    /// A gain of `amount` is booked at `at`; it was real or it was not.
    fn gain(&mut self, amount: i64, real: bool, at: u64) {
        if real {
            self.amount += amount;
        }
        self.gains += amount;
        self.as_of = Some(at);
    }

    fn state(&self) -> Option<GivenBookState> {
        self.as_of.map(|as_of| {
            GivenBookState::in_force(
                unsigned(self.base),
                unsigned(self.base),
                unsigned(self.losses),
                unsigned(self.base + self.gains - self.losses),
                as_of,
            )
        })
    }

    /// The record the key holds: what was read before the first run.
    fn record(&self) -> ObservedFact {
        fact(A, self.key, self.base, READ_AT, None)
    }

    /// The record it would hold had it been truly read when its row was last set.
    fn truly_read(&self) -> ObservedFact {
        match self.as_of {
            Some(at) => fact(A, self.key, self.at(at), at, None),
            None => self.record(),
        }
    }
}

// t2, the gate of this slice. What a spending gate lets through on a covering row, a true reading would
// let through too. A property over six gates (a reserve, written lines, each also of a pool that
// regenerates, the default lines, a line a person set) and, of each, 189 sequences of four rounds an
// hour apart: three starting amounts; `task_a`'s run makes none, one or all of the turns it was told;
// another task's run beside it ([`others`]: none; one that took nothing of the 30 it declares, or them,
// told no turns; one told three turns that made none of them, or two; one that still runs while the
// second and the third round are judged, dispatched since the row was last set, told its turns or
// not); and a gain booked in the first two rounds (none, a real one, one that never came). Beside each
// round stands what the key truly holds. The one input is judged twice: with the row marked, and with
// no book and the key's record what a reading at the row's last setting would truly have shown. Then:
// 1. what passes with the row passes on the true reading;
// 2. told no larger an allowance and no more turns;
// 3. all the turns it is told, and what a run still going on takes, leave the pool, in truth, at the
//    gate's floor or above (the default lines bound no turns: there the one run it is judged by does);
// 4. for each gate, rounds in which both pass (some of them after another task's run told its turns,
//    some while another run goes on) and rounds in which the row alone holds were met, and rounds
//    without the mark that hold what it lets through, so none of this is empty.
// One candidate and no amount at a pool's trigger line, as in B4a's t3 and for its reason. The default
// lines are not judged beside a run told its turns that still goes on: it leaves their pool unknown,
// which they hold no candidate for, by a book or by a reading.
#[test]
fn t2_no_gate_lets_through_on_the_book_what_a_true_reading_would_hold() {
    let mut pairs = 0;
    for gate in gates() {
        let mut refill = valued_pool(REFILL, Some((100, 900, None)));
        let mut topped = declared_pool(TOPPED, json!(1000));
        for pool in [&mut refill, &mut topped] {
            pool["projection"] = json!({"amount": 1, "per_ms": STEP_MS});
        }
        let mut listed = pools();
        listed
            .as_array_mut()
            .expect("the pools")
            .extend([refill, topped]);
        let mut world = World::of(catalog(
            vec![gate.task.clone(), beside(gate.pool)],
            listed,
            json!([]),
            None,
        ))
        .with_goals(vec![goal("line", CURRENCY, 100)]);
        let (mut both, mut row_alone, mut spared) = (0, 0, 0);
        // Of the rounds both pass: after another task's run told its turns, and beside one going on.
        let (mut told_too, mut going_on) = (0, 0);
        for (start, turns, others, gain) in sequences() {
            if gate.pool == PLAIN && others.is_some_and(|run| run.under_way && run.turns.is_some())
            {
                continue;
            }
            world.now = NOW;
            world.tasks.clear();
            world.handed = HandedRuns::default();
            let mut kept = Kept::new(gate.key, gate.floor + start, gate.refills);
            let mut lined = Kept::new(LINED_KEY, 500, false);
            for round in 0..4 {
                let case = format!(
                    "{}: {start} {turns:?} {others:?} {gain:?} round {round}",
                    gate.name
                );
                let now = world.now;
                let under_way = others.filter(|run| run.under_way && (1..3).contains(&round));
                let started = now - 5 * MINUTE_MS;
                if let Some(run) = under_way {
                    world.latest_run("task_b", (started, None), run.turns);
                }
                let mut keys = vec![&kept];
                if gate.pool == PLAIN {
                    keys.push(&lined);
                }
                let judge = |world: &mut World, readings: Vec<ObservedFact>, marked: bool| {
                    world.readings = readings;
                    world.books = None;
                    for key in &keys {
                        if let Some(state) = key.state().filter(|_| marked) {
                            world.cover(key.key, state);
                        }
                    }
                    passed(&world.evaluate(), "task_a")
                };
                let records = keys.iter().map(|key| key.record()).collect::<Vec<_>>();
                let truths = keys.iter().map(|key| key.truly_read()).collect::<Vec<_>>();
                let with = judge(&mut world, records.clone(), true);
                let read = judge(&mut world, truths, false);
                pairs += 1;
                match (with, read) {
                    (None, None) => {}
                    (None, Some(_)) => row_alone += 1,
                    (Some(told), Some(before)) => {
                        both += 1;
                        let beside_told = others.is_some_and(|run| run.turns.is_some());
                        told_too += usize::from(round > 0 && beside_told);
                        going_on += usize::from(under_way.is_some());
                        assert!(
                            within(told.allowance, before.allowance)
                                && within(told.turns, before.turns),
                            "{case}: {told:?} {before:?}"
                        );
                    }
                    (Some(told), None) => {
                        panic!("{case}: held on a true reading, told {told:?} on the row")
                    }
                }
                let most = with.map(|run| {
                    let most = run
                        .turns
                        .unwrap_or_else(|| panic!("{case}: every run here is told its turns"));
                    i64::try_from(most).expect("at most a thousand turns")
                });
                if let Some(most) = most {
                    let holds = kept.at(now);
                    let taken = under_way.map_or(0, |run| kept.taken(run.took, now));
                    let judged_by = if gate.bounds { most } else { 1 };
                    assert!(
                        holds - taken - 20 * judged_by >= gate.floor,
                        "{case}: {holds} held, {taken} still to be taken, {most} turns told"
                    );
                    if round == 1 {
                        // The same rows without the mark: the runs since the record leave it unread.
                        world.readings = records;
                        world.books = None;
                        for key in &keys {
                            if let Some(state) = key.state() {
                                world.book(key.key, state);
                            }
                        }
                        spared += usize::from(passed(&world.evaluate(), "task_a").is_none());
                    }
                }
                if let Some(run) = under_way {
                    let ended = now + 2 * MINUTE_MS;
                    kept.take(kept.taken(run.took, ended), ended);
                    world.latest_run("task_b", (started, Some(ended)), run.turns);
                }
                if let Some(most) = most {
                    let made = match turns {
                        Turns::None => 0,
                        Turns::One => 1,
                        Turns::All => most.min(kept.at(now) / 20),
                    };
                    let ended = now + 10 * MINUTE_MS;
                    kept.take(20 * made, ended);
                    if gate.pool == PLAIN {
                        lined.take(made, ended);
                    }
                    let turns = with.and_then(|run| run.turns);
                    world.latest_run("task_a", (now, Some(ended)), turns);
                }
                if round < 2 {
                    if let Some(run) = others.filter(|run| !run.under_way) {
                        let ended = now + 20 * MINUTE_MS;
                        kept.take(kept.taken(run.took, ended), ended);
                        let at = now + 15 * MINUTE_MS;
                        world.latest_run("task_b", (at, Some(ended)), run.turns);
                    }
                    if let Some(real) = gain {
                        kept.gain(40, real, now + 30 * MINUTE_MS);
                    }
                }
                world.now += HOUR_MS;
            }
        }
        assert!(
            both > 0 && row_alone > 0 && spared > 0 && told_too > 0 && going_on > 0,
            "{}: {both} {row_alone} {spared} {told_too} {going_on}",
            gate.name
        );
    }
    assert_eq!(pairs, (6 * 189 - 27) * 4);
}

/// How many of the turns it was told `task_a`'s run makes.
#[derive(Debug, Clone, Copy)]
enum Turns {
    None,
    One,
    All,
}

/// A run of `task_b` beside `task_a`'s in one of t2's sequences.
#[derive(Debug, Clone, Copy)]
struct Beside {
    /// What it takes, where it declares 30 a turn.
    took: i64,
    /// The turns it was told, if any.
    turns: Option<u64>,
    /// Whether it still goes on while a round is judged, dispatched since the row was last set. Any
    /// other runs after `task_a`'s, and has ended when the next round is judged.
    under_way: bool,
}

/// One of t2's sequences: what the pool holds above the gate's floor when it is read, the turns
/// `task_a`'s runs make, the other task's run in a round when there is one, and whether a booked gain
/// was real when there is one.
type Sequence = (i64, Turns, Option<Beside>, Option<bool>);

fn sequences() -> Vec<Sequence> {
    let mut listed = Vec::new();
    for start in [60, 130, 250] {
        for turns in [Turns::None, Turns::One, Turns::All] {
            for beside in others() {
                for gain in [None, Some(true), Some(false)] {
                    listed.push((start, turns, beside, gain));
                }
            }
        }
    }
    listed
}

/// What another task runs beside `task_a` in t2's sequences.
fn others() -> [Option<Beside>; 7] {
    let run = |took, turns, under_way| {
        Some(Beside {
            took,
            turns,
            under_way,
        })
    };
    [
        None,
        run(0, None, false),
        run(30, None, false),
        run(0, Some(3), false),
        run(60, Some(3), false),
        run(30, None, true),
        run(30, Some(3), true),
    ]
}

// t3, the ruling's first part. Where no run was told its turns since the reading, the mark lets nothing
// through that the reading alone holds: B4a's t3 over again, every gate and the same spread of
// amounts, with each row marked.
#[test]
fn t3_with_no_run_told_its_turns_nothing_passes_that_the_reading_holds() {
    assert_no_gate_passes_more(World::cover);
}

// t4. Which run a row covers. `task_b`'s run was told three turns of 30 of a pool read at 200, whose row
// was last set at 110; `task_a` reserves 10 of the pool and spends 20 a run. Covered, the pool is known
// and `task_a` runs, told 110 − 10 = 100 to spend; otherwise it is held on the unread pool and its
// reading asked for. Covered: a run dispatched before the row was set, a millisecond before it too,
// whether its own end set the row (then whenever the host notes that end) or, once it had ended,
// another run's. Not: one still going on when another run set the row, whatever the row says of the
// other; one dispatched at that very instant, its own row too, or after it; one that has not ended; one
// the host noted without its run and its dispatch time; one of another instance. Nor does a row cover
// anything that is not marked, that stopped, that rests on another record than the pool's, or whose
// record expired; nor one of a list's key: the pool read from the list stays unread as it does without
// a book, where the same run leaves a pool read from a fact known.
#[test]
fn t4_only_an_ended_run_of_the_instance_dispatched_before_the_row_was_set_is_covered() {
    let spent = told(Some(3), &[]);
    let world = || {
        let mut world = World::new(vec![reserving("task_a", STOCK, 20, 10), beside(STOCK)]);
        world.read(STOCK_KEY, 200);
        world
    };
    let before = SET_AT - 20 * MINUTE_MS;
    let row = in_force(110, 110);
    let later = Some(SET_AT + MINUTE_MS);
    // When the run was dispatched and when it ended, whether its own end set the row, and whether the
    // row covers it.
    for (case, dispatched_at, ended, own, covered) in [
        ("before the row was set", before, Some(SET_AT), false, true),
        (
            "a millisecond before",
            SET_AT - 1,
            Some(SET_AT),
            false,
            true,
        ),
        ("its own end set the row", before, later, true, true),
        ("another run set it first", before, later, false, false),
        ("as it was set", SET_AT, later, true, false),
        (
            "after it was set",
            SET_AT + MINUTE_MS,
            Some(SET_AT + 2 * MINUTE_MS),
            false,
            false,
        ),
        ("still running", before, None, false, false),
    ] {
        let mut world = world();
        world.tasks = vec![ran("task_b", dispatched_at)];
        world.note("task_b", (dispatched_at, ended), &spent);
        let run = run_of("task_b", dispatched_at);
        world.cover_by(STOCK_KEY, row, if own { &run } else { ANOTHER_RUN });
        let evaluation = world.evaluate();
        if covered {
            let told = passed(&evaluation, "task_a").and_then(|told| told.allowance);
            assert_eq!(told, Some(100), "{case}: {evaluation:#?}");
        } else {
            assert_unread(&evaluation, "fact_stale", case);
        }
    }

    let run = |world: &mut World, spent: &Outcome| {
        world.note("task_b", (SET_AT - 20 * MINUTE_MS, Some(SET_AT)), spent);
    };
    let others: [(&str, &str, Given); 6] = [
        ("no dispatch time", "fact_stale", |world, spent| {
            world
                .handed
                .note_dispatch("task_b", A, Some(SET_AT), [spent]);
            world.cover(STOCK_KEY, in_force(110, 110));
        }),
        ("another instance", "fact_stale", |world, spent| {
            let at = SET_AT - 20 * MINUTE_MS;
            let run = run_of("task_b", at);
            world
                .handed
                .note_dispatch_at("task_b", B, &run, at, Some(SET_AT), [spent]);
            world.cover_by(STOCK_KEY, in_force(110, 110), &run);
        }),
        ("no mark", "fact_stale", |world, _| {
            world.book(STOCK_KEY, in_force(110, 110));
        }),
        ("stopped", "fact_stale", |world, _| {
            world.cover(STOCK_KEY, stopped());
        }),
        ("another record", "fact_stale", |world, _| {
            world.cover(STOCK_KEY, in_force(110, 110));
            world.read_at(STOCK_KEY, 200, READ_AT + MINUTE_MS);
        }),
        ("an expired record", "fact_expired", |world, _| {
            world.readings = vec![fact(A, STOCK_KEY, 200, READ_AT, Some(NOW - MINUTE_MS))];
            world.cover(STOCK_KEY, in_force(110, 110));
        }),
    ];
    for (case, unknown, give) in others {
        let mut world = world();
        world.tasks = vec![ran("task_b", before)];
        if !["no dispatch time", "another instance"].contains(&case) {
            run(&mut world, &spent);
        }
        give(&mut world, &spent);
        assert_unread(&world.evaluate(), unknown, case);
    }

    let (list, list_key) = ("pool.listed", "inventory.list.items");
    let mut listed = declared_pool(list, json!(10_000));
    listed["observation"] = json!({
        "kind": "list_rows",
        "fact_key": list_key,
        "key_column": "id",
        "value_column": "count",
        "rows": [{"key": "item_a", "factor": 1}]
    });
    let mut declared = pools();
    declared.as_array_mut().expect("the pools").push(listed);
    let mut world = World::of(catalog(
        vec![rule(
            "task_p",
            hourly(),
            json!([]),
            json!([produce(list, 10), produce(GOAL, 10)]),
        )],
        declared,
        json!([]),
        None,
    ));
    world.read(GOAL_KEY, 100);
    world.note(
        "task_p",
        (before, Some(SET_AT)),
        &told(None, &[(0, 10), (1, 10)]),
    );
    world.cover(GOAL_KEY, in_force(110, 100));
    world.cover(list_key, in_force(110, 100));
    let mut given = world.given();
    given.give(
        list,
        GivenPoolReading {
            instance_id: A.to_owned(),
            fact_key: list_key.to_owned(),
            state: GivenReadingState::Read {
                value: 100,
                observed_at_unix_ms: READ_AT,
                expires_at_unix_ms: None,
            },
        },
    );
    let needs = NeedsProjection::new(
        &world.catalog,
        &world.facts(),
        &given,
        time(NOW),
        &world.handed,
    )
    .unwrap_or_else(|error| panic!("the needs' projection: {error}"));
    assert_eq!(needs.holding(A, list), NeedHolding::Unread);
    assert_eq!(needs.holding(A, GOAL), held(110));
}

/// What t4 gives a world of the run it was told of.
type Given = fn(&mut World, &Outcome);

/// A need's holding of `amount`, booked, known until something else is read.
fn held(amount: u64) -> NeedHolding {
    NeedHolding::Known {
        held: amount,
        fresh_until_unix_ms: None,
        booked: true,
    }
}

/// `task_a` is held on its reserve's unknown pool, whose reading is asked for, for `unknown`.
#[track_caller]
fn assert_unread(evaluation: &PolicyEvaluation, unknown: &str, case: &str) {
    assert_asked(
        evaluation,
        "task_a",
        "resource_reserve_insufficient",
        (STOCK_KEY, unknown),
        case,
    );
}

// t5. What a run gave is counted once. A producer of 10 a run was told a gap of 10 on a pool read at
// 100 and gave 10, booked: the pool holds 110. Without the mark it stays unread, so its goal of 300 and
// the needs' holding know nothing of it. With it they read 110: the goal lacks 190, neither 200 nor
// 180, and the next dispatch is told so. A run since the row was set is still counted, by itself: told a
// gap of 20 of which it could give 10, it leaves the pool read, though the two together would reach
// 20; told a gap of 10, unread.
#[test]
fn t5_production_booked_since_the_reading_closes_its_gap_once() {
    let world = || {
        let mut world = World::new(vec![producer(100)]).with_goals(vec![goal("stock", GOAL, 300)]);
        world.read(GOAL_KEY, 100);
        world.note(
            "task_p",
            (SET_AT - 20 * MINUTE_MS, Some(SET_AT)),
            &told(None, &[(0, 10)]),
        );
        world
    };
    let mut unmarked = world();
    unmarked.book(GOAL_KEY, in_force(110, 100));
    assert_eq!(unmarked.holding(GOAL), NeedHolding::Unread);

    let mut covered = world();
    covered.cover(GOAL_KEY, in_force(110, 100));
    assert_eq!(covered.holding(GOAL), held(110));
    let evaluation = covered.evaluate();
    let entry = decision(&evaluation, "task_p", A);
    let said = &reason(entry, PolicyCode::ResourceTargets).detail;
    assert!(said.contains("current=110 at_least=300 gap=190"), "{said}");
    assert_eq!(
        reason(entry, PolicyCode::PolicyDispatchParameters)
            .outcome
            .value("gaps_remaining"),
        Some(&json!([{"effect_index": 0, "gap_remaining": 190}]))
    );

    for (gap, holding) in [(20, held(110)), (10, NeedHolding::Unread)] {
        let mut since = world();
        since.cover(GOAL_KEY, in_force(110, 100));
        since.note(
            "task_p",
            (SET_AT + 5 * MINUTE_MS, Some(SET_AT + 10 * MINUTE_MS)),
            &told(None, &[(0, gap)]),
        );
        assert_eq!(since.holding(GOAL), holding, "a gap of {gap}");
    }
}

// t6. The reading a held candidate asks for when what its pool's row holds would let it run. `task_a`
// spends 20 a run above a floor F: a reserve, a written hard line, the default one, a line a person set.
// It is held by the lower amount all the same, and the key's reading is asked for and dispatched in
// the same round:
// - where the row's amount without a gain only booked leaves it below F and the booked value above: its
//   gate's reason says `book_gain_unread`, also where the record's reading, less another task's run, is
//   the lower amount;
// - where the record's reading alone, less the 30 another task's run declares, leaves it below F, and
//   the row, which knows that run took nothing, above without any gain: the reason names no amount but
//   the record's. So too when that run was told three turns and made none.
// Once the key is read it runs and nothing is asked any more. Nothing is asked either, and the reason
// says what it says without the mark, with the booked value short too and without the mark, whichever
// amount is short.
#[test]
fn t6_a_hold_the_booked_value_would_lift_asks_for_the_reading() {
    let spending = |pool: &str| judged("task_a", hourly(), json!([consume(pool, 20)]));
    let gates = [
        (
            (STOCK, STOCK_KEY, 100_u64),
            reserving("task_a", STOCK, 20, 100),
            PolicyCode::ResourceReserveInsufficient,
            "resource_reserve_insufficient",
        ),
        (
            (LINED, LINED_KEY, 100),
            spending(LINED),
            PolicyCode::PoolLineHeld,
            "pool_line_held",
        ),
        (
            (PLAIN, PLAIN_KEY, 0),
            spending(PLAIN),
            PolicyCode::PoolLineHeld,
            "pool_line_held",
        ),
        (
            (CURRENCY, CURRENCY_KEY, 100),
            judged_of(1, "task_a", hourly(), json!([consume(CURRENCY, 20)])),
            PolicyCode::SpendLinePressed,
            "policy_benefit_nonpositive",
        ),
    ];
    for ((pool, key, floor), task, code, held_by) in gates {
        let world = |record: u64| {
            let mut world = World::new(vec![task.clone(), beside(pool)])
                .with_goals(vec![goal("line", CURRENCY, 100)]);
            world.read(key, i64::try_from(record).expect("a small amount"));
            world
        };
        let source = |evaluation: &PolicyEvaluation| {
            reason(decision(evaluation, "task_a", A), code)
                .outcome
                .value("pool_amount_source")
                .cloned()
        };
        // The record's reading, whether another task's run is taken off it alone, and the row's
        // amount without the gain; the booked value is 150 above the floor.
        let gained = floor + 150;
        for (record, others, spendable) in [
            (floor + 100, false, floor + 10),
            (floor + 20, true, floor + 15),
        ] {
            let mut world = world(record);
            if others {
                world.tasks = vec![ran("task_b", SET_AT - MINUTE_MS)];
            }
            world.cover(key, in_force(gained, spendable));
            let evaluation = world.evaluate();
            let case = format!("{pool} read at {record}");
            assert_asked(&evaluation, "task_a", held_by, (key, "fact_stale"), &case);
            assert_eq!(
                source(&evaluation),
                Some(json!("book_gain_unread")),
                "{case}: {evaluation:#?}"
            );
            // The reading comes: no row rests on the new record.
            let read = i64::try_from(gained).expect("a small amount");
            world.read_at(key, read, NOW - MINUTE_MS);
            let evaluation = world.evaluate();
            assert_eq!(dispatched(&evaluation), [("task_a", A)], "{case}: read");
        }

        // The other task's run was told nothing, and a gain was booked beside it; or it was told three
        // turns, and nothing else was booked. Either way it took nothing.
        for (value, turns) in [(gained, None), (floor + 30, Some(3))] {
            let mut world = world(floor + 30);
            world.latest_run("task_b", (SET_AT - 20 * MINUTE_MS, Some(SET_AT)), turns);
            world.cover(key, in_force(value, floor + 30));
            let evaluation = world.evaluate();
            let case = format!("{pool}, a run told {turns:?} took nothing");
            assert_asked(&evaluation, "task_a", held_by, (key, "fact_stale"), &case);
            assert_eq!(source(&evaluation), None, "{case}: {evaluation:#?}");
            // The reading comes, and the candidate it was asked for runs.
            let read = i64::try_from(value).expect("a small amount");
            world.read_at(key, read, NOW - MINUTE_MS);
            let evaluation = world.evaluate();
            assert_eq!(dispatched(&evaluation), [("task_a", A)], "{case}: read");
            assert!(requested(&evaluation).is_empty(), "{case}: read");
        }

        for (case, record, others, row, marked, said) in [
            (
                "the booked value is short too",
                floor + 100,
                false,
                in_force(floor + 15, floor + 10),
                true,
                Some(json!("book")),
            ),
            (
                "no mark",
                floor + 100,
                false,
                in_force(gained, floor + 10),
                false,
                Some(json!("book")),
            ),
            (
                "the record alone is short, no mark",
                floor + 30,
                true,
                in_force(gained, floor + 30),
                false,
                None,
            ),
        ] {
            let mut world = world(record);
            if others {
                world.tasks = vec![ran("task_b", SET_AT - MINUTE_MS)];
            }
            if marked {
                world.cover(key, row);
            } else {
                world.book(key, row);
            }
            let evaluation = world.evaluate();
            assert!(
                dispatched(&evaluation).is_empty() && requested(&evaluation).is_empty(),
                "{pool}, {case}: {evaluation:#?}"
            );
            assert_eq!(source(&evaluation), said, "{pool}, {case}");
        }
    }

    // A reading would lift the hold only where nothing else holds it: the same row's hard line and a
    // reserve of the same pool, which the booked value, 250 − 20 = 230, keeps at 200 and not at 300; two
    // reserves, the other short of what no book says.
    let lined = |at_least: u64| {
        let mut task = spending(LINED);
        task["reserves"] = json!([{"pool_id": LINED, "at_least": at_least}]);
        task
    };
    let mut two = reserving("task_a", STOCK, 20, 100);
    two["reserves"]
        .as_array_mut()
        .expect("the reserves")
        .push(json!({"pool_id": GOAL, "at_least": 500}));
    for (task, key, asks) in [
        (lined(200), LINED_KEY, true),
        (lined(300), LINED_KEY, false),
        (two, STOCK_KEY, false),
    ] {
        let mut world = World::new(vec![task.clone()]);
        world.read(GOAL_KEY, 200);
        world.read(key, 200);
        world.cover(key, in_force(250, 110));
        let evaluation = world.evaluate();
        assert_eq!(
            !requested(&evaluation).is_empty(),
            asks,
            "{task}: {evaluation:#?}"
        );
        assert_eq!(
            last(decision(&evaluation, "task_a", A))
                .outcome
                .is(PolicyCode::FactRefreshPending),
            asks
        );
    }

    // Held by a line a person set and by another pool's hard line at once, each pool read at 130 and
    // short by its record's reading alone, 130 − 30 − 20 = 80: both keys are asked for. With the hard
    // line's pool short by its row too, 110 − 20 = 90, no reading would let it run: none is.
    let spent = |amount: u64| json!([consume(CURRENCY, amount), consume(LINED, amount)]);
    let lines = judged_of(22_000, "task_a", hourly(), spent(20));
    let never = rule("task_b", read_at_least(NEVER_KEY, 1), spent(30), json!([]));
    for (left, asked) in [(130, vec![CURRENCY_KEY, LINED_KEY]), (110, Vec::new())] {
        let mut world = World::new(vec![lines.clone(), never.clone()])
            .with_goals(vec![goal("line", CURRENCY, 100)]);
        for key in [CURRENCY_KEY, LINED_KEY] {
            world.read(key, 130);
        }
        world.latest_run("task_b", (SET_AT - 20 * MINUTE_MS, Some(SET_AT)), Some(3));
        world.cover(CURRENCY_KEY, in_force(130, 130));
        world.cover(LINED_KEY, in_force(left, left));
        let evaluation = world.evaluate();
        assert!(
            has(
                decision(&evaluation, "task_a", A),
                PolicyCode::PolicyBenefitNonpositive
            ),
            "{left}: {evaluation:#?}"
        );
        let keys = requested(&evaluation);
        let keys = keys.iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>();
        assert_eq!(keys, asked, "{left}: {evaluation:#?}");
    }
}

// t7. A run that took nothing is not sent again by its booking. `task_a`, due while its pool holds 30,
// is dispatched on 200 with the no-progress guard on, told five turns, and its run is booked. Having
// taken nothing it leaves the row at 200, set after it: the pool is known, the trigger true, and the
// guard holds the pair, exactly as after a true reading of 200. Having taken 20 it goes on. Without
// the mark either waits for a reading.
#[test]
fn t7_a_run_that_took_nothing_is_not_sent_again_by_its_booking() {
    let round = |give: fn(&mut World, GivenBookState), left: u64| {
        let mut task = reserving("task_a", STOCK, 20, 100);
        task["trigger"] = projected_at_least(STOCK, 30);
        let mut world = World::new(vec![task]);
        world.read(STOCK_KEY, 200);
        let first = world.round();
        assert_eq!(
            passed(&first, "task_a").and_then(|told| told.turns),
            Some(5),
            "{first:#?}"
        );
        world.admit(&first, "task_a");
        let ended = world.now + 10 * MINUTE_MS;
        world.note("task_a", (world.now, Some(ended)), &told(Some(5), &[]));
        let row = GivenBookState::in_force(200, 200, 200 - left, left, ended);
        give(&mut world, row);
        world.now += HOUR_MS;
        world.round()
    };
    let cover: fn(&mut World, GivenBookState) = |world, row| world.cover(STOCK_KEY, row);
    let book: fn(&mut World, GivenBookState) = |world, row| world.book(STOCK_KEY, row);
    let read: fn(&mut World, GivenBookState) = |world, row| {
        let GivenBookState::InForce {
            value,
            as_of_unix_ms,
            ..
        } = row
        else {
            panic!("a row in force: {row:?}");
        };
        let value = i64::try_from(value).expect("a small amount");
        world.read_at(STOCK_KEY, value, as_of_unix_ms);
    };
    for (case, give) in [("the row", cover), ("a true reading", read)] {
        let idle = round(give, 200);
        assert!(dispatched(&idle).is_empty(), "{case}: {idle:#?}");
        assert!(
            last(decision(&idle, "task_a", A))
                .outcome
                .is(PolicyCode::PolicyNoProgress),
            "{case}: {idle:#?}"
        );
        assert!(requested(&idle).is_empty(), "{case}: {idle:#?}");
        let spent = round(give, 180);
        assert_eq!(dispatched(&spent), [("task_a", A)], "{case}: {spent:#?}");
    }
    for left in [200, 180] {
        let unread = round(book, left);
        assert_eq!(
            requested(&unread),
            [(STOCK_KEY.to_owned(), "fact_stale".to_owned())],
            "{left}: {unread:#?}"
        );
    }
}

// t8 (the coordinator's supplement E). A chain is judged at its head, which declares the 20 the whole
// chain takes and is told its turns, though it only goes to the page: `task_step` follows it and
// `task_last`, which follows that one, takes them and books them. Minutes count from the head's
// dispatch; its run ends at 3. The pool is known (a trigger on it is decided) only once the chain has
// gone by and the row was set since:
// - not while the head runs, nor after it with nothing booked since, nor with a row another task's run
//   set at 2, though the head ended after that; nor once another task's run set it at 7 while the rest
//   of the chain is still to come, step by step: `task_step` not run, run; `task_last` running, failed;
// - known once `task_last` succeeded and booked, and still once another run set the row again;
// - unknown again once the head is sent on its next round;
// - known at once where the head's own end set the row: it took what it declares itself, and what
//   follows it holds nothing back;
// - and a step the instance's override turns off is waited for by nobody.
#[test]
fn t8_a_chain_s_head_is_covered_once_the_run_that_takes_has_gone_by() {
    let follows = |task_id: &str| {
        json!({
            "kind": "all",
            "predicates": [
                hourly(),
                {
                    "kind": "dependency_completed",
                    "task_id": task_id,
                    "terminal_states": ["succeeded"],
                    "since_own_run": true
                }
            ]
        })
    };
    let chain = |off: bool| {
        let mut last = rule("task_last", follows("task_step"), json!([]), json!([]));
        if off {
            last["instance_overrides"] = json!([{
                "instance_id": A,
                "enabled": false,
                "priority": null,
                "strategic_weight_milli": null,
                "load_profile": null
            }]);
        }
        World::new(vec![
            judged("task_head", hourly(), json!([consume(LINED, 20)])),
            rule("task_step", follows("task_head"), json!([]), json!([])),
            last,
            rule(
                "task_reads",
                projected_at_least(LINED, 1),
                json!([]),
                json!([]),
            ),
        ])
    };
    let start = READ_AT + 5 * MINUTE_MS;
    let at = |minute: u64| start + minute * MINUTE_MS;
    let step = |task_id: &str, minute: u64, state: Option<TaskTerminalState>| {
        let mut run = ran(task_id, at(minute));
        run.terminal_state = state;
        run
    };
    let done = Some(TaskTerminalState::Succeeded);
    // When the head was dispatched, whether it ended (three minutes on), the runs after it, when the
    // row was last set (by the head's own end where it says so, else by another run), and whether the
    // pool is known.
    let (own, another) = (true, false);
    let cases = [
        ("the head runs", 0, false, vec![], (2, another), false),
        ("nothing booked since", 0, true, vec![], (0, another), false),
        ("another booked first", 0, true, vec![], (2, another), false),
        ("the step is to come", 0, true, vec![], (7, another), false),
        (
            "the last step is to come",
            0,
            true,
            vec![step("task_step", 4, done)],
            (7, another),
            false,
        ),
        (
            "the last step runs",
            0,
            true,
            vec![step("task_step", 4, done), step("task_last", 8, None)],
            (7, another),
            false,
        ),
        (
            "the last step failed",
            0,
            true,
            vec![
                step("task_step", 4, done),
                step("task_last", 8, Some(TaskTerminalState::Failed)),
            ],
            (12, another),
            false,
        ),
        (
            "the last step took it",
            0,
            true,
            vec![step("task_step", 4, done), step("task_last", 8, done)],
            (12, another),
            true,
        ),
        (
            "another run booked since",
            0,
            true,
            vec![step("task_step", 4, done), step("task_last", 8, done)],
            (18, another),
            true,
        ),
        (
            "the head's next round",
            14,
            true,
            vec![step("task_step", 4, done), step("task_last", 8, done)],
            (18, another),
            false,
        ),
        ("the head took it itself", 0, true, vec![], (3, own), true),
    ];
    let judge = |mut world: World,
                 (head, ended): (u64, bool),
                 mut runs: Vec<TaskRuntimeSnapshot>,
                 (set, by_head): (u64, bool)| {
        world.read(LINED_KEY, 400);
        runs.push(step("task_head", head, done.filter(|_| ended)));
        world.tasks = runs;
        let end = ended.then(|| at(head + 3));
        world.note("task_head", (at(head), end), &told(Some(3), &[]));
        let row = GivenBookState::InForce {
            value: 340,
            spendable: 340,
            as_of_unix_ms: at(set),
        };
        let run = run_of("task_head", at(head));
        world.cover_by(LINED_KEY, row, if by_head { &run } else { ANOTHER_RUN });
        let evaluation = world.evaluate();
        suggested(&evaluation, "task_reads")
    };
    let unread = [(LINED_KEY.to_owned(), "fact_stale".to_owned())];
    for (case, head, ended, runs, set, known) in cases {
        let asked = judge(chain(false), (head, ended), runs, set);
        assert_eq!(asked.is_empty(), known, "{case}: {asked:?}");
        assert!(known || asked == unread, "{case}: {asked:?}");
    }
    let gone_by = vec![step("task_step", 4, done)];
    let turned_off = judge(chain(true), (0, true), gone_by, (7, another));
    assert!(turned_off.is_empty(), "{turned_off:?}");
}
