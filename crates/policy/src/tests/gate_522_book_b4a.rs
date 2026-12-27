// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4a-2 gate tests (the coordinator's rulings of 12-26 and the plan they take;
// contracts/scheduling/README.md, "Fact Refresh", "Task Reserves", "Pool lines", "Net benefit within
// a tier", "No-progress guard", "Self-read fact probe"; contracts/resource-targets.md): an
// evaluation given the resource books of its instances reads them.
// - every reader that spends nothing reads a key whose row is in force at its booked value;
// - the spending gates read the lower of the record's reading and the row's spendable value, each
//   less the consumption it does not show, a reserve by its own count of it, so what one of them lets
//   through a reading of exactly the row's spendable value would let through too;
// - a key whose row stopped is unknown (`fact_stale`) for every reader, and its reading is asked
//   for, by the gates, the selection document and a run whose turns a goal on it bounds too;
// - a row counts only as long as the record it rests on;
// - without a book every evaluation is the one of before.
//
// The catalog is neutral and V2, on `instance-a` (and `instance-b` in t9). Each pool below takes its
// amount from readings of `resource.<name>`, observed an hour before NOW; a row is last set half an
// hour before NOW unless a test says otherwise. The host is not here: a test gives the rows itself.
// Every expected value is computed from the rulings, never from what the code does. Names are made
// up; no clock is read.

use std::collections::{BTreeMap, BTreeSet};

use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{Initiator, RESOURCE_TARGETS_FACT_KEY, RuntimeChannel};
use serde_json::{Value, json};

use super::selection_catalog::{
    DAY_MS, HOUR_MS, NOW, drop_candidate, fact, field_ref, identity_term, instance, integer_field,
    selection,
};
use crate::resource_targets::SpendValues;
use crate::{
    CandidateEligibility, CappedMemory, CatalogDocumentSource, CatalogSources, ChainHandoverInputs,
    CompiledCatalog, CompletedActivityWindow, DecisionReason, DispatchIntent, EvaluationFacts,
    EvaluationResources, EvaluationTime, FACT_REFRESH_TASK_ID, FactRefreshInputs,
    FactRefreshReader, FactRefreshSettings, FactValue, GivenBook, GivenBookState, GivenBooks,
    GivenPoolReadings, HandedRuns, HostResourceSnapshot, InstanceHolds, InstancePoolLines,
    InstanceRecordNeeds, LeftOutFacts, NeedHolding, NeedsProjection, NoProgressGuards,
    NoProgressMemory, ObservedFact, OwedReruns, PolicyCode, PolicyEvaluation,
    PolicyEvaluationError, PoolNeed, PoolNeedKind, RecordNeeds, RemedyPlan, RunSlots,
    SCHEDULING_SCHEMA_VERSION_V2, SchedulingDecisionState, ScopeSelector, TargetSetter,
    TaskDecision, TaskRuntimeSnapshot, TaskTerminalState, check_resource_targets, clock_slot_live,
    compile_catalog, evaluate_with_left_out_facts, parse_resource_targets, pool_projection_steps,
    project_fact_pools_with_readings,
};

// Workflow #522 BOOK-B5-1: what a view of the pools says of these books, over this module's world.
#[path = "gate_522_book_b5.rs"]
mod gate_522_book_b5;

// Workflow #522 BOOK-B4b-3: the runs told their turns that a row covers, over this module's world.
#[path = "gate_522_book_b4b.rs"]
mod gate_522_book_b4b;

// Workflow #522 BOOK-B4b, the chain's head: which task only hands a key on to the steps after it, over
// this module's catalog.
#[path = "gate_522_book_chain.rs"]
mod gate_522_book_chain;

const A: &str = "instance-a";
const B: &str = "instance-b";
const GAME: &str = "game-a";
const OPERATION: &str = "operation.run";
const READER: &str = "fixture.reader";
/// The sha256 the fixture's needs name as their tables'.
const SHA: &str = "fixture-tables-b4a";
const MINUTE_MS: u64 = 60_000;
/// When the records were observed.
const READ_AT: u64 = NOW - HOUR_MS;
/// When a row was last set.
const SET_AT: u64 = NOW - 30 * MINUTE_MS;

/// A pool of capacity 1000 without a valuation: what the reserves and the predicates read.
const STOCK: &str = "pool.stock";
const STOCK_KEY: &str = "resource.stock";
/// A valued pool of capacity 1000 that writes its lines: stop 900, hard 100, no trigger line.
const LINED: &str = "pool.lined";
const LINED_KEY: &str = "resource.lined";
/// A valued pool of capacity 1000 that writes none: the defaults, a hard line of 0.
const PLAIN: &str = "pool.plain";
const PLAIN_KEY: &str = "resource.plain";
/// A valued pool of capacity 1000 whose capped episode begins at 700: stop 500, hard 100.
const CAPPED: &str = "pool.capped";
const CAPPED_KEY: &str = "resource.capped";
/// A pool whose spending a line governs, 100 000 milli for each 100 units.
const CURRENCY: &str = "pool.currency";
const CURRENCY_KEY: &str = "resource.currency";
/// A pool a goal is on: the step 10, the importance 1000.
const GOAL: &str = "pool.goal";
const GOAL_KEY: &str = "resource.goal";
/// A valued pool of capacity 1000 that gains one unit in six minutes: hard 10, stop 120, trigger 150.
const REGEN: &str = "pool.regen";
const REGEN_KEY: &str = "resource.regen";
const STEP_MS: u64 = 6 * MINUTE_MS;
/// A pool that gains to its capacity at once, its capacity read from [`STOCK_KEY`].
const BOUNDED: &str = "pool.bounded";
const BOUNDED_KEY: &str = "resource.bounded";
/// A fact no pool is read from, and one that is always 0.
const OTHER_KEY: &str = "resource.other";
const NEVER_KEY: &str = "resource.never";

// t1. The switch off is the evaluation of before. A round that reads every kind of reader (a `fact`
// and a projection trigger, a reserve, written lines, a line in effect, a goal) is the same bytes with
// no books given, with empty books given and, every amount known, with the books of `instance-a` in
// use and no row given; so are the guard the round's admitted dispatch arms, on a key its trigger
// read, the idle plan's pool steps and a clock slot's liveness. None of it says a value came from a
// book, and the reserve gate's and the false trigger's reasons carry the values of before and nothing
// else.
#[test]
fn t1_without_a_book_every_evaluation_is_the_one_before() {
    let world = |books: Option<GivenBooks>| {
        let mut world = World::new(vec![
            rule(
                "task_goal",
                read_at_least(GOAL_KEY, 1),
                json!([]),
                json!([produce(GOAL, 10)]),
            ),
            reserving("task_held", STOCK, 20, 190),
            judged("task_lined", hourly(), json!([consume(LINED, 20)])),
            judged("task_line", hourly(), json!([consume(CURRENCY, 20)])),
            rule(
                "task_projected",
                projected_at_least(REGEN, 100),
                json!([]),
                json!([]),
            ),
            rule(
                "task_undue",
                read_at_least(STOCK_KEY, 201),
                json!([]),
                json!([]),
            ),
        ])
        .with_goals(vec![goal("line", CURRENCY, 100), goal("stock", GOAL, 300)]);
        for (key, value) in [
            (STOCK_KEY, 200),
            (LINED_KEY, 200),
            (CURRENCY_KEY, 90),
            (GOAL_KEY, 100),
            (REGEN_KEY, 100),
        ] {
            world.read(key, value);
        }
        world.books = books;
        world
    };
    let mut before = world(None);
    let first = before.round();
    let text = serde_json::to_string(&first).expect("the evaluation serializes");
    for word in ["pool_amount_source", "fact_keys", "held_source", "book"] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    let held = decision(&first, "task_held", A);
    assert_values(
        last(held),
        &[
            ("pool_id", json!(STOCK)),
            ("reserve_at_least", json!(190)),
            ("amount_after", json!(180)),
        ],
    );
    assert_values(last(decision(&first, "task_undue", A)), &[]);
    before.admit(&first, "task_goal");
    assert!(before.guards.armed("task_goal", A).is_some());

    let mut switched = GivenBooks::default();
    switched.use_on(A);
    for (label, books) in [("empty", GivenBooks::default()), ("in use", switched)] {
        let mut other = world(Some(books));
        let same = other.round();
        assert_eq!(bytes(&same), bytes(&first), "{label}");
        other.admit(&same, "task_goal");
        assert_eq!(other.guards, before.guards, "{label}: the guards");
        assert_eq!(other.steps(), before.steps(), "{label}: the idle plan");
        assert_eq!(
            other.live("task_undue"),
            before.live("task_undue"),
            "{label}: a clock slot"
        );
    }
}

// t2. A row in force is what every reader that spends nothing reads. The record reads 200, the row
// 110: a `fact` and a projection trigger at 150 are false where they were true, and a clock slot of
// the task is not live; the selection document scores the field 110 where it scored 200. A goal of
// 300 on a pool whose record reads 100 and whose row 250 lacks 50, not 200: its item, what the
// dispatch is told and the needs' holding say so. The no-progress guard of a run admitted on 200 is
// released by the row's 170, holds while the row says 200, and holds without a book.
#[test]
fn t2_a_row_in_force_is_what_triggers_goals_and_the_guard_read() {
    for trigger in [
        read_at_least(STOCK_KEY, 150),
        projected_at_least(STOCK, 150),
    ] {
        let mut world = World::new(vec![rule("task_a", trigger, json!([]), json!([]))]);
        world.read(STOCK_KEY, 200);
        assert_eq!(dispatched(&world.evaluate()), [("task_a", A)]);
        assert!(world.live("task_a"));
        world.book(STOCK_KEY, in_force(110, 110));
        let booked = world.evaluate();
        assert!(dispatched(&booked).is_empty(), "{booked:#?}");
        assert!(
            last(decision(&booked, "task_a", A))
                .outcome
                .is(PolicyCode::TriggerFalse)
        );
        assert!(!world.live("task_a"));
    }

    let mut scored = World::of(catalog(
        vec![rule("task_a", hourly(), json!([]), json!([]))],
        pools(),
        json!([]),
        Some(&selection(
            vec![integer_field(STOCK_KEY)],
            Vec::new(),
            Vec::new(),
            vec![identity_term(
                "term.stock",
                field_ref(STOCK_KEY),
                drop_candidate(),
            )],
        )),
    ));
    scored.read(STOCK_KEY, 200);
    assert_eq!(effective(&scored.evaluate(), "task_a"), Some(200));
    scored.book(STOCK_KEY, in_force(110, 110));
    assert_eq!(effective(&scored.evaluate(), "task_a"), Some(110));

    let mut aimed = World::new(vec![producer(100)]).with_goals(vec![goal("stock", GOAL, 300)]);
    aimed.read(GOAL_KEY, 100);
    for (row, item, gap, holding) in [
        (None, "current=100 at_least=300 gap=200", 200, 100),
        (
            Some(in_force(250, 100)),
            "current=250 at_least=300 gap=50",
            50,
            250,
        ),
    ] {
        if let Some(row) = row {
            aimed.book(GOAL_KEY, row);
        }
        let evaluation = aimed.evaluate();
        let entry = decision(&evaluation, "task_p", A);
        let said = &reason(entry, PolicyCode::ResourceTargets).detail;
        assert!(said.contains(item), "{item}: {said}");
        assert_eq!(
            reason(entry, PolicyCode::PolicyDispatchParameters)
                .outcome
                .value("gaps_remaining"),
            Some(&json!([{"effect_index": 0, "gap_remaining": gap}]))
        );
        assert_eq!(
            aimed.holding(GOAL),
            NeedHolding::Known {
                held: holding,
                fresh_until_unix_ms: None,
                booked: row.is_some(),
            }
        );
    }

    for (row, held) in [
        (None, true),
        (Some(in_force(200, 200)), true),
        (Some(in_force(170, 170)), false),
    ] {
        let mut world = World::new(vec![rule(
            "task_a",
            read_at_least(STOCK_KEY, 30),
            json!([consume(STOCK, 30)]),
            json!([]),
        )]);
        world.read(STOCK_KEY, 200);
        let first = world.round();
        world.admit(&first, "task_a");
        world.now += 5 * MINUTE_MS;
        if let Some(row) = row {
            world.book(STOCK_KEY, row);
        }
        let second = world.round();
        assert_eq!(
            has(decision(&second, "task_a", A), PolicyCode::PolicyNoProgress),
            held,
            "{row:?}: {second:#?}"
        );
        assert_eq!(dispatched(&second).is_empty(), held, "{row:?}");
    }
}

