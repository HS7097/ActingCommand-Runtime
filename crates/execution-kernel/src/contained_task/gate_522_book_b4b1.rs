// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b, question 5;
// `contracts/resource-readings.md`, "Bookings", *Counting*), the kernel's half: how a package makes the
// turns its run is told to make, read from the task alone. The device, the pack, the pages and the
// paths are the parent file's; the packages of a press, a loop and a select are admitted whole, and a
// designated effect set's, an external step's and a seeking scan's tasks are read as admission reads
// them.

use super::*;
use crate::contained_task::gate_500_seek::{pick_task, seek_scan};

const RUN_CAP_READ: &str = "session.dispatch.schedule.run_cap";
// Another number a dispatch may hand, and two variables of the package, a number and a name.
const GAP: &str = "session.dispatch.schedule.gap_remaining.0";
const TIMES: &str = "session.dispatch.parameter.times";
const STAGE: &str = "session.dispatch.parameter.stage";

fn one_run() -> PackageTurns {
    PackageTurns {
        turns: TurnUse::OneRun,
        told_elsewhere: false,
        repeats: false,
    }
}

fn one_by_one(operations: &[&str], told_elsewhere: bool) -> PackageTurns {
    PackageTurns {
        turns: TurnUse::OneByOne {
            operations: operations
                .iter()
                .map(|operation| (*operation).to_owned())
                .collect(),
        },
        told_elsewhere,
        repeats: false,
    }
}

fn on_one_page(told_elsewhere: bool) -> PackageTurns {
    PackageTurns {
        turns: TurnUse::OnOnePage,
        told_elsewhere,
        repeats: false,
    }
}

// The turns of `task`, read without its admission.
fn read(task: &Value) -> PackageTurns {
    let program: TaskProgram = serde_json::from_value(task.clone()).expect("a task program");
    program.turns()
}

// The select loop's path, and without `looped` the same path gone once.
fn choosing(looped: bool) -> Value {
    let mut task = select_task(3);
    if !looped && let Some(members) = task.as_object_mut() {
        members.remove("loop");
    }
    task
}

// The turns of that path's package, whose policy reads `fact_key`, of the type `value_type`.
fn choosing_by(looped: bool, fact_key: &str, value_type: Value) -> PackageTurns {
    let mut policy = member_policy();
    policy["facts"] = json!([{"fact_key": fact_key, "value_type": value_type,
                              "max_age_ms": 60_000, "minimum_confidence_milli": 900}]);
    PreparedContainedTask::load_with_vision_provider(
        INSTANCE,
        &package_with(&control(4), &choosing(looped), &policy),
        Arc::new(Shown),
    )
    .unwrap_or_else(|error| panic!("{fact_key}: refused: {error}"))
    .turns()
}

