// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B5-1 (the coordinator's rulings of 12-26 on B5; `contracts/runtime-interface.md`,
// "The pools of an application"), on the bench of `gate_522_book_b4a3`: a view of the pools that asks
// for it (`PoolView.with_book`) says beside the readings what the instance's resource book says.
//
// - e1: the views that do not ask answer the same with the switch on as with it off;
// - e2: with the switch off the view says so, holds no book and reads none;
// - e3: each reason a key's book is stopped is said by its word, and a row that says nothing to the
//   scheduler stands beside no reading;
// - e4: a view changes nothing an evaluation reads.
//
// The keys, the runs and the events are made up. Nothing sleeps and nothing here reads a clock but the
// bench's manual one.

use super::*;
use actingcommand_contract::{PoolBookState, PoolBookStop, PoolView, PoolViewBook};

// A's view of its pools, asked for the book or not.
fn view_of(bench: &Bench, with_book: bool) -> PoolView {
    let receipt = bench.send(RuntimeOperation::PoolView {
        instance_alias: A.to_owned(),
        with_book,
    });
    let Some(RuntimeResult::PoolViewed { view }) = receipt.result() else {
        panic!("a pool view: {receipt:?}");
    };
    assert!(view.is_well_formed(), "{view:?}");
    assert_eq!(view.book_in_use.is_some(), with_book, "{view:?}");
    (**view).clone()
}

// Whether A's books are in use, and what stands beside the reading of its pool of `KEY_A`.
fn beside(bench: &Bench) -> (Option<bool>, Option<PoolViewBook>) {
    let view = view_of(bench, true);
    let row = view
        .pools
        .iter()
        .find(|row| row.fact_key.as_deref() == Some(KEY_A))
        .unwrap_or_else(|| panic!("the pool of {KEY_A}: {view:?}"));
    (view.book_in_use, row.book)
}

// The book of a row of two runs on the reading at `at`, last set then, stopped by `stop`.
fn stopped_by(stop: PoolBookStop, at: u64) -> PoolViewBook {
    PoolViewBook {
        state: PoolBookState::Stopped,
        current: None,
        unconfirmed_gain: false,
        base_observed_at_unix_ms: Some(at),
        as_of_unix_ms: at,
        runs: Some(2),
        stopped_by: Some(stop),
    }
}

// The same row in force, booked at `current`.
fn in_force_at(current: i64, unconfirmed_gain: bool, at: u64) -> PoolViewBook {
    PoolViewBook {
        state: PoolBookState::InForce,
        current: Some(current),
        unconfirmed_gain,
        stopped_by: None,
        ..stopped_by(PoolBookStop::Restart, at)
    }
}

// A record of A's book another writer made, which the format cannot read, written now.
fn write_unreadable_book(bench: &Bench) {
    bench
        .host
        .publish_resource_book_value_for_test(
            A,
            ContractFactValue::RecordList(vec![BTreeMap::from([(
                "neutral".to_owned(),
                FactScalar::Integer(1),
            )])]),
            "stored",
        )
        .expect("a record another writer made");
}

fn viewed_book_reads(bench: &Bench) -> usize {
    bench
        .host
        .viewed_book_reads_for_test()
        .expect("the views' reads of the books")
}

// `value` without when it was read and at which position of the ledger, at any depth.
fn timeless(value: &Value) -> Value {
    match value {
        Value::Object(members) => Value::Object(
            members
                .iter()
                .filter(|(member, _)| {
                    ![
                        "read_at_unix_ms",
                        "evaluated_at_unix_ms",
                        "as_of_ledger_position",
                    ]
                    .contains(&member.as_str())
                })
                .map(|(member, item)| (member.clone(), timeless(item)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(timeless).collect()),
        other => other.clone(),
    }
}

// The answers of the reading faces that ask for no book, whole but for when they were read: the pools'
// view, the targetable pools and the goal page.
fn unasked(bench: &Bench) -> [Value; 3] {
    let targets = bench.send(RuntimeOperation::ResourceTargetView {
        instance_alias: A.to_owned(),
    });
    let goals = bench.send(RuntimeOperation::GoalView {
        instance_alias: A.to_owned(),
    });
    [
        serde_json::to_value(view_of(bench, false)).expect("the pools' view"),
        serde_json::to_value(targets.result()).expect("the targetable pools"),
        serde_json::to_value(goals.result()).expect("the goal page"),
    ]
    .map(|answer| timeless(&answer))
}

// The members `value` holds.
fn members(value: &Value) -> BTreeSet<&str> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("an object: {value}"))
        .keys()
        .map(String::as_str)
        .collect()
}

