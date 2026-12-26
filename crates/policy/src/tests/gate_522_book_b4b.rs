// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-3 gate tests (the coordinator's rulings of 12-26 on B4b;
// contracts/scheduling/README.md, "Pool lines", *A run its row covers*, and "Fact Refresh", *A gain no
// reading showed*), over the world of `gate_522_book_b4a`: what the mark that a key's row covers the
// runs before it changes of an evaluation, and what it does not.
// - t1: without the mark, nothing;
// - t2, t3: what a spending gate lets through, in the ruling's two parts;
// - t4, t8: which run a row covers, of a chain too;
// - t5: what a run gave, counted once;
// - t6: the reading a held candidate asks for when a gain only booked is all it lacks;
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

impl World {
    /// [`World::book`] of a row the host marks as covering the runs before it.
    fn cover(&mut self, key: &str, state: GivenBookState) {
        self.books.get_or_insert_default().give_covering(
            A,
            key,
            GivenBook {
                record_observed_at_unix_ms: READ_AT,
                state,
            },
        );
    }

    /// The host notes a dispatch of `task_id` on `instance-a` that recorded `outcome`, with when it was
    /// admitted and when its run ended.
    fn note(&mut self, task_id: &str, (at, ended): (u64, Option<u64>), outcome: &Outcome) {
        self.handed
            .note_dispatch_at(task_id, A, at, ended, [outcome]);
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
// regenerates, the default lines, a line a person set) and, of each, 81 sequences of four rounds an
// hour apart: three starting amounts; `task_a`'s run makes none, one or all of the turns it was told;
// another task's run beside it (none, one that took nothing of the 30 it declares, one that took them);
// and a gain booked in the first two rounds (none, a real one, one that never came). Beside each round
// stands what the key truly holds. The one input is judged twice: with the row marked, and with no
// book and the key's record what a reading at the row's last setting would truly have shown. Then:
// 1. what passes with the row passes on the true reading;
// 2. told no larger an allowance and no more turns;
// 3. all the turns it is told leave the pool, in truth, at the gate's floor or above (the default
//    lines bound no turns: there the one run it is judged by does);
// 4. for each gate, rounds in which both pass and rounds in which the row alone holds were met, and
//    rounds without the mark that hold what it lets through, so none of this is empty.
// One candidate and no amount at a pool's trigger line, as in B4a's t3 and for its reason.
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
        for (start, turns, others, gain) in sequences() {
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
                let now = world.now;
                if let Some(run) = with {
                    let most = run
                        .turns
                        .unwrap_or_else(|| panic!("{case}: every run here is told its turns"));
                    let most = i64::try_from(most).expect("at most a thousand turns");
                    let holds = kept.at(now);
                    let judged_by = if gate.bounds { most } else { 1 };
                    assert!(
                        holds - 20 * judged_by >= gate.floor,
                        "{case}: {holds} held, {most} turns told"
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
                    let made = match turns {
                        Turns::None => 0,
                        Turns::One => 1,
                        Turns::All => most.min(holds / 20),
                    };
                    let ended = now + 10 * MINUTE_MS;
                    kept.take(20 * made, ended);
                    if gate.pool == PLAIN {
                        lined.take(made, ended);
                    }
                    world.note("task_a", (now, Some(ended)), &told(run.turns, &[]));
                    world.tasks.retain(|state| state.task_id != "task_a");
                    world.tasks.push(ran("task_a", now));
                }
                if round < 2 {
                    if let Some(took) = others {
                        let ended = now + 20 * MINUTE_MS;
                        kept.take(took.min(kept.at(ended)), ended);
                        world.tasks.retain(|state| state.task_id != "task_b");
                        world.tasks.push(ran("task_b", now + 15 * MINUTE_MS));
                    }
                    if let Some(real) = gain {
                        kept.gain(40, real, now + 30 * MINUTE_MS);
                    }
                }
                world.now += HOUR_MS;
            }
        }
        assert!(
            both > 0 && row_alone > 0 && spared > 0,
            "{}: {both} {row_alone} {spared}",
            gate.name
        );
    }
    assert_eq!(pairs, 6 * 81 * 4);
}

/// How many of the turns it was told `task_a`'s run makes.
#[derive(Debug, Clone, Copy)]
enum Turns {
    None,
    One,
    All,
}

/// One of t2's sequences: what the pool holds above the gate's floor when it is read, the turns
/// `task_a`'s runs make, what the other task's runs take when there are any, and whether a booked gain
/// was real when there is one.
type Sequence = (i64, Turns, Option<i64>, Option<bool>);