// t3 (ruling 1). No spending gate lets through with the book what it holds without. First the case
// the rule is written for: the record reads 200, `task_b` ran three times on it (30 a run, booked:
// the row holds 110), `task_a` reserves 100 and consumes 20. The record's reading counts `task_b`'s
// latest dispatch alone, 200 − 20 − 30 = 150: without the row the reserve lets it run, which leaves
// 90 in truth. With the row 110 − 20 = 90 is below 100: held.
//
// Then every gate over a spread of amounts: the reserve, written lines (the hard line), the default
// lines (a hard line of 0) and a line a person set, each with the record's value, a gain and a loss a
// page showed, a gain and losses only booked, the task itself never dispatched, dispatched before the
// row was set or after, and another consumer dispatched before it was set or after. Whenever the task
// passes with the row it passes without it, told no larger an allowance and no more turns; and with
// the row stopped it never passes. (One candidate, and no amount at a pool's trigger line. Of two
// candidates the row may hold the one that held the other, and at the head of a capped episode the
// turns are those that end it, a bound a lower amount outside one does not have: differences the
// contract allows. What a run takes after another is t13's, the turns a goal bounds t15's.)
#[test]
fn t3_no_spending_gate_passes_with_a_book_what_it_holds_without() {
    let mut world = World::new(vec![
        reserving("task_a", STOCK, 20, 100),
        rule(
            "task_b",
            read_at_least(NEVER_KEY, 1),
            json!([consume(STOCK, 30)]),
            json!([]),
        ),
    ]);
    world.read(STOCK_KEY, 200);
    world.tasks = vec![ran("task_b", SET_AT - MINUTE_MS)];
    assert_eq!(dispatched(&world.evaluate()), [("task_a", A)]);
    world.book(
        STOCK_KEY,
        GivenBookState::in_force(200, 200, 90, 110, SET_AT),
    );
    let booked = world.evaluate();
    assert!(dispatched(&booked).is_empty(), "{booked:#?}");
    assert_eq!(
        last(decision(&booked, "task_a", A))
            .outcome
            .value("amount_after"),
        Some(&json!(90))
    );
    assert_no_gate_passes_more(World::book);
}

/// t3's spread over every gate, each row given by `give`: whenever `task_a` passes with its pool's key's
/// row in force it passes without it, told no larger an allowance and no more turns, and with the row
/// stopped it never passes.
fn assert_no_gate_passes_more(give: impl Fn(&mut World, &str, GivenBookState)) {
    let mut on_a_line = judged_of(10_000, "task_a", hourly(), json!([consume(CURRENCY, 20)]));
    on_a_line["reserves"] = json!([{"pool_id": CURRENCY, "at_least": 10}]);
    let gates = [
        (
            "the reserve",
            STOCK,
            STOCK_KEY,
            reserving("task_a", STOCK, 20, 100),
        ),
        (
            "the hard line",
            LINED,
            LINED_KEY,
            judged("task_a", hourly(), json!([consume(LINED, 20)])),
        ),
        (
            "the default lines",
            PLAIN,
            PLAIN_KEY,
            judged("task_a", hourly(), json!([consume(PLAIN, 20)])),
        ),
        ("a line in effect", CURRENCY, CURRENCY_KEY, on_a_line),
    ];
    for (gate, pool, key, task) in gates {
        let mut world = World::new(vec![
            task,
            rule(
                "task_b",
                read_at_least(NEVER_KEY, 1),
                json!([consume(pool, 30)]),
                json!([]),
            ),
        ])
        .with_goals(vec![goal("line", CURRENCY, 100)]);
        let (mut both, mut tighter) = (0, 0);
        for (record, seen, booked_gain, booked_loss) in amounts() {
            // `seen`: what an adjustment read from a page since the base, already in the record.
            let base = record - seen;
            let (gains, losses) = (seen.max(0) + booked_gain, (-seen).max(0) + booked_loss);
            let value = base + gains - losses;
            if base < 0 || value < 0 {
                continue;
            }
            for own in [None, Some(SET_AT - MINUTE_MS), Some(SET_AT + MINUTE_MS)] {
                for others in [SET_AT - MINUTE_MS, SET_AT + MINUTE_MS] {
                    let case = format!(
                        "{gate}: {record} {seen} {booked_gain} {booked_loss} {own:?} {others}"
                    );
                    world.readings.clear();
                    world.read(key, record);
                    world.tasks = own
                        .map(|at| ran("task_a", at))
                        .into_iter()
                        .chain([ran("task_b", others)])
                        .collect();
                    world.books = None;
                    let without = passed(&world.evaluate(), "task_a");
                    give(
                        &mut world,
                        key,
                        GivenBookState::in_force(
                            unsigned(record),
                            unsigned(base),
                            unsigned(losses),
                            unsigned(value),
                            SET_AT,
                        ),
                    );
                    let with = passed(&world.evaluate(), "task_a");
                    give(&mut world, key, stopped());
                    assert_eq!(passed(&world.evaluate(), "task_a"), None, "stopped, {case}");
                    match (with, without) {
                        (None, None) => {}
                        (None, Some(_)) => tighter += 1,
                        (Some(told), Some(before)) => {
                            both += 1;
                            assert!(
                                within(told.allowance, before.allowance)
                                    && within(told.turns, before.turns),
                                "{case}: {told:?} {before:?}"
                            );
                        }
                        (Some(told), None) => {
                            panic!("{case}: held without the row, told {told:?} with it")
                        }
                    }
                }
            }
        }
        assert!(both > 0 && tighter > 0, "{gate}: {both} {tighter}");
    }
}

// t4. What the gates may count on. A gain a page showed stays spendable, as it was in the record's
// reading; one only booked is not; a loss a page showed is taken once. The numbers of the row first,
// then the reserve gate on them: a reserve of 200 and a run of 25. The record reads 230, 30 of them an
// adjustment's gain, and 50 more were booked: 230 − 25 = 205 passes. The record reads 200 and 50 were
// booked: the trigger reads 250, the gate 200 − 25 = 175, held.
#[test]
fn t4_an_adjustment_s_gain_stays_spendable_a_booked_gain_does_not() {
    // The record, the base, the losses, the value, and what may be spent.
    for (record, base, losses, value, spendable) in [
        (200, 200, 90, 110, 110),
        (230, 200, 0, 280, 230),
        (200, 200, 0, 250, 200),
        (170, 200, 30, 170, 170),
        (170, 200, 50, 150, 150),
        (230, 200, 40, 190, 190),
        (10, 10, 30, 0, 0),
    ] {
        assert_eq!(
            GivenBookState::in_force(record, base, losses, value, SET_AT),
            GivenBookState::InForce {
                value,
                spendable,
                as_of_unix_ms: SET_AT
            }
        );
    }
    let mut task = reserving("task_a", STOCK, 25, 200);
    task["trigger"] = read_at_least(STOCK_KEY, 240);
    let mut world = World::new(vec![task]);
    world.read(STOCK_KEY, 230);
    world.book(
        STOCK_KEY,
        GivenBookState::in_force(230, 200, 0, 280, SET_AT),
    );
    assert_eq!(dispatched(&world.evaluate()), [("task_a", A)]);
    world.read(STOCK_KEY, 200);
    world.book(
        STOCK_KEY,
        GivenBookState::in_force(200, 200, 0, 250, SET_AT),
    );
    let booked = world.evaluate();
    let held = decision(&booked, "task_a", A);
    assert!(has(held, PolicyCode::TaskEligible), "{held:#?}");
    assert_eq!(
        last(held).outcome.value("amount_after"),
        Some(&json!(175)),
        "{held:#?}"
    );
}

// t5 (ruling 2). A stopped row is unknown to every reader and its reading is asked for. A task on a
// clock whose reserve, whose pool's written or default lines, or whose document reads the pool is
// held with the reason of its gate and the package that reads the key is dispatched in the same
// round, where without a book it runs; so is a task whose trigger reads the key; and a producer a
// goal lifted is held as not positive and asks for the goal's pool. The needs hold the pool unread.
// Where the books are in use an expired reading behind a reserve is asked for too; where they are not
// it is not, as before. A pair whose own run stopped the row is not held by the no-progress guard,
// which would wait for a reading nobody asks for; once the old value is read again, it is.
#[test]
fn t5_a_stopped_row_is_unknown_to_every_reader_and_its_reading_is_asked_for() {
    let after = format!("task.after.{STOCK}");
    let document = selection(
        vec![integer_field(&after)],
        Vec::new(),
        Vec::new(),
        vec![identity_term(
            "term.after",
            field_ref(&after),
            drop_candidate(),
        )],
    );
    let scored = || {
        World::of(catalog(
            vec![reserving("task_a", STOCK, 20, 100)],
            pools(),
            json!([]),
            Some(&document),
        ))
    };
    let world = |task: Value| World::new(vec![task]);
    let cases = [
        (
            "a reserve",
            STOCK_KEY,
            world(reserving("task_a", STOCK, 20, 100)),
            "resource_reserve_insufficient",
        ),
        (
            "written lines",
            LINED_KEY,
            world(judged("task_a", hourly(), json!([consume(LINED, 20)]))),
            "pool_line_held",
        ),
        (
            "the default lines",
            PLAIN_KEY,
            world(judged("task_a", hourly(), json!([consume(PLAIN, 20)]))),
            "pool_line_held",
        ),
        (
            "the document's field",
            STOCK_KEY,
            scored(),
            "selection_input_unknown",
        ),
        (
            "a fact trigger",
            STOCK_KEY,
            world(rule(
                "task_a",
                read_at_least(STOCK_KEY, 1),
                json!([]),
                json!([]),
            )),
            "trigger_unknown",
        ),
        (
            "a projection trigger",
            STOCK_KEY,
            world(rule(
                "task_a",
                projected_at_least(STOCK, 1),
                json!([]),
                json!([]),
            )),
            "trigger_unknown",
        ),
    ];
    for (reader, key, mut world, held_by) in cases {
        world.read(key, 400);
        assert_eq!(dispatched(&world.evaluate()), [("task_a", A)], "{reader}");
        world.book(key, stopped());
        let evaluation = world.evaluate();
        assert_asked(&evaluation, "task_a", held_by, (key, "fact_stale"), reader);
        // Read again: no row rests on the new record.
        world.read_at(key, 400, NOW - MINUTE_MS);
        assert_eq!(dispatched(&world.evaluate()), [("task_a", A)], "{reader}");
    }

    let mut aimed = World::new(vec![producer(-1)]).with_goals(vec![goal("stock", GOAL, 300)]);
    aimed.read(GOAL_KEY, 100);
    assert_eq!(dispatched(&aimed.evaluate()), [("task_p", A)]);
    aimed.book(GOAL_KEY, stopped());
    let evaluation = aimed.evaluate();
    let entry = decision(&evaluation, "task_p", A);
    let said = &reason(entry, PolicyCode::ResourceTargets).detail;
    assert!(said.contains(":pending reason=expired"), "{said}");
    assert_asked(
        &evaluation,
        "task_p",
        "policy_benefit_nonpositive",
        (GOAL_KEY, "fact_stale"),
        "a goal",
    );
    assert_eq!(aimed.holding(GOAL), NeedHolding::Unread);

    let mut lapsed = World::new(vec![reserving("task_a", STOCK, 20, 100)]);
    lapsed
        .readings
        .push(fact(A, STOCK_KEY, 400, READ_AT, Some(NOW - MINUTE_MS)));
    let silent = lapsed.evaluate();
    assert!(dispatched(&silent).is_empty(), "{silent:#?}");
    assert!(
        last(decision(&silent, "task_a", A))
            .outcome
            .is(PolicyCode::ResourceReserveInsufficient),
        "{silent:#?}"
    );
    let mut switched = GivenBooks::default();
    switched.use_on(A);
    lapsed.books = Some(switched);
    assert_asked(
        &lapsed.evaluate(),
        "task_a",
        "resource_reserve_insufficient",
        (STOCK_KEY, "fact_expired"),
        "the books in use, no row",
    );

    let mut guarded = World::new(vec![reserving("task_a", STOCK, 20, 100)]);
    guarded.read(STOCK_KEY, 400);
    let first = guarded.round();
    guarded.admit(&first, "task_a");
    guarded.now += HOUR_MS;
    let waits = |evaluation: &PolicyEvaluation| {
        last(decision(evaluation, "task_a", A))
            .outcome
            .is(PolicyCode::PolicyNoProgress)
    };
    assert!(waits(&guarded.round()), "no reading since its run");
    guarded.book(STOCK_KEY, stopped());
    assert_asked(
        &guarded.round(),
        "task_a",
        "resource_reserve_insufficient",
        (STOCK_KEY, "fact_stale"),
        "after its own run",
    );
    guarded.read_at(STOCK_KEY, 400, guarded.now);
    guarded.now += MINUTE_MS;
    assert!(waits(&guarded.round()), "the old value read again");
}

