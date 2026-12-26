// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b, question 5;
// `contracts/resource-readings.md`, "Bookings", *Counting*), the kernel's half: how a package makes the
// turns its run is told to make, read from the task alone. The device, the pack, the pages and the
// paths are the parent file's; the packages of a press, a loop and a select are admitted whole, and a
// designated effect set's and an external step's tasks are read as admission reads them.

use super::*;

const RUN_CAP_READ: &str = "session.dispatch.schedule.run_cap";
// Another number a dispatch may hand, and two variables of the package.
const GAP: &str = "session.dispatch.schedule.gap_remaining.0";
const TIMES: &str = "session.dispatch.parameter.times";
const STAGE: &str = "session.dispatch.parameter.stage";

fn one_run() -> PackageTurns {
    PackageTurns {
        turns: TurnUse::OneRun,
        told_elsewhere: false,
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
    }
}

fn on_one_page(told_elsewhere: bool) -> PackageTurns {
    PackageTurns {
        turns: TurnUse::OnOnePage,
        told_elsewhere,
    }
}

// The turns of `task` in a package that declares the `integer` variable `times` and the `choice`
// variable `stage`, read without its admission.
fn read(task: &Value) -> PackageTurns {
    let mut declared = control(2);
    declared["variables"] = json!([
        {"name": "times", "type": "integer", "title": {"en": "Times"}, "min": 1, "max": 9,
         "default": 1},
        {"name": "stage", "type": "choice", "title": {"en": "Stage"},
         "options": [{"value": "stage_a", "title": {"en": "A"}},
                     {"value": "stage_b", "title": {"en": "B"}}],
         "default": "stage_a"}
    ]);
    let control = parse_task_control_declaration(declared).expect("a valid control");
    let program: TaskProgram = serde_json::from_value(task.clone()).expect("a task program");
    program.turns(&control.variables)
}

// The select loop's package whose policy reads `fact_key`, of the type `value_type`.
fn choosing_by(fact_key: &str, value_type: Value) -> PackageTurns {
    let mut policy = member_policy();
    policy["facts"] = json!([{"fact_key": fact_key, "value_type": value_type,
                              "max_age_ms": 60_000, "minimum_confidence_milli": 900}]);
    PreparedContainedTask::load_with_vision_provider(
        INSTANCE,
        &package_with(&control(4), &select_task(3), &policy),
        Arc::new(Shown),
    )
    .unwrap_or_else(|error| panic!("{fact_key}: refused: {error}"))
    .turns()
}

// A package that reads no number makes one turn a run, a constant press count and a constant cap
// being part of it. A loop's rounds, and the designated effects whose cap a fact gives, make the turns
// one after another by their operations. A press count a fact gives, the dialog's maximum, a select
// whose policy reads a value of the dispatch, and an external step's argument of a variable set them
// on one page, inside a loop too. Whether another value than the two that tell a run its turns may
// give the number is told apart: a variable's or a stored number's does, a name does not.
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
        turns("a loop", &click_task(3, ROUND_MS, MARK)),
        one_by_one(&["buy", "ok"], false)
    );
    assert_eq!(
        turns("a select loop", &select_task(3)),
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

    let names = json!({"type": "enum_string", "allowed": ["stage_a", "stage_b"]});
    for (fact_key, value_type, told_elsewhere) in [
        (RUN_CAP_READ, json!({"type": "integer"}), false),
        (GAP, json!({"type": "integer"}), true),
        (TIMES, json!({"type": "integer"}), true),
        (STAGE, names, false),
    ] {
        assert_eq!(
            choosing_by(fact_key, value_type),
            on_one_page(told_elsewhere),
            "{fact_key}"
        );
    }

    let designated = |effects: Value| {
        let mut declared = task(
            "done",
            vec![tap("collect", "home", "home"), tap("leave", "home", "done")],
            None,
        );
        declared["scheduling_outcome"] = json!({
            "designated_effects": effects,
            "mappings": [{"outcome_key": "collected", "effect": "designated_effect_completed",
                          "terminal_pages": ["done"]}]
        });
        read(&declared)
    };
    assert_eq!(
        designated(json!([{"operation_id": "collect", "max_repeats": 5}])),
        one_run()
    );
    for (fact_key, told_elsewhere) in [(RUN_CAP_READ, false), (TIMES, true)] {
        assert_eq!(
            designated(json!([
                {"operation_id": "collect", "max_repeats": {"fact_key": fact_key}},
                {"operation_id": "leave"}
            ])),
            one_by_one(&["collect"], told_elsewhere),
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
    assert_eq!(external("fast"), one_run());
    assert_eq!(external("{var:times}"), on_one_page(true));
    assert_eq!(external("{var:stage}"), on_one_page(false));
}