fn sequences() -> Vec<Sequence> {
    let mut listed = Vec::new();
    for start in [60, 130, 250] {
        for turns in [Turns::None, Turns::One, Turns::All] {
            for others in [None, Some(0), Some(30)] {
                for gain in [None, Some(true), Some(false)] {
                    listed.push((start, turns, others, gain));
                }
            }
        }
    }
    listed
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
// reading asked for. Covered: a run dispatched before the row was set, a millisecond before it too.
// Not: one dispatched at that very instant or after it, one that has not ended, one whose dispatch time
// the host did not note, one of another instance. Nor does a row cover anything that is not marked,
// that stopped, that rests on another record than the pool's, or whose record expired; nor one of a
// list's key: the pool read from the list stays unread as it does without a book, where the same run
// leaves a pool read from a fact known.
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
    for (case, dispatched_at, ended, covered) in [
        ("before the row was set", before, Some(SET_AT), true),
        (
            "a millisecond before",
            SET_AT - 1,
            Some(SET_AT + MINUTE_MS),
            true,
        ),
        ("as it was set", SET_AT, Some(SET_AT + MINUTE_MS), false),
        (
            "after it was set",
            SET_AT + MINUTE_MS,
            Some(SET_AT + 2 * MINUTE_MS),
            false,
        ),
        ("still running", before, None, false),
    ] {
        let mut world = world();
        world.tasks = vec![ran("task_b", dispatched_at)];
        world.note("task_b", (dispatched_at, ended), &spent);
        world.cover(STOCK_KEY, row);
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
            world
                .handed
                .note_dispatch_at("task_b", B, at, Some(SET_AT), [spent]);
            world.cover(STOCK_KEY, in_force(110, 110));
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

/// A need's holding of `amount`, known until something else is read.
fn held(amount: u64) -> NeedHolding {
    NeedHolding::Known {
        held: amount,
        fresh_until_unix_ms: None,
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

// t6. The reading a held candidate asks for when a gain only booked is all it lacks. `task_a` spends 20
// a run above a floor F: a reserve, a written hard line, the default one, a line a person set. The
// row's amount without the gain leaves it below F, the booked value above: it is held all the same,
// its gate's reason says `book_gain_unread`, and the key's reading is asked for and dispatched in the
// same round; also where the record's reading, less another task's run, is the lower amount. Once the
// key is read at the booked value it runs and nothing is asked. Nothing is asked either, and the reason
// says what it says without the mark: with the booked value short too; without the mark; and where the
// record's reading alone is short, the row passing without the gain.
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
                "the record alone is short",
                floor + 30,
                true,
                in_force(gained, floor + 50),
                true,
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

    // A gain is all it lacks only where nothing else holds it: the same row's hard line and a reserve of
    // the same pool, which the booked value, 250 − 20 = 230, keeps at 200 and not at 300; two reserves,
    // the other short of what no book says.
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
// - not while the head runs, nor after it with nothing booked since, nor once another task's run set the
//   row at 7 while the rest of the chain is still to come, step by step: `task_step` not run, run;
//   `task_last` running, failed;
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
    // When the head was dispatched, whether it ended (three minutes on), the runs after it, and when
    // the row was last set.
    let cases = [
        ("the head runs", 0, false, vec![], 2, false),
        ("nothing was booked since", 0, true, vec![], 0, false),
        ("the step is to come", 0, true, vec![], 7, false),
        (
            "the last step is to come",
            0,
            true,
            vec![step("task_step", 4, done)],
            7,
            false,
        ),
        (
            "the last step runs",
            0,
            true,
            vec![step("task_step", 4, done), step("task_last", 8, None)],
            7,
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
            12,
            false,
        ),
        (
            "the last step took it",
            0,
            true,
            vec![step("task_step", 4, done), step("task_last", 8, done)],
            12,
            true,
        ),
        (
            "another run booked since",
            0,
            true,
            vec![step("task_step", 4, done), step("task_last", 8, done)],
            18,
            true,
        ),
        (
            "the head's next round",
            14,
            true,
            vec![step("task_step", 4, done), step("task_last", 8, done)],
            18,
            false,
        ),
        ("the head took it itself", 0, true, vec![], 3, true),
    ];
    let judge =
        |mut world: World, head: u64, ended: bool, mut runs: Vec<TaskRuntimeSnapshot>, set: u64| {
            world.read(LINED_KEY, 400);
            runs.push(step("task_head", head, done.filter(|_| ended)));
            world.tasks = runs;
            let end = ended.then(|| at(head + 3));
            world.note("task_head", (at(head), end), &told(Some(3), &[]));
            world.cover(
                LINED_KEY,
                GivenBookState::InForce {
                    value: 340,
                    spendable: 340,
                    as_of_unix_ms: at(set),
                },
            );
            let evaluation = world.evaluate();
            suggested(&evaluation, "task_reads")
        };
    let unread = [(LINED_KEY.to_owned(), "fact_stale".to_owned())];
    for (case, head, ended, runs, set, known) in cases {
        let asked = judge(chain(false), head, ended, runs, set);
        assert_eq!(asked.is_empty(), known, "{case}: {asked:?}");
        assert!(known || asked == unread, "{case}: {asked:?}");
    }
    let turned_off = judge(chain(true), 0, true, vec![step("task_step", 4, done)], 7);
    assert!(turned_off.is_empty(), "{turned_off:?}");
}