// t6. A pool a run left unread stays unread with a row in force (LF-1 and RR3c read the record's own
// time). `task_b`'s run told a turn cap ended after the record: the pool is unknown to its readers and
// a projection trigger on it asks, as before; a `fact` trigger still reads the key, at its booked
// value, and the reserve behind it, unknown, asks for the reading in the same round, where without
// the books in use it waited. A goal's pool whose gap a run was told to close is unread, its row's
// gain or not.
#[test]
fn t6_a_pool_a_run_left_unread_stays_unread_with_a_row_in_force() {
    let mut read_by_fact = reserving("task_a", STOCK, 20, 10);
    read_by_fact["trigger"] = read_at_least(STOCK_KEY, 100);
    for (task, held_by) in [
        (read_by_fact, "resource_reserve_insufficient"),
        (
            rule("task_a", projected_at_least(STOCK, 1), json!([]), json!([])),
            "trigger_unknown",
        ),
    ] {
        let mut world = World::new(vec![
            task,
            rule(
                "task_b",
                read_at_least(NEVER_KEY, 1),
                json!([consume(STOCK, 30)]),
                json!([]),
            ),
        ]);
        world.read(STOCK_KEY, 200);
        let parameters = SpendValues {
            spend_allowances: vec![(0, 90)],
            gaps_remaining: Vec::new(),
            run_cap: Some(3),
        }
        .add_to(Outcome::new(PolicyCode::PolicyDispatchParameters));
        world
            .handed
            .note_dispatch("task_b", A, Some(SET_AT), [&parameters]);
        let before = world.evaluate();
        assert_eq!(
            requested(&before).is_empty(),
            held_by != "trigger_unknown",
            "{held_by}: {before:#?}"
        );
        world.book(STOCK_KEY, in_force(110, 110));
        let evaluation = world.evaluate();
        assert_asked(
            &evaluation,
            "task_a",
            held_by,
            (STOCK_KEY, "fact_stale"),
            held_by,
        );
        assert_eq!(
            has(decision(&evaluation, "task_a", A), PolicyCode::TaskEligible),
            held_by != "trigger_unknown"
        );
    }

    let mut told = World::new(vec![producer(100)]).with_goals(vec![goal("stock", GOAL, 110)]);
    told.read(GOAL_KEY, 100);
    let parameters = SpendValues {
        spend_allowances: Vec::new(),
        gaps_remaining: vec![(0, 10)],
        run_cap: None,
    }
    .add_to(Outcome::new(PolicyCode::PolicyDispatchParameters));
    told.handed
        .note_dispatch("task_p", A, Some(SET_AT), [&parameters]);
    told.book(GOAL_KEY, in_force(110, 100));
    assert_eq!(told.holding(GOAL), NeedHolding::Unread);
    let evaluation = told.evaluate();
    let said = &reason(
        decision(&evaluation, "task_p", A),
        PolicyCode::ResourceTargets,
    )
    .detail;
    assert!(said.contains(":pending reason=expired"), "{said}");
}

// t7. A capacity, a comparand and a consumption read the record alone. The key reads 200 on its record
// and 110 in its row. `task_cost` consumes what the key reads: 200 of a pool at 250 above a hard line
// of 100, held (110 would pass). `task_ref` is due while another fact, 150, is at least the key:
// false (at 110 true). `task_room` is due while a pool that gains to its capacity, the key, holds
// 150: true (at 110 false). The round is the same bytes with the row as without one.
#[test]
fn t7_capacities_references_and_consumptions_read_the_record_alone() {
    let mut cost = judged("task_cost", hourly(), json!([consume(LINED, 1)]));
    cost["consumes"][0]["amount"] = json!({"type": "fact", "fact_key": STOCK_KEY, "fallback": 1});
    let mut referring = read_at_least(OTHER_KEY, 0);
    referring["value"] = json!({"type": "fact", "fact_key": STOCK_KEY, "offset": 0});
    let mut world = World::new(vec![
        cost,
        rule("task_ref", referring, json!([]), json!([])),
        rule(
            "task_room",
            projected_at_least(BOUNDED, 150),
            json!([]),
            json!([]),
        ),
    ]);
    for (key, value) in [
        (STOCK_KEY, 200),
        (LINED_KEY, 250),
        (OTHER_KEY, 150),
        (BOUNDED_KEY, 50),
    ] {
        world.read(key, value);
    }
    let without = world.evaluate();
    world.book(STOCK_KEY, in_force(110, 110));
    let with = world.evaluate();
    let held = last(decision(&with, "task_cost", A));
    assert!(held.outcome.is(PolicyCode::PoolLineHeld), "{held:?}");
    assert_eq!(held.outcome.value("consumption"), Some(&json!(200)));
    assert!(
        last(decision(&with, "task_ref", A))
            .outcome
            .is(PolicyCode::TriggerFalse)
    );
    assert_eq!(dispatched(&with), [("task_room", A)]);
    assert_eq!(bytes(&with), bytes(&without));
}

// t8. A book never outlives its reading. The record expires ten minutes after NOW, an hour and ten
// minutes after it was read; the row was set half an hour after it was read. At the last millisecond
// the key and its pool read the row; one later they are unknown for the record's own expiry, and with
// `max_age_ms` of the same length, `fact_stale`; so is a stopped row, by the expiry, no longer by the
// row. A reset after the record clears key and row together, and a record read since is read as it is,
// whatever the old one's row says.
#[test]
fn t8_a_book_never_outlives_its_reading() {
    let until = NOW + 10 * MINUTE_MS;
    let mut aged = read_at_least(STOCK_KEY, 100);
    aged["max_age_ms"] = json!(until - READ_AT);
    for (trigger, expires, unknown) in [
        (read_at_least(STOCK_KEY, 100), Some(until), "fact_expired"),
        (projected_at_least(STOCK, 100), Some(until), "fact_expired"),
        (aged, None, "fact_stale"),
    ] {
        let mut world = World::new(vec![rule("task_a", trigger, json!([]), json!([]))]);
        world
            .readings
            .push(fact(A, STOCK_KEY, 50, READ_AT, expires));
        world.book(STOCK_KEY, in_force(110, 50));
        world.now = until;
        assert_eq!(dispatched(&world.evaluate()), [("task_a", A)], "{unknown}");
        for state in [in_force(110, 50), stopped()] {
            world.book(STOCK_KEY, state);
            world.now = until + 1;
            assert_eq!(
                suggested(&world.evaluate(), "task_a"),
                [(STOCK_KEY.to_owned(), unknown.to_owned())]
            );
        }
        world.now = until;
        assert_eq!(
            suggested(&world.evaluate(), "task_a"),
            [(STOCK_KEY.to_owned(), "fact_stale".to_owned())]
        );
    }

    let mut world = World::of(catalog(
        vec![rule(
            "task_a",
            read_at_least(STOCK_KEY, 100),
            json!([]),
            json!([]),
        )],
        pools(),
        json!([reset_at(NOW - 10 * MINUTE_MS)]),
        None,
    ));
    world.read(STOCK_KEY, 200);
    for state in [in_force(110, 110), stopped()] {
        world.book(STOCK_KEY, state);
        assert_eq!(
            suggested(&world.evaluate(), "task_a"),
            [(STOCK_KEY.to_owned(), "fact_missing".to_owned())]
        );
    }
    world.read_at(STOCK_KEY, 200, NOW - 5 * MINUTE_MS);
    assert_eq!(dispatched(&world.evaluate()), [("task_a", A)]);
}

// t9. A booked value past a pool's constant capacity (1000) fails no evaluation: the key is read as
// one whose row stopped, unknown and asked for, and the other instance's task is dispatched as ever.
// So is one past the integer range, of a key no pool is read from.
#[test]
fn t9_a_booked_value_past_a_constant_capacity_fails_no_evaluation() {
    let on = |mut task: Value, alias: &str| {
        task["scope"] = json!({"kind": "instance", "instance_id": alias});
        task
    };
    for (key, trigger, state) in [
        (STOCK_KEY, projected_at_least(STOCK, 1), in_force(1200, 900)),
        (STOCK_KEY, read_at_least(STOCK_KEY, 1), in_force(1200, 900)),
        (STOCK_KEY, projected_at_least(STOCK, 1), in_force(900, 1200)),
        (
            OTHER_KEY,
            read_at_least(OTHER_KEY, 1),
            in_force(u64::MAX, 900),
        ),
    ] {
        let mut world = World::new(vec![
            on(rule("task_a", trigger, json!([]), json!([])), A),
            on(rule("task_x", hourly(), json!([]), json!([])), B),
        ]);
        world.instances = vec![A, B];
        world.read(key, 900);
        world.book(key, state);
        let evaluation = world.evaluate();
        assert!(
            dispatched(&evaluation).contains(&("task_x", B)),
            "{evaluation:#?}"
        );
        assert_asked(
            &evaluation,
            "task_a",
            "trigger_unknown",
            (key, "fact_stale"),
            key,
        );
    }
}