// e1. The record says 100 and the row in force 40: off, the task is due by the record; on, it is not,
// by the row. The views that ask for no book answer the same either way, member for member: the pools'
// view holds the members it had, its row too, none of them a book's, and gives 100. The one that asks
// answers that very view with `book_in_use` and the row's `book` beside.
#[test]
fn book_b5_e1_the_views_not_asked_for_a_book_answer_as_before() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[]);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    bench.book(A, KEY_A, &booked(&event, at, 60));
    assert_due(&bench.evaluate(), TASK_A, EligibilityState::True, "off");
    let off = unasked(&bench);
    assert_eq!(
        members(&off[0]),
        BTreeSet::from(["instance_alias", "catalog_hash", "pools", "pools_total"])
    );
    assert_eq!(
        members(&off[0]["pools"][0]),
        BTreeSet::from([
            "pool",
            "source",
            "fact_key",
            "current",
            "observed_at_unix_ms",
            "fresh_until_unix_ms",
            "capacity",
        ])
    );
    assert_eq!(off[0]["pools"][0]["current"], json!(100));

    bench.switch(true);
    assert_due(&bench.evaluate(), TASK_A, EligibilityState::False, "on");
    assert_eq!(unasked(&bench), off);
    assert_eq!(viewed_book_reads(&bench), 0, "no view asked for a book");

    let mut asked = view_of(&bench, true);
    assert_eq!(asked.book_in_use.take(), Some(true));
    assert_eq!(asked.pools[0].book.take(), Some(in_force_at(40, false, at)));
    assert_eq!(
        timeless(&serde_json::to_value(asked).expect("the asked view")),
        off[0]
    );
    bench.close();
}

// e2. The switch off, the default, and a row in force in the book: the view that asks says that books are
// not in use, its rows are those of one that does not, and no book is read. Turned on, it is read, once a
// view, and none of those reads counts as an evaluation's.
#[test]
fn book_b5_e2_switched_off_an_asked_view_says_so_and_reads_no_book() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[]);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    bench.book(A, KEY_A, &booked(&event, at, 60));
    let asked = view_of(&bench, true);
    assert_eq!(asked.book_in_use, Some(false));
    assert_eq!(asked.pools, view_of(&bench, false).pools);
    assert_eq!((viewed_book_reads(&bench), bench.book_reads()), (0, 0));

    bench.switch(true);
    assert_eq!(
        beside(&bench),
        (Some(true), Some(in_force_at(40, false, at)))
    );
    assert_eq!(
        beside(&bench),
        (Some(true), Some(in_force_at(40, false, at)))
    );
    assert_eq!((viewed_book_reads(&bench), bench.book_reads()), (2, 0));
    bench.close();
}