// A package that reads no number makes one turn a run, a constant press count being part of it, and so
// does one whose select goes by its frame and its policy's constants alone. A loop's rounds, and the
// designated effects whose cap `run_cap` or a stored fact gives, make the turns one after another by
// their operations. A press count a fact gives, the dialog's maximum and a select whose policy reads
// `run_cap` set them on one page, inside a loop too.
//
// Fix round 1. Every other value of the dispatch a step goes by, a name as well as a number, is told
// elsewhere: in a select's policy, in a press count, in a cap, and as the page a scan seeks. So is a
// stored fact a select's policy reads (and a round's own reading of it), and so is an external step
// whatever its arguments. A constant cap above 1, of a designated effect or of an operation, says the
// run may do it again; a cap of 1 does not.
#[test]
fn book_b4b1_k1_how_a_package_takes_its_turns() {
    let turns = |case: &str, task: &Value| admitted(case, task).turns();
    assert_eq!(
        turns("no number", &task("done", click_path(), None)),
        one_run()
    );
    assert_eq!(
        turns("a constant press count", &maximum_task(json!(3), None)),
        one_run()
    );
    assert_eq!(
        turns("a select by its policy's constants", &choosing(false)),
        one_run()
    );
    assert_eq!(
        turns("a loop", &click_task(3, ROUND_MS, MARK)),
        one_by_one(&["buy", "ok"], false)
    );
    assert_eq!(
        turns("a select loop", &choosing(true)),
        one_by_one(&["ok", "pick"], false)
    );
    for (case, presses, at_most, told_elsewhere) in [
        (
            "the run cap",
            json!({"fact_key": RUN_CAP_READ, "minus": 1}),
            None,
            false,
        ),
        ("a variable", json!({"fact_key": TIMES}), None, true),
        ("a stored fact", json!({"fact_key": OTHER_KEY}), None, true),
        ("the maximum", json!({"maximum": true}), None, false),
        ("in a loop", json!({"maximum": true}), Some(3), false),
    ] {
        assert_eq!(
            turns(case, &maximum_task(presses, at_most)),
            on_one_page(told_elsewhere),
            "{case}"
        );
    }

    let integer = json!({"type": "integer"});
    let names = json!({"type": "enum_string", "allowed": ["stage_a", "stage_b"]});
    for (looped, fact_key, value_type, told_elsewhere) in [
        (true, RUN_CAP_READ, &integer, false),
        (false, RUN_CAP_READ, &integer, false),
        (true, GAP, &integer, true),
        (true, TIMES, &integer, true),
        (true, STAGE, &names, true),
        (false, STAGE, &names, true),
        (false, OTHER_KEY, &integer, true),
    ] {
        assert_eq!(
            choosing_by(looped, fact_key, value_type.clone()),
            on_one_page(told_elsewhere),
            "{fact_key}, looped: {looped}"
        );
    }
    assert_eq!(
        admitted_priced(
            "a round's reading",
            &priced_task(5, Some(json!(["balance"]))),
            BALANCE_KEY,
            None
        )
        .turns(),
        on_one_page(true)
    );
    // Read without its admission, it holds no policy: the page its scan seeks alone.
    assert_eq!(read(&pick_task(seek_scan())), on_one_page(true));

    let collecting = || {
        task(
            "done",
            vec![tap("collect", "home", "home"), tap("leave", "home", "done")],
            None,
        )
    };
    let designated = |effects: Value| {
        let mut declared = collecting();
        declared["scheduling_outcome"] = json!({
            "designated_effects": effects,
            "mappings": [{"outcome_key": "collected", "effect": "designated_effect_completed",
                          "terminal_pages": ["done"]}]
        });
        read(&declared)
    };
    let capped_at = |max_runs: u32| {
        let mut declared = collecting();
        declared["operations"][0]["max_runs"] = json!(max_runs);
        read(&declared)
    };
    for (cap, repeats) in [(1, false), (5, true)] {
        let expected = PackageTurns {
            repeats,
            ..one_run()
        };
        assert_eq!(
            designated(json!([{"operation_id": "collect", "max_repeats": cap}])),
            expected,
            "max_repeats {cap}"
        );
        assert_eq!(capped_at(cap), expected, "max_runs {cap}");
    }
    for (fact_key, expected) in [
        (RUN_CAP_READ, one_by_one(&["collect"], false)),
        (OTHER_KEY, one_by_one(&["collect"], true)),
        (TIMES, on_one_page(true)),
    ] {
        assert_eq!(
            designated(json!([
                {"operation_id": "collect", "max_repeats": {"fact_key": fact_key}},
                {"operation_id": "leave"}
            ])),
            expected,
            "{fact_key}"
        );
    }

    let external = |argument: &str| {
        read(&task(
            "done",
            vec![
                tap("open", "home", "list"),
                json!({"id": "run", "from": "list", "to": "done",
                       "external": {"runner": "stage_runner", "args": ["--mode", argument],
                                    "max_ms": 1_000}}),
            ],
            None,
        ))
    };
    for argument in ["fast", "{var:times}", "{var:stage}"] {
        assert_eq!(external(argument), on_one_page(true), "{argument}");
    }
}

// Workflow #522 BOOK-B4b-4a (`contracts/resource-readings.md`, "Reconciliation", *Proved*): a package has
// a select step whether it goes round or not, and though its turns say one a run; presses and rounds alone
// are none.
#[test]
fn book_b4b4a_k1_a_package_with_a_select_step_says_that_it_chooses() {
    for (case, task, chooses) in [
        ("taps", task("done", click_path(), None), false),
        ("presses", maximum_task(json!(3), None), false),
        ("a loop of taps", click_task(3, ROUND_MS, MARK), false),
        ("a select, one turn", choosing(false), true),
        ("a loop of selects", choosing(true), true),
    ] {
        assert_eq!(admitted(case, &task).chooses(), chooses, "{case}");
    }
}