// t10. A probe is owed again once its row stopped. The task's own run, dispatched twenty minutes
// after the record was read, probed the key; other runs booked on it until half an hour after, and
// the row stopped: the key is unknown since, so the task is admitted again to read it. A run of its
// own dispatched after that served the probe. In sequence, with the no-progress guard: a run admitted
// on the row's value, the row stopped by another run after it, the probe admitted, its run reading
// nothing: then it waits.
#[test]
fn t10_a_probe_is_owed_again_once_its_row_stopped() {
    let mut probing = read_at_least(STOCK_KEY, 1);
    probing["on_unknown"] = json!("probe");
    let task = || rule("task_a", probing.clone(), json!([]), json!([]));
    for (dispatched_at, owed) in [
        (SET_AT - 10 * MINUTE_MS, true),
        (SET_AT + 10 * MINUTE_MS, false),
    ] {
        let mut world = World::new(vec![task()]);
        world.read(STOCK_KEY, 200);
        world.tasks = vec![ran("task_a", dispatched_at)];
        world.book(STOCK_KEY, stopped());
        let evaluation = world.evaluate();
        let entry = decision(&evaluation, "task_a", A);
        let probe = &reason(entry, PolicyCode::FactProbe).outcome;
        assert_eq!(probe.value("unknown_reason"), Some(&json!("fact_stale")));
        assert_eq!(
            probe.value("served_by_dispatch_unix_ms"),
            (!owed).then(|| json!(dispatched_at)).as_ref()
        );
        assert_eq!(dispatched(&evaluation).contains(&("task_a", A)), owed);
    }

    let mut world = World::new(vec![task()]);
    world.read(STOCK_KEY, 200);
    world.book(STOCK_KEY, in_force(150, 150));
    let first = world.round();
    world.admit(&first, "task_a");
    world.book(
        STOCK_KEY,
        GivenBookState::Stopped {
            as_of_unix_ms: world.now + MINUTE_MS,
        },
    );
    world.now += 5 * MINUTE_MS;
    let owed = world.round();
    assert_eq!(dispatched(&owed), [("task_a", A)], "{owed:#?}");
    world.admit(&owed, "task_a");
    world.now += 5 * MINUTE_MS;
    let served = world.round();
    assert!(dispatched(&served).is_empty(), "{served:#?}");
    assert!(
        last(decision(&served, "task_a", A))
            .outcome
            .is(PolicyCode::TriggerFalse),
        "{served:#?}"
    );
}

// t11. The reasons say what came from the book, and only then. Each gate's reason whose amount is the
// row's carries `pool_amount_source` `book` with that amount: the reserve, the hard line, the capped
// order's dispatch, the line in effect and the asleep instance's wait for a pool's trigger line; so
// does the basis reading of a held pair. A decision whose trigger or feedback stop read a booked value
// lists the keys. A need's reason ends with `held_source=book`. The same rounds without the row carry
// none of it. BOOK-B5-2: a target's own text ends so too, short of its amount and met, of a v3 record
// and of a v1 one: with the row it is the text a reading of the row's value gives and that end,
// nothing else.
#[test]
fn t11_the_reasons_say_what_came_from_the_book() {
    let cases = [
        (
            PolicyCode::ResourceReserveInsufficient,
            STOCK_KEY,
            reserving("task_a", STOCK, 20, 390),
            (400, 110),
            ("amount_after", 90),
        ),
        (
            PolicyCode::PoolLineHeld,
            LINED_KEY,
            judged("task_a", hourly(), json!([consume(LINED, 320)])),
            (400, 110),
            ("pool_reading", 110),
        ),
        (
            PolicyCode::CappedSpend,
            CAPPED_KEY,
            judged("task_a", hourly(), json!([consume(CAPPED, 20)])),
            (900, 800),
            ("pool_reading", 800),
        ),
        (
            PolicyCode::SpendLinePressed,
            CURRENCY_KEY,
            judged("task_a", hourly(), json!([consume(CURRENCY, 20)])),
            (110, 90),
            ("pool_reading", 90),
        ),
        (
            // Five steps of the row since it was set, 60 + 5; ten of the record's, 100 + 10.
            PolicyCode::InstanceAsleepBelowTriggerLine,
            REGEN_KEY,
            judged("task_a", hourly(), json!([consume(REGEN, 1)])),
            (100, 60),
            ("pool_reading", 65),
        ),
    ];
    for (code, key, task, (record, spendable), (value, amount)) in cases {
        let mut world = World::new(vec![task]).with_goals(vec![goal("line", CURRENCY, 100)]);
        world.asleep = code == PolicyCode::InstanceAsleepBelowTriggerLine;
        world.read(key, record);
        let without = world.evaluate();
        let said = &reason(decision(&without, "task_a", A), code).outcome;
        assert_eq!(said.value("pool_amount_source"), None, "{said:?}");
        world.book(key, in_force(unsigned(record), spendable));
        let with = world.evaluate();
        let said = &reason(decision(&with, "task_a", A), code).outcome;
        assert_eq!(
            said.value("pool_amount_source"),
            Some(&json!("book")),
            "{said:?}"
        );
        assert_eq!(said.value(value), Some(&json!(amount)), "{said:?}");
    }

    // The keys the trigger and the feedback stop read at their booked values.
    let mut stopping = rule("task_a", hourly(), json!([]), json!([]));
    stopping["feedback_stop"] = read_at_least(OTHER_KEY, 250);
    for (code, task) in [
        (
            PolicyCode::TriggerFalse,
            rule(
                "task_a",
                read_at_least(OTHER_KEY, 300),
                json!([]),
                json!([]),
            ),
        ),
        (
            PolicyCode::TaskEligible,
            rule(
                "task_a",
                read_at_least(OTHER_KEY, 100),
                json!([]),
                json!([]),
            ),
        ),
        (PolicyCode::FeedbackStopTrue, stopping),
    ] {
        let mut world = World::new(vec![task]);
        world.read(OTHER_KEY, 200);
        let mut settled = ran("task_a", NOW - 20 * MINUTE_MS);
        settled.completed_window = Some(CompletedActivityWindow {
            window_id: format!("fixture-activity:{}:0", NOW / DAY_MS),
            completed_at_unix_ms: NOW - 18 * MINUTE_MS,
        });
        world.tasks = vec![settled];
        assert!(
            decision(&world.evaluate(), "task_a", A)
                .reasons
                .iter()
                .all(|given| given.outcome.value("fact_keys").is_none())
        );
        world.book(OTHER_KEY, in_force(250, 200));
        let evaluation = world.evaluate();
        assert_eq!(
            reason(decision(&evaluation, "task_a", A), code)
                .outcome
                .value("fact_keys"),
            Some(&json!([OTHER_KEY])),
            "{evaluation:#?}"
        );
    }

    // A held pair's basis, and a need's holding.
    for (row, source) in [
        (None, None),
        (Some(in_force(110, 110)), Some(json!("book"))),
    ] {
        let mut world = World::new(vec![rule(
            "task_a",
            read_at_least(STOCK_KEY, 30),
            json!([]),
            json!([]),
        )]);
        world.read(STOCK_KEY, 200);
        if let Some(row) = row {
            world.book(STOCK_KEY, row);
        }
        let first = world.round();
        world.admit(&first, "task_a");
        world.now += 5 * MINUTE_MS;
        let second = world.round();
        let held = reason(decision(&second, "task_a", A), PolicyCode::PolicyNoProgress);
        let basis = held
            .outcome
            .value("basis_readings")
            .and_then(|readings| readings.get(0))
            .unwrap_or_else(|| panic!("a basis reading: {held:?}"));
        assert_eq!(basis.get("pool_amount_source"), source.as_ref(), "{held:?}");
        assert_eq!(basis.get("observed_at_unix_ms"), Some(&json!(READ_AT)));

        let mut needed = World::new(vec![producer(100)]);
        needed.needs = vec![(GOAL, 300)];
        needed.read(GOAL_KEY, 200);
        if let Some(row) = row {
            needed.book(GOAL_KEY, row);
        }
        let evaluation = needed.evaluate();
        let said = &reason(
            decision(&evaluation, "task_p", A),
            PolicyCode::GoalRecordsNeed,
        )
        .detail;
        assert_eq!(
            said.ends_with(" held_source=book"),
            source.is_some(),
            "{said}"
        );
        let holding = if source.is_some() {
            "held=110 "
        } else {
            "held=200 "
        };
        assert!(said.contains(holding), "{said}");
    }

    // A target's own text: of a goal of 300 short of it, of one of 100 met.
    for (at_least, older_code) in [
        (300, PolicyCode::ResourceTargetApplied),
        (100, PolicyCode::ResourceTargetSatisfied),
    ] {
        let newer = goal_document(vec![goal("stock", GOAL, at_least)]);
        let older = v1_document("stock", GOAL, at_least, "task_p");
        for (document, code) in [(newer, PolicyCode::ResourceTargets), (older, older_code)] {
            let said = |reading: i64, row: Option<GivenBookState>| {
                let mut aimed = World::new(vec![producer(100)]);
                aimed.goals = Some(stored(&aimed.catalog, &document));
                aimed.read(GOAL_KEY, reading);
                if let Some(row) = row {
                    aimed.book(GOAL_KEY, row);
                }
                let evaluation = aimed.evaluate();
                reason(decision(&evaluation, "task_p", A), code)
                    .detail
                    .clone()
            };
            let read = said(110, None);
            assert!(read.contains("current=110 "), "{read}");
            assert!(!read.contains("held_source"), "{read}");
            assert_eq!(
                said(200, Some(in_force(110, 110))),
                format!("{read} held_source=book")
            );
        }
    }
}

// t12. The idle plan's pool steps hold the next step of either reading of a pool that regenerates, one
// unit in six minutes: the record's, read an hour before NOW, six minutes after it; the row's, set 31
// minutes before it, five. A record at its capacity has no step; its row's does. A stopped row leaves
// the pool unknown, without one.
#[test]
fn t12_the_pool_steps_hold_both_readings_next_steps() {
    let set_at = NOW - 31 * MINUTE_MS;
    let row = |value| GivenBookState::InForce {
        value,
        spendable: value,
        as_of_unix_ms: set_at,
    };
    let (own, booked) = (NOW + 6 * MINUTE_MS, NOW + 5 * MINUTE_MS);
    for (record, state, steps) in [
        (100, None, vec![own]),
        (100, Some(row(60)), vec![booked, own]),
        (1000, None, Vec::new()),
        (1000, Some(row(900)), vec![booked]),
        (
            100,
            Some(GivenBookState::Stopped {
                as_of_unix_ms: set_at,
            }),
            Vec::new(),
        ),
    ] {
        let mut world = World::new(vec![rule("task_a", hourly(), json!([]), json!([]))]);
        world.read(REGEN_KEY, record);
        if let Some(state) = state {
            world.book(REGEN_KEY, state);
        }
        assert_eq!(
            world.steps(),
            steps.into_iter().collect::<BTreeSet<_>>(),
            "{record} {state:?}"
        );
    }
}