// e3. The switch on. A row in force gives its amount, with whether a gain no reading showed is in it.
// Each word of `stopped_by` once: the seven a row ends with; `past_capacity`, a row in force at 130 of a
// pool of 120; `book_unwritten`, a stop the store refused, the row still in force; `book_unreadable`, a
// book the format cannot read, with no base and no runs; `switched_off`, beside `book_in_use` `false`,
// until the key is read. A row that ended says its own end whatever else holds: after the unreadable
// book, one that ended `underflow`. A row that ended `drift`, a held one, one no run booked on and one
// on another record stand beside no reading, and nothing does once the key was read again.
#[test]
fn book_b5_e3_each_stop_is_said_with_its_cause() {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[A]);
    let unbooked = bench.package("unbooked", false);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    let says = |case: &str, in_use: bool, book: Option<PoolViewBook>| {
        assert_eq!(beside(&bench), (Some(in_use), book), "{case}");
    };
    says("no book", true, None);

    let live = booked(&event, at, 60);
    let gained = |gains: i64| in_force(&event, 100, at, gains, 0, 2, ("run-0", "run-1"), at);
    let ended = |row: &ResourceBookRow, reason| {
        stopped(row, ResourceBookState::Ended, reason, Some("run-2"))
    };
    let past = Some(stopped_by(PoolBookStop::PastCapacity, at));
    for (case, row, book) in [
        ("in force", live.clone(), Some(in_force_at(40, false, at))),
        ("a gain", gained(10), Some(in_force_at(110, true, at))),
        ("past its capacity", gained(30), past),
        ("drifted", ended(&live, ResourceBookEndReason::Drift), None),
        (
            "held",
            stopped(
                &live,
                ResourceBookState::Held,
                ResourceBookEndReason::Drift,
                Some("event-r"),
            ),
            None,
        ),
        (
            "no run booked on it",
            ended(
                &in_force(&event, 100, at, 0, 0, 0, ("", ""), at),
                ResourceBookEndReason::RunUnbooked,
            ),
            None,
        ),
        (
            "on another record",
            ResourceBookRow {
                base_event: "event-other".to_owned(),
                ..live.clone()
            },
            None,
        ),
    ] {
        bench.book(A, KEY_A, &row);
        says(case, true, book);
    }
    for (reason, stop) in [
        (
            ResourceBookEndReason::RunUnbooked,
            PoolBookStop::RunUnbooked,
        ),
        (ResourceBookEndReason::Underflow, PoolBookStop::Underflow),
        (ResourceBookEndReason::MaxRuns, PoolBookStop::MaxRuns),
        (ResourceBookEndReason::Takeover, PoolBookStop::Takeover),
        (
            ResourceBookEndReason::OutsideInput,
            PoolBookStop::OutsideInput,
        ),
        (ResourceBookEndReason::Restart, PoolBookStop::Restart),
        (
            ResourceBookEndReason::TurnsUncounted,
            PoolBookStop::TurnsUncounted,
        ),
    ] {
        bench.book(A, KEY_A, &ended(&live, reason));
        says(reason.as_str(), true, Some(stopped_by(stop, at)));
    }

    bench.book(A, KEY_A, &booked(&event, at, 30));
    // Past the books' records, each written a millisecond after the one before.
    bench.advance(1_000);
    bench
        .host
        .refuse_book_write_for_test()
        .expect("refuse the next write");
    bench.run(&unbooked);
    assert_eq!(bench.row(A, KEY_A).state, ResourceBookState::InForce);
    says(
        "the stop refused",
        true,
        Some(stopped_by(PoolBookStop::BookUnwritten, at)),
    );

    let written = bench.advance(1_000);
    write_unreadable_book(&bench);
    says(
        "a book it cannot read",
        true,
        Some(PoolViewBook {
            base_observed_at_unix_ms: None,
            as_of_unix_ms: written,
            runs: None,
            ..stopped_by(PoolBookStop::BookUnreadable, at)
        }),
    );
    bench.book(
        A,
        KEY_A,
        &ended(&booked(&event, at, 30), ResourceBookEndReason::Underflow),
    );
    says(
        "a row that ended by itself, after it",
        true,
        Some(PoolViewBook {
            as_of_unix_ms: written,
            ..stopped_by(PoolBookStop::Underflow, at)
        }),
    );
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    says("read again", true, None);

    bench.book(A, KEY_A, &booked(&event, at, 60));
    bench.switch(false);
    says(
        "turned off",
        false,
        Some(stopped_by(PoolBookStop::SwitchedOff, at)),
    );
    bench.advance(1_000);
    bench.read(A, KEY_A, 90);
    says("read since", false, None);
    bench.close();
}

/// What leaves A's booked key waiting for a reading.
#[derive(Debug, Clone, Copy)]
enum Doubted {
    /// The switch is turned off.
    SwitchedOff,
    /// The stored book is one the format cannot read.
    Unreadable,
    /// The write that would have stopped its row is refused.
    Unwritten,
}

