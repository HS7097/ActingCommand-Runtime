// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b, the chain's head (the coordinator's rulings of 12-26 on B4b, supplement F;
// contracts/resource-readings.md, "Bookings", *In a chain*), over the catalog of `gate_522_book_b4a`:
// which task is the head of a chain that only hands a key on to the steps after it. What each step does
// to the key is given: the host reads it from the step's package and its catalog entry.
//
// Names are made up; no clock is read.

use super::*;
use crate::{ChainStep, chain_head_hands_on};
use ChainStep::{Books, Unbooked, Untouched};

const HEAD: &str = "task_head";
const STEP: &str = "task_step";
const LAST: &str = "task_last";

/// Due once `task_id` ended `state` since the task's own last run.
fn ended(task_id: &str, state: &str) -> Value {
    json!({
        "kind": "dependency_completed",
        "task_id": task_id,
        "terminal_states": [state],
        "since_own_run": true
    })
}

fn all(predicates: Value) -> Value {
    json!({"kind": "all", "predicates": predicates})
}

/// The unmarked task `id`, due by `trigger`.
fn task(id: &str, trigger: Value) -> Value {
    rule(id, trigger, json!([]), json!([]))
}

/// The unmarked task `id` that follows `task_id`.
fn follows(id: &str, task_id: &str) -> Value {
    task(id, all(json!([hourly(), ended(task_id, "succeeded")])))
}

/// Whether [`HEAD`], of a catalog of `tasks`, hands on a key to which each step does what `does` says.
fn hands_on(tasks: &[Value], does: &[(&str, ChainStep)]) -> bool {
    let catalog = catalog(tasks.to_vec(), pools(), json!([]), None);
    chain_head_hands_on(&catalog, &instance(A, &[]), HEAD, |step| {
        does.iter()
            .find(|(id, _)| *id == step.id)
            .map(|(_, does)| *does)
            .unwrap_or_else(|| panic!("{} is no step after the head", step.id))
    })
}

// The key is handed on where every step after the head that may change it books it, and every way on
// comes to a step that books it, one step on or two: a step that only navigates between is no matter,
// nor one after the step that books. Not with no step at all, with an end that books nothing, one of
// several among them, with a step that may change the key and does not book it, wherever it stands, nor
// with a ring of steps that never comes to one that books. A step waits for the head's success through
// `all` alone: one that takes another way too, or waits for a failure, is no step of it; and one the
// instance's override turns off is waited for by nobody.
#[test]
fn the_head_of_a_chain_hands_a_key_on_when_every_way_on_books_it() {
    let head = || task(HEAD, hourly());
    let one = || vec![head(), follows(STEP, HEAD)];
    let line = || vec![head(), follows(STEP, HEAD), follows(LAST, STEP)];
    let fork = || vec![head(), follows(STEP, HEAD), follows(LAST, HEAD)];
    for (case, tasks, does, expected) in [
        ("no step", vec![head()], vec![], false),
        ("it books", one(), vec![(STEP, Books)], true),
        ("it books nothing", one(), vec![(STEP, Untouched)], false),
        ("it may change it", one(), vec![(STEP, Unbooked)], false),
        (
            "the last books",
            line(),
            vec![(STEP, Untouched), (LAST, Books)],
            true,
        ),
        (
            "the first books",
            line(),
            vec![(STEP, Books), (LAST, Untouched)],
            true,
        ),
        (
            "one after it may change it",
            line(),
            vec![(STEP, Books), (LAST, Unbooked)],
            false,
        ),
        (
            "none of two books",
            line(),
            vec![(STEP, Untouched), (LAST, Untouched)],
            false,
        ),
        (
            "either books",
            fork(),
            vec![(STEP, Books), (LAST, Books)],
            true,
        ),
        (
            "one of the two does not",
            fork(),
            vec![(STEP, Books), (LAST, Untouched)],
            false,
        ),
    ] {
        assert_eq!(hands_on(&tasks, &does), expected, "{case}");
    }

    let mut ring = one();
    ring.push(task(
        "task_a",
        all(json!([
            ended(HEAD, "succeeded"),
            ended("task_b", "succeeded")
        ])),
    ));
    ring.push(follows("task_b", "task_a"));
    let does = [(STEP, Books), ("task_a", Untouched), ("task_b", Untouched)];
    assert!(!hands_on(&ring, &does), "a ring");

    let another_way = json!({"kind": "any", "predicates": [hourly(), ended(HEAD, "succeeded")]});
    for trigger in [another_way, ended(HEAD, "failed")] {
        assert!(!hands_on(&[head(), task(STEP, trigger)], &[]), "no link");
    }

    let mut off = fork();
    off[2]["instance_overrides"] = json!([{
        "instance_id": A,
        "enabled": false,
        "priority": null,
        "strategic_weight_milli": null,
        "load_profile": null
    }]);
    assert!(hands_on(&off, &[(STEP, Books)]), "a step turned off");
}

// The head is the first business task of its chain, whatever unmarked step leads to it: a reading or a
// return home. A business task that follows another, however far up, is a step of that one's chain, and
// an unmarked task that follows anything is a step too.
#[test]
fn only_the_first_business_task_of_a_chain_is_its_head() {
    let business = |id: &str, trigger: Value| judged(id, trigger, json!([]));
    let after = |task_id: &str| all(json!([hourly(), ended(task_id, "succeeded")]));
    let step = || follows(STEP, HEAD);
    for (case, tasks, expected) in [
        (
            "after an unmarked task",
            vec![
                task("task_reads", hourly()),
                business(HEAD, after("task_reads")),
                step(),
            ],
            true,
        ),
        (
            "after a business task",
            vec![
                business("task_first", hourly()),
                business(HEAD, after("task_first")),
                step(),
            ],
            false,
        ),
        (
            "after a business task, an unmarked one between",
            vec![
                business("task_first", hourly()),
                follows("task_reads", "task_first"),
                business(HEAD, after("task_reads")),
                step(),
            ],
            false,
        ),
        (
            "unmarked, after an unmarked task",
            vec![
                task("task_reads", hourly()),
                follows(HEAD, "task_reads"),
                step(),
            ],
            false,
        ),
    ] {
        assert_eq!(hands_on(&tasks, &[(STEP, Books)]), expected, "{case}");
    }
}