// t13 (fix round 1; the review's M3, what t3 did not reach). A run on a book is one that today's rules
// start on a reading of exactly what the book says is left. Hour after hour as the Runtime runs it,
// the no-progress guard on, `task_a`, which declares 20 a run of the pool, is dispatched, and what
// the run took is booked after its dispatch; no dispatch is told its turns, so no run leaves the pool
// unread. Of a pool at `left` in truth a run is started exactly while `left` − 20 keeps the gate's
// floor, for a reserve, written lines, the default lines and a line a person set, with another task's
// run booked before the first or none, so the pool never ends below its floor. A run that takes less
// than it declares (15) is started only then: the record's reading, less one whole declared run, may
// be the lower one.
#[test]
fn t13_a_run_on_a_book_is_one_a_reading_of_it_would_start() {
    let gates = [
        (
            "a reserve",
            STOCK_KEY,
            STOCK,
            170,
            PLAIN_KEY,
            uncounted(reserving("task_a", STOCK, 20, 170), PLAIN),
        ),
        (
            "written lines",
            LINED_KEY,
            LINED,
            100,
            PLAIN_KEY,
            uncounted(
                judged("task_a", hourly(), json!([consume(LINED, 20)])),
                PLAIN,
            ),
        ),
        (
            "the default lines",
            PLAIN_KEY,
            PLAIN,
            0,
            LINED_KEY,
            uncounted(
                judged("task_a", hourly(), json!([consume(PLAIN, 20)])),
                LINED,
            ),
        ),
        (
            // Worth 1 milli: the least pressing below the line, 10 milli, holds it.
            "a line in effect",
            CURRENCY_KEY,
            CURRENCY,
            100,
            OTHER_KEY,
            judged_of(1, "task_a", hourly(), json!([consume(CURRENCY, 20)])),
        ),
    ];
    for (gate, key, pool, floor, beside, task) in gates {
        for (extra, others, took) in [19, 20, 25, 47, 80]
            .into_iter()
            .flat_map(|extra| [(extra, 0), (extra, 30)])
            .flat_map(|(extra, others)| [(extra, others, 20), (extra, others, 15)])
        {
            let start: i64 = floor + extra + others;
            let mut world = World::new(vec![
                task.clone(),
                rule(
                    "task_b",
                    read_at_least(NEVER_KEY, 1),
                    json!([consume(pool, 30)]),
                    json!([]),
                ),
            ])
            .with_goals(vec![goal("line", CURRENCY, 100)]);
            world.read(key, start);
            world.read(beside, 500);
            let mut left = start - others;
            let row = |left: i64, at: u64| {
                GivenBookState::in_force(
                    unsigned(start),
                    unsigned(start),
                    unsigned(start - left),
                    unsigned(left),
                    at,
                )
            };
            let mut runs = 0;
            if others > 0 {
                world.tasks = vec![ran("task_b", READ_AT + MINUTE_MS)];
                world.book(key, row(left, SET_AT));
            }
            loop {
                let case = format!("{gate}: {start} took {took}, run {runs}, {left} left");
                let evaluation = world.round();
                let started = dispatched(&evaluation) == [("task_a", A)];
                let keeps = left - 20 >= floor;
                assert!(!started || keeps, "{case}: {evaluation:#?}");
                assert!(took < 20 || started == keeps, "{case}: {evaluation:#?}");
                if !started {
                    break;
                }
                let told = passed(&evaluation, "task_a").and_then(|told| told.turns);
                assert_eq!(told, None, "{case}");
                world.admit(&evaluation, "task_a");
                let booked_at = world.now + MINUTE_MS;
                left -= took;
                runs += 1;
                world.book(key, row(left, booked_at));
                world.book(
                    beside,
                    GivenBookState::in_force(500, 500, runs, 500 - runs, booked_at),
                );
                world.now += HOUR_MS;
            }
            assert_eq!(runs > 0, extra >= 20, "{gate}: {start} took {took}");
        }
    }
}

// t14 (fix round 1; the review's M2). A reserve takes the lower amount by its own count, which leaves
// the task's own dispatch out, not by the lines', which counts it: with a run of the task booked, 180
// left of 200, both readings leave the lines 180 (200 − 20, and 180 since nothing ran after the row
// was set), and 200 alone would then let a second run past the reserve of 170. Held at 180 − 20 = 160
// on the row's amount. With a reserve of 100 it runs, told an allowance of 180 − 100 = 80, and the
// selection document reads what it leaves as 160. Then another task's run, declared 30 and booked 10:
// the record leaves 200 − 30 = 170, less than the row's 190, so the allowance is 70; the document's
// field, which takes no other task's run off, reads the lower amount itself, 190 − 20.
#[test]
fn t14_a_reserve_takes_the_lower_amount_by_its_own_count() {
    let after = format!("task.after.{STOCK}");
    let document = selection(
        vec![integer_field(&after)],
        Vec::new(),
        Vec::new(),
        vec![identity_term(
            "term.after",
            field_ref(&after),
            drop_candidate(),
        )],
    );
    let world = |at_least: u64| {
        let mut world = World::of(catalog(
            vec![
                uncounted(reserving("task_a", STOCK, 20, at_least), PLAIN),
                rule(
                    "task_b",
                    read_at_least(NEVER_KEY, 1),
                    json!([consume(STOCK, 30)]),
                    json!([]),
                ),
            ],
            pools(),
            json!([]),
            Some(&document),
        ));
        world.read(STOCK_KEY, 200);
        world.read(PLAIN_KEY, 100);
        world
    };
    for at_least in [170, 100] {
        let mut world = world(at_least);
        let first = world.round();
        assert_eq!(dispatched(&first), [("task_a", A)], "{first:#?}");
        assert_eq!(effective(&first, "task_a"), Some(180));
        world.admit(&first, "task_a");
        world.book(
            STOCK_KEY,
            GivenBookState::in_force(200, 200, 20, 180, world.now + MINUTE_MS),
        );
        world.now += HOUR_MS;
        let second = world.round();
        if at_least == 100 {
            assert_eq!(effective(&second, "task_a"), Some(160));
            let told = passed(&second, "task_a").and_then(|told| told.allowance);
            assert_eq!(told, Some(80), "{second:#?}");
            continue;
        }
        assert!(dispatched(&second).is_empty(), "{second:#?}");
        let held = &last(decision(&second, "task_a", A)).outcome;
        assert!(held.is(PolicyCode::ResourceReserveInsufficient), "{held:?}");
        assert_eq!(held.value("amount_after"), Some(&json!(160)));
        assert_eq!(held.value("pool_amount_source"), Some(&json!("book")));
    }

    let mut other = world(100);
    other.tasks = vec![ran("task_b", SET_AT - MINUTE_MS)];
    other.book(
        STOCK_KEY,
        GivenBookState::in_force(200, 200, 10, 190, SET_AT),
    );
    let evaluation = other.evaluate();
    assert_eq!(effective(&evaluation, "task_a"), Some(170));
    let told = passed(&evaluation, "task_a").and_then(|told| told.allowance);
    assert_eq!(told, Some(70), "{evaluation:#?}");
}

// t15 (fix round 1; the review's M1). A run whose turns a goal bounds waits for the goal's pool once
// the pool's key's row stopped. A task spends 20 of a pool at 400 that must keep 100 (a reserve, or a
// hard line), 15 turns' worth, and produces 10 of the goal's pool, whose goal is 300. The turns are
// those the goal lacks: with the row in force, as many as without a book on a reading of its value,
// 15 once it is met; with the row stopped the dispatch would be told all 15, so it is held on the
// goal's pool, whose reading is asked for in the same round, and runs again once it is read. Nothing
// else waits: a task the goal bounds no turns of (it spends nothing, it produces nothing of the
// goal's pool, or a pool with a value of its own beside it) runs, told what it is told without a book,
// and one its reserve holds is held by the reserve. `task_p`, never due, produces the goal's pool in
// every catalog here, so the goal is accepted whatever `task_a` produces: one on a pool no task
// produces is refused.
#[test]
fn t15_turns_a_goal_bounds_wait_for_its_pool_once_its_row_stopped() {
    let aimed = |task: Value, stock: i64| {
        let source = rule(
            "task_p",
            read_at_least(NEVER_KEY, 1),
            json!([]),
            json!([produce(GOAL, 10)]),
        );
        let mut world = World::new(vec![task, source]).with_goals(vec![goal("stock", GOAL, 300)]);
        world.read(STOCK_KEY, stock);
        world.read(LINED_KEY, 400);
        world.read(GOAL_KEY, 290);
        world
    };
    let producing = |mut task: Value, produces: Value| {
        task["produces"] = produces;
        task
    };
    let turns = |world: &World| passed(&world.evaluate(), "task_a").map(|told| told.turns);
    let by_reserve = || reserving("task_a", STOCK, 20, 100);
    let by_lines = || judged("task_a", hourly(), json!([consume(LINED, 20)]));
    for (gate, task) in [("a reserve", by_reserve()), ("a hard line", by_lines())] {
        let mut world = aimed(producing(task, json!([produce(GOAL, 10)])), 400);
        assert_eq!(turns(&world), Some(Some(1)), "{gate}");
        for (value, told) in [(250, 5), (285, 2), (300, 15)] {
            world.books = None;
            world.read(GOAL_KEY, value);
            assert_eq!(turns(&world), Some(Some(told)), "{gate}: {value} read");
            world.read(GOAL_KEY, 290);
            world.book(GOAL_KEY, in_force(unsigned(value), 240));
            assert_eq!(turns(&world), Some(Some(told)), "{gate}: {value} booked");
        }
        world.book(GOAL_KEY, stopped());
        let evaluation = world.evaluate();
        assert_asked(
            &evaluation,
            "task_a",
            "pool_line_held",
            (GOAL_KEY, "fact_stale"),
            gate,
        );
        assert_values(
            reason(decision(&evaluation, "task_a", A), PolicyCode::PoolLineHeld),
            &[
                ("pool_line_hold", json!("goal_pool_book_stopped")),
                ("pool_id", json!(GOAL)),
                ("fact_key", json!(GOAL_KEY)),
                ("unknown_reason", json!("fact_stale")),
            ],
        );
        world.read_at(GOAL_KEY, 290, NOW - MINUTE_MS);
        assert_eq!(turns(&world), Some(Some(1)), "{gate}: read again");
    }

    for (unbound, task, told) in [
        (
            "spends nothing",
            rule("task_a", hourly(), json!([]), json!([produce(GOAL, 10)])),
            None,
        ),
        ("produces nothing", by_reserve(), Some(15)),
        (
            "produces a pool with a value too",
            producing(by_reserve(), json!([produce(GOAL, 10), produce(PLAIN, 10)])),
            Some(15),
        ),
    ] {
        let mut world = aimed(task, 400);
        assert_eq!(turns(&world), Some(told), "{unbound}");
        world.book(GOAL_KEY, stopped());
        assert_eq!(turns(&world), Some(told), "{unbound}: the row stopped");
    }

    let mut short = aimed(producing(by_reserve(), json!([produce(GOAL, 10)])), 110);
    short.book(GOAL_KEY, stopped());
    let evaluation = short.evaluate();
    let held = last(decision(&evaluation, "task_a", A));
    assert!(
        held.outcome.is(PolicyCode::ResourceReserveInsufficient),
        "{held:?}"
    );
    assert!(requested(&evaluation).is_empty(), "{evaluation:#?}");
}

// t16 (fix round 1; the review's open question 1). A run's adjustment writes its key back whatever it
// changed it by, 0 included, and a stopped row follows the write. The task is due by what the key
// reads, unknown or not. Its first run stops the row on the 200 its admission read: it goes on once.
// The second, admitted with the row stopped, writes the key back at 200: no progress, held, however
// new the record is; at 205 it goes on.
#[test]
fn t16_a_key_written_back_unchanged_under_a_stopped_row_is_no_progress() {
    let due = json!({
        "kind": "not",
        "predicate": {
            "kind": "all",
            "predicates": [read_at_least(STOCK_KEY, 1), read_at_least(NEVER_KEY, 1)]
        }
    });
    for (written, goes_on) in [(200, false), (205, true)] {
        let mut world = World::new(vec![rule("task_a", due.clone(), json!([]), json!([]))]);
        world.read(STOCK_KEY, 200);
        for back in [200, written] {
            let evaluation = world.round();
            assert_eq!(dispatched(&evaluation), [("task_a", A)], "{evaluation:#?}");
            world.admit(&evaluation, "task_a");
            let at = world.now + MINUTE_MS;
            world.read_at(STOCK_KEY, back, at);
            world.book_on(STOCK_KEY, at, stopped());
            world.now += 5 * MINUTE_MS;
        }
        let evaluation = world.round();
        assert_eq!(
            dispatched(&evaluation).is_empty(),
            !goes_on,
            "{written}: {evaluation:#?}"
        );
        assert_eq!(
            has(
                decision(&evaluation, "task_a", A),
                PolicyCode::PolicyNoProgress
            ),
            !goes_on,
            "{written}"
        );
    }
}

