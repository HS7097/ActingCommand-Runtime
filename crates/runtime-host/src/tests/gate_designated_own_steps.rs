// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.193 (`contracts/resource-declarations.md`, "Whose effects count"): a run's designated
//! effect is completed by the steps of the package that declares it alone. A step of a layer (a
//! prerequisite, return-home or interrupt package here) whose operation has the same name completes
//! nothing of it: it is no second completion, it stands for none, it takes nothing of a member's
//! cap, and the run books nothing for it.
//!
//! The fixtures of `gate_373_nav3a` (a synthetic `neutral` game whose fake device's first pixel is
//! the screen: red `away`, blue `menu`, white `done`; `fin` is a layer's own page on the `done`
//! screen; each input moves the screen to the next one the test scripts) and, for the interrupt
//! layer, of `gate_373_nav6` (its shared interrupt page `notice` and the handler that closes it).
//! In every package here the step in question has one name. Nothing sleeps.

use super::gate_373_nav3a::{
    ALIAS, AWAY, DONE, LEAD, MAIN, MENU, Pack, RETURN_HOME, Run, StandardRoot, route, screens,
    start,
};
use super::gate_373_nav6 as nav6;
use super::gate_411_a23::run_written;
use super::gate_522_book_b2::{
    KEY_A, event_text, in_force, policy_reading, stored_book, warnings_of, write_rows,
};
use super::*;
use actingcommand_contract::{DesignatedEffectTally, ResourceBookEndReason, ResourceBookState};
use serde_json::{Value, json};

/// The one name of the step in question: the own package's designated effect and the layer's step.
const STEP: &str = "open";
/// The own package's outcome keys on `done`: its designated effect completed, or not.
const OPENED: &str = "opened";
const ALREADY_OPEN: &str = "already_open";
const DUPLICATE: &str = "contained_task_outcome_designated_effect_duplicate";

// Reads the JSON file at `path`, changes it and writes it back.
fn edit(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut value: Value =
        serde_json::from_slice(&fs::read(path).expect("package file")).expect("package JSON");
    change(&mut value);
    fs::write(
        path,
        serde_json::to_vec_pretty(&value).expect("package JSON"),
    )
    .expect("write package file");
}

// The two mappings of `page`: `done` with a designated effect completed, `not_done` without one.
fn mappings(done: &str, not_done: &str, page: &str) -> Value {
    json!([
        {"outcome_key": done, "effect": "designated_effect_completed", "terminal_pages": [page]},
        {"outcome_key": not_done, "effect": "no_designated_effect", "terminal_pages": [page]}
    ])
}

// The own package at `<temp>/main`: a page graph entered on `menu` or `done`, its one step `open`
// from `menu` to `done` its designated operation, declaring `prerequisite`; `change` changes its
// task further.
fn own_package(
    temp: &TempDir,
    prerequisite: Option<&str>,
    change: impl FnOnce(&mut Value),
) -> PathBuf {
    let directory = temp.path().join("main");
    Pack {
        package_id: MAIN,
        mode: "navigable_route",
        prerequisite,
        entry: json!(["menu", "done"]),
        target: "done",
        operations: &[(STEP, "menu", "done")],
    }
    .write(&directory);
    edit(
        &directory.join("resources/operations/task/task.json"),
        |task| {
            task["scheduling_outcome"] = json!({
                "designated_operation": STEP,
                "mappings": mappings(OPENED, ALREADY_OPEN, "done")
            });
            change(task);
        },
    );
    directory
}

// A game root whose package `layer`, the return-home package when it is that one, takes `away` to
// `to` by one step `open`.
fn root_with(temp: &TempDir, layer: &str, to: &str) -> PathBuf {
    let mut root = StandardRoot::new(temp.path());
    route(layer, "away", to, &[(STEP, "away", to)], None).write(&root.list(layer));
    if layer == RETURN_HOME {
        root.return_home(layer);
    }
    root.write_bundle();
    root.root
}

// One direct run of the package at `package` on a fresh host over the game root `root`.
fn run_own(temp: &TempDir, state: &Arc<FakeState>, root: PathBuf, package: &Path) -> Run {
    let host = start(temp, state, Some(root));
    let run = run_written(&host, package);
    host.close().expect("close runtime host");
    run
}

// Every completed effect of the run, each layer's too, in ledger order: its step and operation.
fn completed(facts: &[&TaskSemanticFact]) -> Vec<(u32, String)> {
    facts
        .iter()
        .filter_map(|fact| match fact {
            TaskSemanticFact::EffectCompleted {
                step_index,
                operation_label,
                ..
            } => Some((*step_index, operation_label.clone())),
            _ => None,
        })
        .collect()
}