/// One evaluation after it: when, what it decided and by which inputs, how many times an evaluation
/// has read a book, and the ledger's records since the one before.
type Lived = (&'static str, Vec<String>, usize, Vec<EventType>);

// What `evaluation` decided of each task (its state, its eligibility and its reasons' codes), and each
// dispatch with the inputs' identity, named by where it first came in `identities`: two hosts that
// evaluated the same say the same, whatever the identifiers of their events.
fn told(evaluation: &PolicyEvaluation, identities: &mut Vec<String>) -> Vec<String> {
    let mut told = evaluation
        .decisions
        .iter()
        .map(|decision| {
            let codes = decision
                .reasons
                .iter()
                .map(|reason| reason.outcome.code().as_str())
                .collect::<Vec<_>>();
            format!(
                "{} {:?} {:?} {:?} {codes:?}",
                decision.task_id, decision.instance_id, decision.state, decision.eligibility
            )
        })
        .collect::<Vec<_>>();
    for intent in &evaluation.dispatch_intents {
        let known = identities
            .iter()
            .position(|identity| *identity == intent.fact_snapshot_id);
        let index = known.unwrap_or_else(|| {
            identities.push(intent.fact_snapshot_id.clone());
            identities.len() - 1
        });
        told.push(format!("{} by the inputs {index}", intent.task_id));
    }
    told
}

fn recorded(bench: &Bench) -> Vec<EventType> {
    bench
        .host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger's records")
        .iter()
        .map(PersistedEvent::event_type)
        .collect()
}

// Views of A's pools on `client`, asked for the book and not: what is noted of A's book, the reads of it
// an evaluation made and the ledger are after each what they were before.
fn look(bench: &Bench, client: &mut TestClient) {
    let state = || {
        (
            bench
                .host
                .book_doubt_for_test(A)
                .expect("what is noted of A's book"),
            bench.book_reads(),
            recorded(bench).len(),
        )
    };
    let before = state();
    for with_book in [true, false, true] {
        let request = client.request(RuntimeOperation::PoolView {
            instance_alias: A.to_owned(),
            with_book,
        });
        let receipt = client.send(&request);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        assert_eq!(state(), before, "with_book: {with_book}");
    }
}

// Both keys read 100, 70 booked on A's, and then `how`. Four evaluations, a second apart, A's key read
// before the third; with `looks`, views of A's pools before and after each and once the key was read.
fn lived(how: Doubted, looks: bool) -> Vec<Lived> {
    let bench = Bench::new(&sources(KEY_A, "greater_than_or_equal"), &[A]);
    let unbooked = bench.package("unbooked", false);
    let at = bench.advance(1_000);
    let event = bench.read(A, KEY_A, 100);
    bench.read(B, KEY_A, 100);
    bench.book(A, KEY_A, &booked(&event, at, 30));
    match how {
        Doubted::SwitchedOff => bench.switch(false),
        Doubted::Unreadable => {
            bench.advance(1_000);
            write_unreadable_book(&bench);
        }
        Doubted::Unwritten => {
            bench
                .host
                .refuse_book_write_for_test()
                .expect("refuse the next write");
            bench.run(&unbooked);
        }
    }
    let mut client = TestClient::connect(&bench.host);
    client.set_receipt_read_timeout();
    let mut look = || {
        if looks {
            look(&bench, &mut client);
        }
    };
    let mut identities = Vec::new();
    let mut lived = Vec::new();
    for (step, due) in [
        ("waits", EligibilityState::Unknown),
        ("waits still", EligibilityState::Unknown),
        ("read", EligibilityState::True),
        ("read before", EligibilityState::True),
    ] {
        let earlier = recorded(&bench).len();
        bench.advance(1_000);
        look();
        if step == "read" {
            bench.read(A, KEY_A, 90);
            look();
        }
        let evaluation = bench.evaluate();
        look();
        assert_due(&evaluation, TASK_A, due, step);
        lived.push((
            step,
            told(&evaluation, &mut identities),
            bench.book_reads(),
            recorded(&bench).split_off(earlier),
        ));
    }
    drop(client);
    bench.close();
    lived
}

// e4 (the coordinator's rulings of 12-26 on B5, A). A key that waits for a reading because the switch was
// turned off, the book could not be read or a stop could not be written, each lived twice, once with
// views asked in between, before the first evaluation met it too: the evaluations decide the same, by
// inputs whose identity changes at the same ones, read the book as often and leave the same records.
// Within the life that is looked at, no view changes what is noted of the book, counts as an
// evaluation's read of it or records anything.
#[test]
fn book_b5_e4_a_view_changes_nothing_an_evaluation_reads() {
    for how in [
        Doubted::SwitchedOff,
        Doubted::Unreadable,
        Doubted::Unwritten,
    ] {
        assert_eq!(lived(how, true), lived(how, false), "{how:?}");
    }
}