// t17 (fix round 2; the second review's point on the capped round). A candidate that waits for its
// goal's pool takes no part in a capped round, as one its reserve holds. Two tasks spend 20 a run of
// the capped pool, its stop line 500; `task_a`, of the higher value, is first in the round's order and
// has its turns bounded by a goal on a pool whose row stopped. The maintenance package, whose run a
// minute before each round left that pool unread, waits for its interval, so nothing reads it. Round
// after round `task_a` is held, naming the goal's pool, and `task_b`, second in the order, is
// dispatched by it: each time in a new round, since the one before is over once `task_b` ran.
// Waited for, `task_a` would be the head of the first round for good, and `task_b` held behind it
// after one run. Once the goal's pool is read `task_a` goes first.
#[test]
fn t17_a_candidate_waiting_for_its_goal_s_pool_holds_no_capped_round() {
    let spending = |id: &str, value: i64| {
        let mut task = judged_of(value, id, hourly(), json!([consume(CAPPED, 20)]));
        if id == "task_a" {
            task["produces"] = json!([produce(GOAL, 10)]);
        }
        task
    };
    let mut world = World::new(vec![
        spending("task_a", 2_000_000),
        spending("task_b", 1_000_000),
    ])
    .with_goals(vec![goal("stock", GOAL, 300)]);
    world.read(GOAL_KEY, 290);
    world.book(GOAL_KEY, stopped());
    let mut capped = CappedMemory::default();
    for run in 0_i64..3 {
        // What the latest run left is read before the next round.
        world.read_at(CAPPED_KEY, 900 - 20 * run, world.now - 5 * MINUTE_MS);
        world
            .tasks
            .push(ran(FACT_REFRESH_TASK_ID, world.now - MINUTE_MS));
        let evaluation = world.evaluate_in(&mut capped, &NoProgressGuards::default());
        assert_eq!(
            dispatched(&evaluation),
            [("task_b", A)],
            "run {run}: {evaluation:#?}"
        );
        let spent = &reason(decision(&evaluation, "task_b", A), PolicyCode::CappedSpend).outcome;
        assert_eq!(spent.value("capped_round"), Some(&json!(run + 1)));
        assert_eq!(spent.value("capped_rank"), Some(&json!(2)));
        assert_values(
            reason(decision(&evaluation, "task_a", A), PolicyCode::PoolLineHeld),
            &[
                ("pool_line_hold", json!("goal_pool_book_stopped")),
                ("pool_id", json!(GOAL)),
                ("fact_key", json!(GOAL_KEY)),
                ("unknown_reason", json!("fact_stale")),
            ],
        );
        world.tasks = vec![ran("task_b", world.now)];
        world.now += HOUR_MS;
    }
    world.read_at(CAPPED_KEY, 840, world.now - 5 * MINUTE_MS);
    world.read_at(GOAL_KEY, 290, world.now - 5 * MINUTE_MS);
    let read = world.evaluate_in(&mut capped, &NoProgressGuards::default());
    assert_eq!(dispatched(&read), [("task_a", A)], "{read:#?}");
}

// t18 (BOOK-B4a-3; what the second fix round's report left open). A capped round that passed a candidate
// waiting for its goal's pool goes on while another member of it waits at another pool's line, and
// the passed one is held by the round before the check that would ask for the goal's pool again.
// `task_a` heads the round and waits for the goal's pool, whose row stopped; `task_b`, next, is held at
// the hard line of a pool of its own, so the round never ends. The maintenance package waits for its
// interval in the first round and is free in the second: there `task_a`, still held by the same
// round, says what it waits for and asks, and the package is dispatched for it.
#[test]
fn t18_a_candidate_its_round_passed_for_its_goal_s_pool_goes_on_asking_for_it() {
    let due = || read_at_least(STOCK_KEY, 1);
    let mut first = judged_of(2_000_000, "task_a", due(), json!([consume(CAPPED, 20)]));
    first["produces"] = json!([produce(GOAL, 10)]);
    let second = judged_of(
        1_000_000,
        "task_b",
        due(),
        json!([consume(CAPPED, 20), consume(LINED, 20)]),
    );
    let mut world = World::new(vec![first, second]).with_goals(vec![goal("stock", GOAL, 300)]);
    world.read(STOCK_KEY, 200);
    world.read(CAPPED_KEY, 900);
    world.read(LINED_KEY, 110);
    world.read(GOAL_KEY, 290);
    world.book(GOAL_KEY, stopped());
    world.tasks = vec![ran(FACT_REFRESH_TASK_ID, world.now - MINUTE_MS)];
    let mut capped = CappedMemory::default();
    let before = world.evaluate_in(&mut capped, &NoProgressGuards::default());
    assert!(dispatched(&before).is_empty(), "{before:#?}");

    world.now += 10 * MINUTE_MS;
    let evaluation = world.evaluate_in(&mut capped, &NoProgressGuards::default());
    let passed = &reason(decision(&evaluation, "task_a", A), PolicyCode::PoolLineHeld).outcome;
    assert_eq!(
        (
            passed.value("pool_line_hold"),
            passed.value("gate_code"),
            passed.value("capped_round"),
        ),
        (
            Some(&json!("capped_not_dispatchable")),
            Some(&json!("pool_line_held")),
            Some(&json!(1)),
        ),
        "the first round goes on: {evaluation:#?}"
    );
    assert!(
        decision(&evaluation, "task_a", A)
            .reasons
            .iter()
            .any(|given| given.outcome.value("pool_line_hold")
                == Some(&json!("goal_pool_book_stopped"))
                && given.outcome.value("pool_id") == Some(&json!(GOAL))),
        "{evaluation:#?}"
    );
    assert_asked(
        &evaluation,
        "task_a",
        "pool_line_held",
        (GOAL_KEY, "fact_stale"),
        "passed for its round",
    );
}

// ---- The spread of t3 ----

/// The record's value, what an adjustment of it a page showed changed it by since its base, and the
/// gains and the losses only booked since.
fn amounts() -> Vec<(i64, i64, i64, i64)> {
    let mut spread = Vec::new();
    for record in [60, 121, 150, 200, 600] {
        for seen in [0, 40, -30] {
            for gain in [0, 50] {
                for loss in [0, 30, 90] {
                    spread.push((record, seen, gain, loss));
                }
            }
        }
    }
    spread
}

/// What a dispatch was told it may spend of its first consumption, and its turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Passed {
    allowance: Option<u64>,
    turns: Option<u64>,
}

/// Whether a dispatch told `told` is held to no more than one told `before`: one told nothing is held
/// to nothing.
fn within(told: Option<u64>, before: Option<u64>) -> bool {
    before.is_none_or(|before| told.is_some_and(|told| told <= before))
}

/// What `task_id`'s dispatch on `instance-a` was told; `None` when it has none.
fn passed(evaluation: &PolicyEvaluation, task_id: &str) -> Option<Passed> {
    if !dispatched(evaluation).contains(&(task_id, A)) {
        return None;
    }
    let told = decision(evaluation, task_id, A)
        .reasons
        .iter()
        .find(|given| given.outcome.is(PolicyCode::PolicyDispatchParameters));
    Some(Passed {
        allowance: told
            .and_then(|given| given.outcome.value("spend_allowances"))
            .and_then(|allowances| allowances.pointer("/0/spend_allowance"))
            .and_then(Value::as_u64),
        turns: told
            .and_then(|given| given.outcome.value("run_cap"))
            .and_then(Value::as_u64),
    })
}

fn unsigned(value: i64) -> u64 {
    u64::try_from(value).expect("an amount of at least 0")
}

// ---- The world a test drives ----

/// The catalog, the instances, the readings, the task snapshots, the goal record, the needs (by pool)
/// the records compute, the runs the host notes, the books it gives (`None`: it gives none), the
/// Runtime's guards, whether `instance-a` is asleep, and the evaluation's time.
struct World {
    catalog: CompiledCatalog,
    instances: Vec<&'static str>,
    readings: Vec<ObservedFact>,
    tasks: Vec<TaskRuntimeSnapshot>,
    goals: Option<ObservedFact>,
    needs: Vec<(&'static str, u64)>,
    handed: HandedRuns,
    books: Option<GivenBooks>,
    guards: NoProgressMemory,
    asleep: bool,
    now: u64,
}

impl World {
    /// The world of `tasks` over the fixture's pools at NOW, nothing read, no run, no book.
    fn new(tasks: Vec<Value>) -> Self {
        Self::of(catalog(tasks, pools(), json!([]), None))
    }

    fn of(compiled: CompiledCatalog) -> Self {
        Self {
            catalog: compiled,
            instances: vec![A],
            readings: Vec::new(),
            tasks: Vec::new(),
            goals: None,
            needs: Vec::new(),
            handed: HandedRuns::default(),
            books: None,
            guards: NoProgressMemory::default(),
            asleep: false,
            now: NOW,
        }
    }

    /// The same world with `instance-a`'s stored goals.
    fn with_goals(mut self, targets: Vec<Value>) -> Self {
        self.goals = Some(goal_record(&self.catalog, targets));
        self
    }

    /// `key` of `instance-a` reads `value` on a record observed at [`READ_AT`], in place of its own.
    fn read(&mut self, key: &str, value: i64) {
        self.read_at(key, value, READ_AT);
    }

    /// [`Self::read`] on a record observed at `at`.
    fn read_at(&mut self, key: &str, value: i64, at: u64) {
        self.readings.retain(|held| held.fact_key != key);
        self.readings.push(fact(A, key, value, at, None));
    }

    /// The host gives `state`, what the row of `key` of `instance-a` says on the record observed at
    /// [`READ_AT`], in place of the key's earlier one.
    fn book(&mut self, key: &str, state: GivenBookState) {
        self.book_on(key, READ_AT, state);
    }

    /// [`Self::book`] of a row that rests on the record observed at `at`.
    fn book_on(&mut self, key: &str, at: u64, state: GivenBookState) {
        self.books.get_or_insert_default().give(
            A,
            key,
            GivenBook {
                record_observed_at_unix_ms: at,
                state,
            },
        );
    }

    fn facts(&self) -> EvaluationFacts {
        let mut observed = vec![fact(A, NEVER_KEY, 0, READ_AT, None)];
        observed.extend(self.readings.iter().cloned());
        observed.extend(self.goals.clone());
        facts_of(&self.instances, observed, self.tasks.clone())
    }

    fn given(&self) -> GivenPoolReadings {
        let mut given = GivenPoolReadings::default();
        if let Some(books) = &self.books {
            given.give_books(books.clone());
        }
        given
    }

    fn resources(&self) -> EvaluationResources {
        let bare = EvaluationResources {
            pools: Vec::new(),
            hosts: self.instances.iter().map(|alias| host(alias)).collect(),
        };
        project_fact_pools_with_readings(&self.catalog, &self.facts(), &bare, &self.given())
    }

    fn record_needs(&self) -> RecordNeeds {
        let mut computed = RecordNeeds::default();
        if self.needs.is_empty() {
            return computed;
        }
        let landing = self
            .needs
            .iter()
            .map(|(pool, need)| {
                let need = PoolNeed {
                    need: *need,
                    kind: PoolNeedKind::Lands,
                };
                ((*pool).to_owned(), need)
            })
            .collect::<BTreeMap<_, _>>();
        computed.give(
            A,
            InstanceRecordNeeds::new(
                Some(SHA.to_owned()),
                NOW - HOUR_MS,
                landing,
                Vec::new(),
                None,
            ),
        );
        computed
    }

    /// One round now by the Runtime's entry under `guards`, with no capped episode under way, the
    /// fact refresh on, every candidate admitted.
    fn evaluate_under(&self, guards: &NoProgressGuards) -> PolicyEvaluation {
        self.evaluate_in(&mut CappedMemory::default(), guards)
    }