fn effects(expected: &[(u32, &str)]) -> Vec<(u32, String)> {
    expected
        .iter()
        .map(|(step_index, operation)| (*step_index, (*operation).to_owned()))
        .collect()
}

// What the run's terminal records: its scheduling disposition and its failure's code.
fn terminal_end(facts: &[&TaskSemanticFact]) -> (Option<SchedulingDisposition>, Option<String>) {
    facts
        .iter()
        .find_map(|fact| match fact {
            TaskSemanticFact::TerminalCommitted {
                scheduling_disposition,
                outcome,
                ..
            } => Some((
                scheduling_disposition.clone(),
                outcome
                    .as_ref()
                    .map(|outcome| outcome.code().as_str().to_owned()),
            )),
            _ => None,
        })
        .expect("the run's terminal")
}

// The run succeeded on `outcome_key` with the evidence `effect`.
fn assert_ended_on(
    facts: &[&TaskSemanticFact],
    outcome_key: &str,
    effect: SchedulingEffectEvidence,
    case: &str,
) {
    let expected = SchedulingDisposition::new(outcome_key, effect).expect("a disposition");
    assert_eq!(terminal_end(facts), (Some(expected), None), "{case}");
}

// The evidence of a set whose one member `operation` completed `count` times of at most `cap`.
fn tally(operation: &str, count: u32, cap: u32) -> SchedulingEffectEvidence {
    SchedulingEffectEvidence::DesignatedEffects {
        effects: vec![DesignatedEffectTally::new(operation.to_owned(), count, cap).expect("tally")],
    }
}

// The layer's step `open` completes, then the own package's `open`: the run succeeds, its
// designated effect completed once, by its own step 1. For a declared prerequisite package and for
// the game's return-home package. (Before, both were counted: the run failed as a duplicate.)
#[test]
fn own_effects_1_a_layers_step_of_the_same_name_is_no_second_completion() {
    for layer in [LEAD, RETURN_HOME] {
        let state = Arc::new(FakeState::default());
        screens(&state, vec![AWAY, MENU, DONE]);
        let temp = TempDir::new().expect("tempdir");
        let root = root_with(&temp, layer, "menu");
        let package = own_package(&temp, (layer == LEAD).then_some(LEAD), |_| {});

        let run = run_own(&temp, &state, root, &package);

        assert!(run.succeeded(), "{layer}: {:?}", run.receipt);
        let facts = run.facts();
        assert_eq!(
            completed(&facts),
            effects(&[(0, STEP), (1, STEP)]),
            "{layer}"
        );
        assert_ended_on(
            &facts,
            OPENED,
            SchedulingEffectEvidence::DesignatedEffectCompleted {
                step_index: 1,
                operation_label: STEP.to_owned(),
            },
            layer,
        );
    }
}

// The other way round: the prerequisite's `open` completes and leads to the screen the own package
// ends on, so the own package dispatches nothing. Its designated effect did not complete: the run
// ends on the key without one. (Before, the prerequisite's step stood for it: the run was recorded
// as having done what it never did.)
#[test]
fn own_effects_2_a_layers_step_never_stands_for_the_one_the_package_did_not_make() {
    let state = Arc::new(FakeState::default());
    screens(&state, vec![AWAY, DONE]);
    let temp = TempDir::new().expect("tempdir");
    let root = root_with(&temp, LEAD, "fin");
    let package = own_package(&temp, Some(LEAD), |_| {});

    let run = run_own(&temp, &state, root, &package);

    assert!(run.succeeded(), "{:?}", run.receipt);
    let facts = run.facts();
    assert_eq!(completed(&facts), effects(&[(0, STEP)]));
    assert_ended_on(
        &facts,
        ALREADY_OPEN,
        SchedulingEffectEvidence::NoDesignatedEffect,
        "no own step",
    );
}

// The own package's `open` is made twice (its first press changed nothing, so it is made again):
// the run fails as a duplicate, as before, whatever its prerequisite did.
#[test]
fn own_effects_3_the_packages_own_second_completion_is_still_a_duplicate() {
    let state = Arc::new(FakeState::default());
    screens(&state, vec![AWAY, MENU, MENU, DONE]);
    let temp = TempDir::new().expect("tempdir");
    let root = root_with(&temp, LEAD, "menu");
    let package = own_package(&temp, Some(LEAD), |task| {
        let step = &mut task["operations"][0];
        step["retryable"] = json!(true);
        step["max_attempts"] = json!(2);
        step["retry_interval_ms"] = json!(1);
    });

    let run = run_own(&temp, &state, root, &package);

    let facts = run.facts();
    assert_eq!(
        completed(&facts),
        effects(&[(0, STEP), (1, STEP), (1, STEP)])
    );
    assert_eq!(terminal_end(&facts), (None, Some(DUPLICATE.to_owned())));
}