    /// [`Self::evaluate_under`] with `capped` the Runtime's memory of the capped episodes, which the
    /// round reads and updates.
    fn evaluate_in(
        &self,
        capped: &mut CappedMemory,
        guards: &NoProgressGuards,
    ) -> PolicyEvaluation {
        let mut left_out = LeftOutFacts::default();
        left_out.give_pool_readings(self.given());
        left_out.give_record_needs(self.record_needs());
        left_out.give_handed_runs(self.handed.clone());
        let mut holds = InstanceHolds::default();
        if self.asleep {
            holds.mark_asleep(A);
        }
        evaluate_with_left_out_facts::<PolicyEvaluationError>(
            &self.catalog,
            &self.facts(),
            &self.resources(),
            time(self.now),
            11,
            &BTreeSet::new(),
            &refresh_inputs(),
            &RemedyPlan::default(),
            &ChainHandoverInputs::default(),
            &RunSlots::default(),
            &OwedReruns::default(),
            &holds,
            guards,
            capped,
            &InstancePoolLines::default(),
            &left_out,
            |_, _, _| Ok(false),
            |_: &DispatchIntent| Ok(CandidateEligibility::Eligible),
        )
        .unwrap_or_else(|error| panic!("the round evaluates: {error}"))
    }

    /// One round now without the no-progress guard.
    fn evaluate(&self) -> PolicyEvaluation {
        self.evaluate_under(&NoProgressGuards::default())
    }

    /// One round now as the host runs it with the no-progress guard on: the memory observes the
    /// facts and the readings, the round evaluates under its guards, the memory forgets those the
    /// round released and captures the basis of each new intent.
    fn round(&mut self) -> PolicyEvaluation {
        let (facts, given, resources) = (self.facts(), self.given(), self.resources());
        let at = time(self.now);
        self.guards
            .observe_with_readings(&self.catalog, &facts, &given, at, |_| true)
            .unwrap_or_else(|error| panic!("the memory observes: {error}"));
        let guards = self.guards.guards();
        let evaluation = self.evaluate_under(&guards);
        self.guards.forget_released(&guards);
        self.guards
            .capture_with_readings(
                &self.catalog,
                &facts,
                &resources,
                &given,
                at,
                &evaluation.dispatch_intents,
                |_| true,
            )
            .unwrap_or_else(|error| panic!("the memory captures: {error}"));
        evaluation
    }

    /// The round's dispatch of `task_id` on `instance-a` was admitted now, which arms the pair's
    /// guard, and its run succeeded.
    fn admit(&mut self, evaluation: &PolicyEvaluation, task_id: &str) {
        let intent = evaluation
            .dispatch_intents
            .iter()
            .find(|intent| intent.task_id == task_id)
            .unwrap_or_else(|| panic!("a dispatch of {task_id}: {evaluation:#?}"));
        self.guards.admit(task_id, A, &intent.decision_id, self.now);
        self.tasks.retain(|state| state.task_id != task_id);
        self.tasks.push(ran(task_id, self.now));
    }

    /// The idle plan's pool steps now.
    fn steps(&self) -> BTreeSet<u64> {
        pool_projection_steps(
            &self.catalog,
            &self.facts(),
            &self.resources(),
            &self.given(),
            time(self.now),
        )
        .unwrap_or_else(|error| panic!("the pool steps: {error}"))
    }

    /// Whether `task_id`'s trigger is true now on `instance-a`, as a clock slot of it is judged live.
    fn live(&self, task_id: &str) -> bool {
        let spec = self
            .catalog
            .catalog()
            .tasks
            .tasks
            .iter()
            .find(|task| task.id == task_id)
            .unwrap_or_else(|| panic!("the fixture task {task_id}"));
        clock_slot_live(
            &self.catalog,
            spec,
            A,
            &self.facts(),
            &self.resources(),
            &self.given(),
            time(self.now),
        )
        .unwrap_or_else(|error| panic!("the clock slot: {error}"))
    }

    /// The holding of `pool` on `instance-a` the needs computed now would read.
    fn holding(&self, pool: &str) -> NeedHolding {
        NeedsProjection::new(
            &self.catalog,
            &self.facts(),
            &self.given(),
            time(self.now),
            &self.handed,
        )
        .unwrap_or_else(|error| panic!("the needs' projection: {error}"))
        .holding(A, pool)
    }
}

/// A row in force of `value`, `spendable` of it for the gates, last set at [`SET_AT`].
fn in_force(value: u64, spendable: u64) -> GivenBookState {
    GivenBookState::InForce {
        value,
        spendable,
        as_of_unix_ms: SET_AT,
    }
}

/// A row that stopped, last set at [`SET_AT`].
fn stopped() -> GivenBookState {
    GivenBookState::Stopped {
        as_of_unix_ms: SET_AT,
    }
}

/// `task_id`'s latest run on `instance-a`, dispatched at `at`, succeeded.
fn ran(task_id: &str, at: u64) -> TaskRuntimeSnapshot {
    TaskRuntimeSnapshot {
        task_id: task_id.to_owned(),
        instance_id: A.to_owned(),
        last_dispatched_unix_ms: Some(at),
        eligible_since_unix_ms: None,
        terminal_state: Some(TaskTerminalState::Succeeded),
        completed_window: None,
        last_duration_ms: None,
        failure_streak: None,
        expected_runtime_ms: None,
        expected_runtime_runs: None,
        clock_owed: false,
    }
}

fn facts_of(
    instances: &[&str],
    observed: Vec<ObservedFact>,
    tasks: Vec<TaskRuntimeSnapshot>,
) -> EvaluationFacts {
    EvaluationFacts {
        ledger_position: 7,
        fact_snapshot_id: "snapshot:fixture-522-b4a".to_owned(),
        facts: observed,
        outcomes: Vec::new(),
        tasks,
        instances: instances.iter().map(|alias| instance(alias, &[])).collect(),
        priority_offsets: Vec::new(),
    }
}

fn time(at: u64) -> EvaluationTime {
    EvaluationTime {
        unix_ms: at,
        monotonic_ms: at,
    }
}

fn host(alias: &str) -> HostResourceSnapshot {
    HostResourceSnapshot {
        host_id: format!("host.{alias}"),
        cpu_available_milli: 1_000,
        gpu_available_milli: 1_000,
        io_available_milli: 1_000,
        host_responsiveness_basis_points: 10_000,
        third_party_pressure_basis_points: 0,
        heavy_dispatch_limit: 1,
        active_heavy_dispatches: 0,
        heavy_threshold_milli: crate::DEFAULT_HEAVY_THRESHOLD_MILLI,
    }
}

/// The fact refresh on, `instance-a`'s recognition maintenance package bound, marking every key a
/// test books.
fn refresh_inputs() -> FactRefreshInputs {
    FactRefreshInputs {
        settings: FactRefreshSettings {
            enabled: true,
            min_interval_ms: 300_000,
            daily_limit: 96,
            failure_backoff_ms: 600_000,
            max_consecutive_failures: 3,
            expected_duration_ms: crate::FACT_REFRESH_EXPECTED_DURATION_MS,
        },
        readers: vec![FactRefreshReader {
            instance_id: A.to_owned(),
            package_id: READER.to_owned(),
            marked_keys: [
                STOCK_KEY,
                LINED_KEY,
                PLAIN_KEY,
                CAPPED_KEY,
                CURRENCY_KEY,
                GOAL_KEY,
                REGEN_KEY,
                OTHER_KEY,
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            dispatched_today: 0,
            last_failure_code: None,
            problem: None,
            runs: Vec::new(),
        }],
        instance_facts_loaded_at_unix_ms: Some(NOW - DAY_MS),
        instance_holds: BTreeMap::new(),
        idle_closed: BTreeMap::new(),
    }
}

/// The goal `id` of `at_least` on `pool`, without numbers of its own.
fn goal(id: &str, pool: &str, at_least: u64) -> Value {
    json!({
        "id": id,
        "resource": pool,
        "condition": {"kind": "at_least", "amount": at_least},
        "apply": {"mode": "adjust", "weight": "score_stage"}
    })
}

/// `instance-a`'s v3 goal record of `targets`, as [`stored`] gives it.
fn goal_record(compiled: &CompiledCatalog, targets: Vec<Value>) -> ObservedFact {
    stored(compiled, &goal_document(targets))
}

/// The v3 document of `targets` for `instance-a`.
fn goal_document(targets: Vec<Value>) -> Value {
    json!({
        "schema_version": "actingcommand.resource-targets.v3",
        "instance": A,
        "targets": targets
    })
}

/// The v1 document of the target `id` of `at_least` on `pool` for `instance-a`, naming `task_id`
/// alone, valid for a day.
fn v1_document(id: &str, pool: &str, at_least: u64, task_id: &str) -> Value {
    let mut target = goal(id, pool, at_least);
    target["scale"] = json!(10);
    target["importance_milli"] = json!(1000);
    target["rule"] = json!("shortfall_linear");
    target["tasks"] = json!([task_id]);
    json!({
        "schema_version": "actingcommand.resource-targets.v1",
        "instance": A,
        "valid_until_unix_ms": NOW + DAY_MS,
        "targets": [target]
    })
}

/// The record `document` writes, checked against `compiled` and stored as the formal entry stores it
/// for a Lab connection, two hours before NOW.
fn stored(compiled: &CompiledCatalog, document: &Value) -> ObservedFact {
    let parsed = parse_resource_targets(&serde_json::to_vec(document).expect("document bytes"))
        .unwrap_or_else(|error| panic!("the goal parses: {error:?}"));
    let set_at = NOW - 2 * HOUR_MS;
    let bare = facts_of(&[A], Vec::new(), Vec::new());
    let accepted = check_resource_targets(&parsed, compiled, &bare, time(set_at))
        .unwrap_or_else(|error| panic!("the goal is accepted: {error:?}"));
    let composed = accepted
        .compose(
            None,
            Some(TargetSetter {
                set_unix_ms: set_at,
                channel: RuntimeChannel::Lab,
                initiator: Some(Initiator::LabCli),
            }),
        )
        .unwrap_or_else(|error| panic!("the goal composes: {error:?}"))
        .expect("with a setter every document composes");
    ObservedFact {
        scope: ScopeSelector::Instance {
            instance_id: A.to_owned(),
        },
        fact_key: RESOURCE_TARGETS_FACT_KEY.to_owned(),
        value: FactValue::RecordList(
            serde_json::from_value(serde_json::to_value(&composed.rows).expect("rows"))
                .expect("record list"),
        ),
        observed_at_unix_ms: set_at,
        expires_at_unix_ms: composed.expires_at_unix_ms,
        confidence_milli: 1000,
    }
}

// ---- Assertions ----

fn bytes(evaluation: &PolicyEvaluation) -> Vec<u8> {
    serde_json::to_vec(evaluation).expect("the evaluation serializes")
}

/// The round's dispatches, by task and instance.
fn dispatched(evaluation: &PolicyEvaluation) -> Vec<(&str, &str)> {
    evaluation
        .dispatch_intents
        .iter()
        .map(|intent| (intent.task_id.as_str(), intent.instance_id.as_str()))
        .collect()
}

fn decision<'a>(evaluation: &'a PolicyEvaluation, task_id: &str, alias: &str) -> &'a TaskDecision {
    evaluation
        .decisions
        .iter()
        .find(|entry| entry.task_id == task_id && entry.instance_id.as_deref() == Some(alias))
        .unwrap_or_else(|| panic!("a decision for {task_id} on {alias}: {evaluation:#?}"))
}

fn has(entry: &TaskDecision, code: PolicyCode) -> bool {
    entry.reasons.iter().any(|given| given.outcome.is(code))
}

fn reason(entry: &TaskDecision, code: PolicyCode) -> &DecisionReason {
    entry
        .reasons
        .iter()
        .find(|given| given.outcome.is(code))
        .unwrap_or_else(|| panic!("a {} reason on {entry:#?}", code.as_str()))
}

/// The reason that settled a decision: its last one.
fn last(entry: &TaskDecision) -> &DecisionReason {
    entry
        .reasons
        .last()
        .unwrap_or_else(|| panic!("a reason on {entry:#?}"))
}

/// The effective score `task_id` ranks with on `instance-a`.
fn effective(evaluation: &PolicyEvaluation, task_id: &str) -> Option<i64> {
    decision(evaluation, task_id, A)
        .rank
        .as_ref()
        .map(|rank| rank.effective_milli)
}

/// The keys `task_id`'s undecided trigger on `instance-a` suggests reading, each with why.
fn suggested(evaluation: &PolicyEvaluation, task_id: &str) -> Vec<(String, String)> {
    decision(evaluation, task_id, A)
        .detection_suggestions
        .iter()
        .map(|suggestion| (suggestion.fact_key.clone(), suggestion.reason.clone()))
        .collect()
}

/// The keys the maintenance package's decision requests, each with why.
fn requested(evaluation: &PolicyEvaluation) -> Vec<(String, String)> {
    evaluation
        .decisions
        .iter()
        .filter(|entry| entry.task_id == FACT_REFRESH_TASK_ID)
        .flat_map(|entry| &entry.reasons)
        .filter(|given| given.outcome.is(PolicyCode::FactRefreshRequested))
        .map(|given| {
            let text = |key: &str| {
                given
                    .outcome
                    .value(key)
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("{key}: {given:?}"))
                    .to_owned()
            };
            (text("fact_key"), text("unknown_reason"))
        })
        .collect()
}

/// `task_id` on `instance-a` is held by `held_by`, then waits for the maintenance package, which this
/// round requests for `key` alone, for `unknown`, and dispatches.
#[track_caller]
fn assert_asked(
    evaluation: &PolicyEvaluation,
    task_id: &str,
    held_by: &str,
    (key, unknown): (&str, &str),
    case: &str,
) {
    let entry = decision(evaluation, task_id, A);
    assert_eq!(
        entry.state,
        SchedulingDecisionState::Deferred,
        "{case}: {entry:#?}"
    );
    let codes = entry
        .reasons
        .iter()
        .map(|given| given.outcome.code().as_str())
        .collect::<Vec<_>>();
    assert!(
        codes.ends_with(&[held_by, "fact_refresh_pending"]),
        "{case}: {codes:?}"
    );
    assert_eq!(
        requested(evaluation),
        [(key.to_owned(), unknown.to_owned())],
        "{case}"
    );
    assert!(
        dispatched(evaluation).contains(&(FACT_REFRESH_TASK_ID, A)),
        "{case}: {evaluation:#?}"
    );
}

/// The reason's values are exactly these.
#[track_caller]
fn assert_values(given: &DecisionReason, expected: &[(&str, Value)]) {
    let expected = expected
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect::<serde_json::Map<String, Value>>();
    assert_eq!(given.outcome.values(), &expected, "{}", given.detail);
}

// ---- The catalog ----

fn effect(pool: &str, direction: &str, amount: u64) -> Value {
    json!({
        "pool_id": pool,
        "direction": direction,
        "amount": amount,
        "observation_source": "scan_verified",
        "confidence_milli": 1000
    })
}

fn consume(pool: &str, amount: u64) -> Value {
    effect(pool, "consume", amount)
}

fn produce(pool: &str, amount: u64) -> Value {
    effect(pool, "produce", amount)
}

/// Due every hour (one minute past the hour at NOW).
fn hourly() -> Value {
    json!({
        "kind": "clock",
        "schedule": {
            "kind": "interval",
            "clock_source": {"kind": "local"},
            "every_ms": HOUR_MS,
            "anchor_ms": 0
        }
    })
}

/// True while `key` of `instance-a` reads at least `value`.
fn read_at_least(key: &str, value: i64) -> Value {
    json!({
        "kind": "fact",
        "scope": {"kind": "instance", "instance_id": A},
        "fact_key": key,
        "comparison": "greater_than_or_equal",
        "value": {"type": "integer", "value": value},
        "max_age_ms": null
    })
}

/// True while `pool`'s projection holds at least `value`.
fn projected_at_least(pool: &str, value: u64) -> Value {
    json!({
        "kind": "resource_projection",
        "pool_id": pool,
        "comparison": "greater_than_or_equal",
        "value": value
    })
}

/// A reset of the instance's readings every day, one of them at `at`.
fn reset_at(at: u64) -> Value {
    json!({
        "id": "event.reset",
        "scope": {"kind": "instance", "instance_id": A},
        "event_kind": "reset",
        "schedule": {
            "kind": "interval",
            "clock_source": {"kind": "local"},
            "every_ms": DAY_MS,
            "anchor_ms": at % DAY_MS
        },
        "duration_ms": 0,
        "invalidates_fact_prefixes": ["resource."],
        "validity": {"from_unix_ms": 0, "until_unix_ms": null}
    })
}

/// A task of the game of priority 100, due by `trigger`, with `consumes` and `produces`, not judged.
fn rule(id: &str, trigger: Value, consumes: Value, produces: Value) -> Value {
    json!({
        "id": id,
        "scope": {"kind": "game", "game_id": GAME},
        "entrypoint": {"operation_id": OPERATION},
        "procedure_ref": format!("procedure.{id}"),
        "priority": 100,
        "trigger": trigger,
        "feedback_stop": {
            "kind": "outcome",
            "task_id": id,
            "outcome_key": "completed",
            "comparison": "eq",
            "value": {"type": "boolean", "value": true}
        },
        "consumes": consumes,
        "produces": produces,
        "on_failure": {
            "action": "continue",
            "retry_limit": 2,
            "retry_backoff_ms": 30000,
            "escalation_threshold": 3
        },
        "sensitive": false,
        "next_run_clamp_ms": DAY_MS,
        "yield_points": [],
        "expected_duration_ms": 60000,
        "cooldown_ms": 1000,
        "load_profile": {"kind": "weighted", "cpu_milli": 200, "gpu_milli": 100, "io_milli": 300},
        "strategic_weight_milli": 1000,
        "instance_overrides": []
    })
}

/// An hourly task that consumes `amount` of `pool` a run and reserves `at_least` of it.
fn reserving(id: &str, pool: &str, amount: u64, at_least: u64) -> Value {
    let mut task = rule(id, hourly(), json!([consume(pool, amount)]), json!([]));
    task["reserves"] = json!([{"pool_id": pool, "at_least": at_least}]);
    task
}

/// `task` that also spends 1.5 of `pool` a run by expectation and reserves 10 of it, so a dispatch of
/// it is told no turns (`run_cap`) and leaves no pool unread.
fn uncounted(mut task: Value, pool: &str) -> Value {
    let spent = json!({
        "pool_id": pool,
        "direction": "consume",
        "expected_amount_milli": 1500,
        "observation_source": "scan_verified",
        "confidence_milli": 1000
    });
    let kept = json!({"pool_id": pool, "at_least": 10});
    for (member, entry) in [("consumes", spent), ("reserves", kept)] {
        let mut entries = task[member].as_array().cloned().unwrap_or_default();
        entries.push(entry);
        task[member] = Value::Array(entries);
    }
    task
}

/// A task judged by net benefit, of the fixed value `value`.
fn judged_of(value: i64, id: &str, trigger: Value, consumes: Value) -> Value {
    let mut task = rule(id, trigger, consumes, json!([]));
    task["benefit_judged"] = json!(true);
    task["benefit_fixed_value_milli"] = json!(value);
    task
}

/// [`judged_of`] a value above what any run of these tests costs.
fn judged(id: &str, trigger: Value, consumes: Value) -> Value {
    judged_of(1_000_000, id, trigger, consumes)
}

/// `task_p`, hourly and judged, of the fixed value `value`, producing 10 of the goal's pool a run.
fn producer(value: i64) -> Value {
    let mut task = judged_of(value, "task_p", hourly(), json!([]));
    task["produces"] = json!([produce(GOAL, 10)]);
    task
}

/// A pool of `instance-a` of `capacity` that does not regenerate, read from `resource.<the id
/// without "pool.">`, without a valuation.
fn declared_pool(id: &str, capacity: Value) -> Value {
    json!({
        "id": id,
        "scope": {"kind": "instance", "instance_id": A},
        "capacity": capacity,
        "projection": {"kind": "none"},
        "observation": {"kind": "fact", "fact_key": format!("resource.{}", &id["pool.".len()..])},
        "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 500},
        "group_delay": {"minimum_delay_ms": 60000, "maximum_delay_ms": 300000}
    })
}

/// [`declared_pool`] of capacity 1000 valued 1000 milli a unit, with the lines `(hard, stop, trigger)`
/// when it writes them.
fn valued_pool(id: &str, lines: Option<(u64, u64, Option<u64>)>) -> Value {
    let mut pool = declared_pool(id, json!(1000));
    pool["valuation"] =
        json!({"name": "Fixture", "unit": "unit", "scale": 1, "base_weight_milli": 1000});
    if let Some((hard, stop, trigger)) = lines {
        pool["hard_line"] = json!(hard);
        pool["stop_line"] = json!(stop);
        if let Some(trigger) = trigger {
            pool["trigger_line"] = json!(trigger);
        }
    }
    pool
}

fn pools() -> Value {
    let mut currency = declared_pool(CURRENCY, json!(100_000));
    currency["spend_line"] =
        json!({"price_milli": 100_000, "scale": 100, "income_floor_milli_per_day": 0});
    let mut aimed = declared_pool(GOAL, json!(1_000_000));
    aimed["target_defaults"] = json!({"scale": 10, "importance_milli": 1000});
    let mut regen = valued_pool(REGEN, Some((10, 120, Some(150))));
    regen["projection"] = json!({"amount": 1, "per_ms": STEP_MS});
    let mut bounded = declared_pool(
        BOUNDED,
        json!({"type": "fact", "fact_key": STOCK_KEY, "offset": 0}),
    );
    bounded["projection"] = json!({"amount": 1000, "per_ms": MINUTE_MS});
    json!([
        declared_pool(STOCK, json!(1000)),
        valued_pool(LINED, Some((100, 900, None))),
        valued_pool(PLAIN, None),
        valued_pool(CAPPED, Some((100, 500, Some(700)))),
        currency,
        aimed,
        regen,
        bounded
    ])
}

/// The catalog of `tasks` over `pool_list` and `events`, with the selection document when given, its
/// activity window open all day.
fn catalog(
    tasks: Vec<Value>,
    pool_list: Value,
    events: Value,
    document: Option<&Value>,
) -> CompiledCatalog {
    let header = json!({
        "catalog_id": "fixture.522-b4a",
        "catalog_version": 1,
        "approval_refs": ["approval:fixture-522-b4a"]
    });
    let written = |member: &str, entries: Value| {
        let mut written = json!({
            "schema_version": SCHEDULING_SCHEMA_VERSION_V2,
            "catalog": header,
        });
        written[member] = entries;
        written
    };
    let profile = json!({
        "id": "fixture-activity",
        "scope": {"kind": "game", "game_id": GAME},
        "windows": [{
            "weekdays": [1, 2, 3, 4, 5, 6, 7],
            "utc_offset_minutes": 0,
            "start_minute_of_day": 0,
            "end_minute_of_day": 0
        }],
        "daily_budget": 24,
        "max_window_iterations": 4,
        "session_max_ms": 7200000,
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
    let source = |name: &str, written: &Value| {
        CatalogDocumentSource::new(
            format!("memory://fixture-522-b4a/{name}.json"),
            serde_json::to_vec(written).expect("fixture document bytes"),
        )
    };
    compile_catalog(&CatalogSources {
        tasks: source("tasks", &written("tasks", Value::Array(tasks))),
        pools: source("pools", &written("pools", pool_list)),
        activity: source("activity", &written("profiles", json!([profile]))),
        timeline: source("timeline", &written("events", events)),
        selection: document.map(|document| source("selection", document)),
    })
    .unwrap_or_else(|failure| panic!("the catalog compiles: {:?}", failure.diagnostics()))
}