// A designated effect set whose member `open` may complete twice. After the prerequisite's `open`
// the own package's completes twice and the package leaves by its next step: the count is its own
// two, within the cap. (Before, three: a duplicate.) A package that made none of its own counts 0.
// (Before, 1, and the key with the effect.)
#[test]
fn own_effects_4_a_members_count_and_cap_are_of_the_packages_own_steps() {
    for (case, to, shown, made, outcome_key, count) in [
        (
            "twice, up to its cap",
            "menu",
            vec![AWAY, MENU, MENU, MENU, DONE],
            effects(&[(0, STEP), (1, STEP), (2, STEP), (3, "leave")]),
            OPENED,
            2,
        ),
        (
            "none of its own",
            "fin",
            vec![AWAY, DONE],
            effects(&[(0, STEP)]),
            ALREADY_OPEN,
            0,
        ),
    ] {
        let state = Arc::new(FakeState::default());
        screens(&state, shown);
        let temp = TempDir::new().expect("tempdir");
        let root = root_with(&temp, LEAD, to);
        let package = own_package(&temp, Some(LEAD), |task| {
            task["scheduling_outcome"] = json!({
                "designated_effects": [{"operation_id": STEP, "max_repeats": 2}],
                "mappings": mappings(OPENED, ALREADY_OPEN, "done")
            });
            let mut leave = task["operations"][0].clone();
            leave["id"] = json!("leave");
            task["operations"][0]["to"] = json!(["menu", "done"]);
            task["operations"]
                .as_array_mut()
                .expect("the operations")
                .push(leave);
        });
        edit(&package.join("control.json"), |control| {
            control["max_steps"] = json!(4);
        });

        let run = run_own(&temp, &state, root, &package);

        assert!(run.succeeded(), "{case}: {:?}", run.receipt);
        let facts = run.facts();
        assert_eq!(completed(&facts), made, "{case}");
        assert_ended_on(&facts, outcome_key, tally(STEP, count, 2), case);
    }
}

// One direct run, `notice` once in the middle of its first step, of the package around `task` with
// its `pages`; the handler's one step `close` leads to `target`, and the screen after each input is
// the next of `shown`.
fn run_interrupted(
    task: Value,
    pages: &[(&str, &[&str])],
    target: (&str, &'static [&'static str]),
    shown: Vec<Vec<(usize, [u8; 3])>>,
) -> nav6::Run {
    let state = Arc::new(FakeState::default());
    nav6::script(&state, move |_, inputs| {
        shown[inputs.min(shown.len() - 1)].clone()
    });
    let temp = TempDir::new().expect("tempdir");
    let mut root = nav6::GameRoot::new(temp.path());
    root.features()
        .pack(
            nav6::CLOSE_NOTICE,
            "navigable_route",
            nav6::handler_task("notice", "first_white", target),
        )
        .bundle()
        .pages()
        .interrupts(json!([nav6::interrupt(
            "notice",
            nav6::CLOSE_NOTICE,
            json!("resume"),
            1
        )]));
    let host = nav6::start(&temp, &state, Some(&root));
    let run = nav6::run(&host, &temp, "run", &nav6::run_package(task, pages));
    host.close().expect("close runtime host");
    run
}

// A page graph from `away` to `home` with `outcome` and `operations`.
fn interrupted_task(outcome: &Value, operations: &[Value]) -> Value {
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": 16, "height": 9},
        "entry_page": "away",
        "target_page": "home",
        "scheduling_outcome": outcome,
        "operations": operations
    })
}

// An interrupt layer runs inside the own package's first step, between that step's effect and the
// package's later ones, and its handler's step has the name of the designated effect, `close`. The
// own package's `close` completes twice, its cap, as steps 0 and 2: the handler's step 1 between
// them counts for neither the tally nor the cap. A package whose own `close`, on a page the run
// never shows, is not made ends on the key without its effect. (Before, both failed: the first as
// a duplicate, the second for an effect outside the package's steps.)
#[test]
fn own_effects_5_an_interrupt_layers_step_between_the_packages_own_counts_for_none() {
    const CLOSED: &str = "closed";
    const NOT_CLOSED: &str = "not_closed";
    // One pixel of two colours: a page no frame shows.
    const NEVER_SHOWN: &[&str] = &["pixel/first_red", "pixel/first_blue"];
    let away = || nav6::frame(nav6::RED, None);
    let notice = || nav6::frame(nav6::RED, Some(nav6::Overlay::Notice));
    let home = || nav6::frame(MENU, None);

    let mut close = nav6::operation("close", "away", "home");
    close["to"] = json!(["away", "home"]);
    let run = run_interrupted(
        interrupted_task(
            &json!({
                "designated_effects": [{"operation_id": "close", "max_repeats": 2}],
                "mappings": mappings(CLOSED, NOT_CLOSED, "home")
            }),
            &[close, nav6::operation("leave", "away", "home")],
        ),
        &[("away", nav6::AWAY), ("home", nav6::HOME)],
        nav6::TO_AWAY,
        vec![away(), notice(), away(), away(), home()],
    );
    assert!(run.succeeded(), "{:?}", run.receipt);
    let facts = run.facts();
    assert_eq!(
        completed(&facts),
        effects(&[(0, "close"), (1, "close"), (2, "close"), (3, "leave")])
    );
    assert_eq!(run.handler_layers().1, ["neutral/away"]);
    assert_ended_on(&facts, CLOSED, tally("close", 2, 2), "between its own");

    let run = run_interrupted(
        interrupted_task(
            &json!({
                "designated_operation": "close",
                "mappings": mappings(CLOSED, NOT_CLOSED, "home")
            }),
            &[
                nav6::operation("go", "away", "home"),
                nav6::operation("close", "side", "home"),
            ],
        ),
        &[
            ("away", nav6::AWAY),
            ("home", nav6::HOME),
            ("side", NEVER_SHOWN),
        ],
        ("home", &["first_blue", "second_green"]),
        vec![away(), notice(), home()],
    );
    assert!(run.succeeded(), "{:?}", run.receipt);
    let facts = run.facts();
    assert_eq!(completed(&facts), effects(&[(0, "go"), (1, "close")]));
    assert_ended_on(
        &facts,
        NOT_CLOSED,
        SchedulingEffectEvidence::NoDesignatedEffect,
        "none of its own",
    );
}

// The resource book: the own package books a loss of 30 per confirmation of `open`, on the outcome
// with its designated effect. With a row in force (one run, 30 lost), a run whose own `open` was
// made after the prerequisite's books one run and one loss; a run whose prerequisite alone made an
// `open` books nothing, its row stopped with its sums as they were. (Before, the first failed and
// stopped the row; the second counted as a run that spent.)
#[test]
fn own_effects_6_a_layers_step_books_no_run_of_the_package() {
    for (case, to, shown, own_step) in [
        ("its own step", "menu", vec![AWAY, MENU, DONE], true),
        ("the layer's alone", "fin", vec![AWAY, DONE], false),
    ] {
        let state = Arc::new(FakeState::default());
        screens(&state, shown);
        let temp = TempDir::new().expect("tempdir");
        let root = root_with(&temp, LEAD, to);
        let package = own_package(&temp, Some(LEAD), |task| {
            task["resource_bookings"] = json!([
                {"id": "spent", "fact_key": KEY_A, "direction": "consume", "amount": 30,
                 "per": {"operation_id": STEP}, "on_outcomes": [OPENED], "max_runs": 8}
            ]);
        });
        let host = start(&temp, &state, Some(root));
        let at = unix_ms_now().expect("the clock") - 1_000;
        let reading = host
            .publish_fact(FactRecord {
                scope: FactScope::Instance {
                    instance_id: ALIAS.to_owned(),
                },
                ..policy_reading(KEY_A, 100, at)
            })
            .expect("the reading of the key");
        let live = in_force(
            &event_text(&reading),
            100,
            at,
            0,
            30,
            1,
            ("run-1", "run-1"),
            at,
        );
        write_rows(&host, ALIAS, "run-1", &[(KEY_A, live)]);

        let run = run_written(&host, &package);

        assert!(run.succeeded(), "{case}: {:?}", run.receipt);
        let row = stored_book(&host, ALIAS)
            .row(KEY_A)
            .cloned()
            .expect("the row of the key");
        let stopped_for = row.end.as_ref().map(|end| end.reason);
        if own_step {
            assert_eq!(row.state, ResourceBookState::InForce, "{case}: {row:?}");
            assert_eq!((row.losses, row.runs), (60, 2), "{case}");
        } else {
            assert_eq!(row.state, ResourceBookState::Ended, "{case}: {row:?}");
            assert_eq!(
                stopped_for,
                Some(ResourceBookEndReason::RunUnbooked),
                "{case}"
            );
            assert_eq!((row.losses, row.runs), (30, 1), "{case}");
        }
        assert!(
            warnings_of(&host, "resource_book_unwritten").is_empty(),
            "{case}"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close runtime host");
    }
}
