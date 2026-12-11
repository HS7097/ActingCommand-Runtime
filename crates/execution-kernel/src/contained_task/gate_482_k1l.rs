// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 K1-L and 6b (0.12.112; contracts/resource-readings.md, "List readings", "A list of
// the wanted keys only", "How many were passed over" and "A list that must be read whole"): a
// `read_list` that passes over may name an integer key its count of positions passed over is
// written under (`passed_over_fact_key`), its note names where each position it passed over stands
// (numbers only), and a reading may declare `on_unresolved: fail`, which makes a list that gives no
// reading fail its run at the step. A reading without the two members reads and notes as before;
// READ-LOUD: its list that gives no reading fails its run as with `fail`, unless it declares
// `on_unresolved: warn`.
//
// The package, the screens and the scripted OCR provider are LIST-A's (`gate_503_list_a`): the
// path `open`, `read_members` (operation 1) and `close` of a step plan, the wanted keys `member-a`
// to `member-c` read from `alpha` to `charlie`, `zulu` and `yankee` far from every alias, `alpzz`
// near `alpha`. The host's halves (the count published beside the list, a list too large to write)
// are `actingcommand-runtime-host`'s `gate_482_k1l`. Every name is made up.

use super::gate_503_list_a::{
    ALPHA, CardNames, LIST_KEY, MEMBERS, NEAR_ALPHA, RunResult, SURE, Screen, ZULU, card, list_at,
    lists, mixed, offline, package, path_task, row, run_path, unread,
};
use super::*;
use actingcommand_contract::ResourceDeclarationReason;
use serde_json::{Value, json};

/// The key the count of positions passed over is written under.
const COUNT_KEY: &str = "inventory.example_kind_a_passed_over";
/// The operation member the refusals name.
const COUNT_POINTER: &str = "/operations/1/read_list/passed_over_fact_key";
const ON_UNRESOLVED_POINTER: &str = "/operations/1/read_list/on_unresolved";

// The path whose reading declares `others` (when given) and the members `members` adds.
fn task_with(others: Option<Value>, members: &[(&str, Value)]) -> Value {
    let mut task = path_task(others);
    for (name, value) in members {
        task["operations"][1]["read_list"][*name] = value.clone();
    }
    task
}

// `task` as contained task admission prepares it, or its refusal.
fn load(task: &Value) -> Result<PreparedContainedTask, ContainedTaskError> {
    PreparedContainedTask::load_with_vision_provider(
        "neutral.instance",
        &package(task),
        Arc::new(CardNames),
    )
}

// `task`, admitted.
fn admitted(case: &str, task: &Value) -> PreparedContainedTask {
    load(task).unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

// The pointer and the reason of the declaration gate's refusal of `task`.
fn refused(case: &str, task: &Value) -> (String, ResourceDeclarationReason) {
    let error = match load(task) {
        Ok(_) => panic!("{case}: admitted"),
        Err(error) => error,
    };
    assert_eq!(
        error.code().as_str(),
        SharedCode::ResourceDeclarationInvalid.as_str(),
        "{case}: {error}"
    );
    let issue = error
        .declaration_issue()
        .unwrap_or_else(|| panic!("{case}: the declaration issue"));
    (issue.field_path.clone(), issue.reason)
}

// The run's failure.
fn failed(case: &str, result: RunResult) -> ContainedTaskError {
    match result {
        Err(ContainedTaskRunError::Task(error)) => error,
        Ok(outcome) => panic!("{case}: the run ended {:?}", outcome.outcome),
        Err(other) => panic!("{case}: another failure: {other:?}"),
    }
}

// The run's normal end.
fn ended(case: &str, result: RunResult) -> ContainedTaskOutcome {
    result.unwrap_or_else(|error| panic!("{case}: the run ends normally: {error:?}"))
}

// One screen of the list, both its marks shown: `alpha`, a card read near `alpha` (`alpzz`, unread)
// and `zulu`.
fn one_unread() -> Screen {
    list_at(
        0,
        true,
        &[
            card(0, ALPHA, SURE),
            card(1, NEAR_ALPHA, SURE),
            card(2, ZULU, SURE),
        ],
    )
}

// Test 1 (K1-L, admission): the count's key is admitted beside `others: pass_over`, and a `null`
// as an absent member; the declaration gate, which admission runs first, refuses it at its pointer
// as `InvalidValue` under `inventory.list.`, beside no `others`, and outside the key rule of a
// mark's (`resource.` or `inventory.`), and as `InvalidType` when it is no text. That a key the task
// writes twice is refused is the declaration gate's own test
// (`declarations::tests::k1l_the_gate_refuses_a_count_key_the_task_writes_twice`).
#[test]
fn k1l_the_count_key_stands_beside_pass_over_outside_the_list_prefix() {
    let pass_over = || Some(json!("pass_over"));
    admitted(
        "the key",
        &task_with(pass_over(), &[("passed_over_fact_key", json!(COUNT_KEY))]),
    );
    admitted(
        "a null key",
        &task_with(pass_over(), &[("passed_over_fact_key", Value::Null)]),
    );
    for (case, task, reason) in [
        (
            "under the list prefix",
            task_with(
                pass_over(),
                &[(
                    "passed_over_fact_key",
                    json!("inventory.list.example_kind_a_passed_over"),
                )],
            ),
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "without others",
            task_with(None, &[("passed_over_fact_key", json!(COUNT_KEY))]),
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "outside a mark's key rule",
            task_with(
                pass_over(),
                &[("passed_over_fact_key", json!("session.example_passed_over"))],
            ),
            ResourceDeclarationReason::InvalidValue,
        ),
        (
            "a number",
            task_with(pass_over(), &[("passed_over_fact_key", json!(7))]),
            ResourceDeclarationReason::InvalidType,
        ),
    ] {
        assert_eq!(
            refused(case, &task),
            (COUNT_POINTER.to_owned(), reason),
            "{case}"
        );
    }
}

// Test 2 (6b, admission): `on_unresolved` takes the word `fail` and (READ-LOUD, `package` 46, its
// test T5) the word `warn`, beside `others` or not, and a `null` as an absent member; another word
// is `InvalidValue` and a number `InvalidType`, at its pointer. Renamed by READ-LOUD: it took
// `fail` only, and `warn` was its other word refused.
#[test]
fn k1l_on_unresolved_takes_fail_or_warn() {
    for others in [None, Some(json!("pass_over"))] {
        for word in ["fail", "warn"] {
            admitted(
                word,
                &task_with(others.clone(), &[("on_unresolved", json!(word))]),
            );
        }
        admitted(
            "null",
            &task_with(others.clone(), &[("on_unresolved", Value::Null)]),
        );
    }
    for (value, reason) in [
        (json!("skip"), ResourceDeclarationReason::InvalidValue),
        (json!("Warn"), ResourceDeclarationReason::InvalidValue),
        (json!(7), ResourceDeclarationReason::InvalidType),
    ] {
        assert_eq!(
            refused(
                &value.to_string(),
                &task_with(None, &[("on_unresolved", value.clone())])
            ),
            (ON_UNRESOLVED_POINTER.to_owned(), reason),
            "{value}"
        );
    }
}

// Test 3 (K1-L): a run over the mixed screen (`alpha`, `zulu`, `charlie`, `yankee`) whose reading
// declares the count's key records its list whole with the key and the two positions it passed
// over, each by the viewport that first read it and its index (`zulu` 1 and `yankee` 3, both on
// viewport 0); its note says the count 2 and names those two places, and no card's text; the dry
// run over the same screen answers the same declaration. A reading that passes over without the key
// names the same places with no key; one without `others` names none and has no note (READ-LOUD:
// its list, unread, then fails its run at the step).
#[test]
fn k1l_the_run_records_the_count_key_and_where_each_passed_over_position_stands() {
    let places = vec![
        ListPassedOverPosition {
            viewport_index: 0,
            position_index: 1,
        },
        ListPassedOverPosition {
            viewport_index: 0,
            position_index: 3,
        },
    ];
    let named = json!([{"viewport_index": 0, "position_index": 1},
                       {"viewport_index": 0, "position_index": 3}]);
    for (case, key) in [("with the key", Some(COUNT_KEY)), ("without the key", None)] {
        let members = key.map_or_else(Vec::new, |key| vec![("passed_over_fact_key", json!(key))]);
        let task = admitted(case, &task_with(Some(json!("pass_over")), &members));
        let (result, device) = run_path(&task, &[mixed()]);
        assert_eq!(ended(case, result).outcome, TaskOutcome::Success, "{case}");
        let recorded = lists(&device);
        let [list] = recorded.as_slice() else {
            panic!("{case}: one list: {recorded:?}");
        };
        assert_eq!(
            list.list,
            Ok(ListReadingRows {
                rows: vec![row(MEMBERS[0]), row(MEMBERS[2])],
                confidence_milli: 990,
            }),
            "{case}"
        );
        let declaration = &list.declaration;
        assert_eq!(declaration.passed_over, Some(2), "{case}");
        assert_eq!(declaration.passed_over_positions, places, "{case}");
        assert_eq!(
            declaration.passed_over_fact_key.as_deref(),
            key,
            "{case}: the key"
        );
        let note = declaration
            .passed_over_outcome()
            .unwrap_or_else(|| panic!("{case}: the note"));
        assert_eq!(note.value("count"), Some(&json!(2)), "{case}");
        assert_eq!(note.value("passed_over_positions"), Some(&named), "{case}");
        assert_eq!(note.value("fact_key"), Some(&json!(LIST_KEY)), "{case}");
        for name in ["zulu", "yankee"] {
            assert!(
                !format!("{note:?}").contains(name),
                "{case}: the note names no card: {note:?}"
            );
        }
        assert_eq!(
            &offline(&task, &[mixed()]).declaration,
            declaration,
            "{case}: the dry run's declaration"
        );
    }

    let every_card = admitted("without others", &task_with(None, &[]));
    let (result, device) = run_path(&every_card, &[mixed()]);
    // READ-LOUD: a list that gives no reading fails its run unless it declares `warn`.
    assert_eq!(
        failed("without others", result).code().as_str(),
        ExecutionKernelCode::ContainedTaskListReadingUnresolved.as_str()
    );
    let recorded = lists(&device);
    let [list] = recorded.as_slice() else {
        panic!("without others: one list: {recorded:?}");
    };
    assert_eq!(list.list, unread(2));
    assert!(list.declaration.passed_over_positions.is_empty());
    assert_eq!(list.declaration.passed_over_fact_key, None);
    assert!(list.declaration.passed_over_outcome().is_none());
}

// Test 4 (6b): a reading that declares `on_unresolved: fail` over a screen with one card it cannot
// read (`alpzz`, near `alpha`) records its miss, as every reading does (the host writes its
// warning), and the run then fails at the step with `contained_task_list_reading_unresolved`: the
// operation, the list's key, `list_position_unread`, the count 1 and the stage `read_list`; `close`
// never taps, so the run's one input is `open`'s. Over the mixed screen, read whole, the same
// package ends as it would without the member, tapping `close`. READ-LOUD: without the member the
// screen with the unread card fails the run the same way, with the same values, after the same
// miss (the default), where it ended the run normally before.
#[test]
fn k1l_6b_a_list_that_must_be_read_whole_fails_its_run_and_one_read_whole_does_not() {
    let task = admitted(
        "fail",
        &task_with(
            Some(json!("pass_over")),
            &[("on_unresolved", json!("fail"))],
        ),
    );
    let (result, device) = run_path(&task, &[one_unread()]);
    let error = failed("fail, unread", result);
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::ContainedTaskListReadingUnresolved.as_str()
    );
    let outcome = error.outcome();
    assert_eq!(outcome.value("reading_id"), Some(&json!("read_members")));
    assert_eq!(outcome.value("fact_key"), Some(&json!(LIST_KEY)));
    assert_eq!(
        outcome.value("reading_problem"),
        Some(&json!("list_position_unread"))
    );
    assert_eq!(outcome.value("count"), Some(&json!(1)));
    assert_eq!(outcome.value("stage"), Some(&json!("read_list")));
    let recorded = lists(&device);
    let [list] = recorded.as_slice() else {
        panic!("fail, unread: one list: {recorded:?}");
    };
    assert_eq!(list.list, unread(1));
    assert_eq!(device.inputs().len(), 1, "only open's tap");

    let (result, device) = run_path(&task, &[mixed()]);
    assert_eq!(ended("fail, whole", result).outcome, TaskOutcome::Success);
    assert_eq!(device.inputs().len(), 2, "open's tap and close's");

    let by_default = admitted("without", &task_with(Some(json!("pass_over")), &[]));
    // READ-LOUD: no `on_unresolved` is `fail`.
    let (result, device) = run_path(&by_default, &[one_unread()]);
    let default_error = failed("without, unread", result);
    assert_eq!(default_error.code().as_str(), error.code().as_str());
    assert_eq!(default_error.outcome().values(), outcome.values());
    let recorded = lists(&device);
    let [list] = recorded.as_slice() else {
        panic!("without: one list: {recorded:?}");
    };
    assert_eq!(list.list, unread(1));
    assert_eq!(device.inputs().len(), 1, "without: only open's tap");
}

// READ-LOUD test T4, a `read_list` step (`contracts/resource-readings.md`, "A list that must be
// read whole"): a reading that declares `on_unresolved: warn` over the screen with the card it
// cannot read (`alpzz`) records its miss, `list_position_unread` with the count 1, as every reading
// does (the host writes its warning and publishes nothing), and its run then goes on and ends
// normally, `close` tapping after `open`, as every reading ended before READ-LOUD. Over the mixed
// screen, read whole, it records the wanted keys' list and ends the same way.
#[test]
fn read_loud_t4_a_reading_that_warns_ends_its_run_after_its_miss_as_before() {
    let task = admitted(
        "warn",
        &task_with(
            Some(json!("pass_over")),
            &[("on_unresolved", json!("warn"))],
        ),
    );
    let (result, device) = run_path(&task, &[one_unread()]);
    assert_eq!(ended("warn, unread", result).outcome, TaskOutcome::Success);
    let recorded = lists(&device);
    let [list] = recorded.as_slice() else {
        panic!("warn, unread: one list: {recorded:?}");
    };
    assert_eq!(list.list, unread(1));
    assert_eq!(device.inputs().len(), 2, "warn: open's tap and close's");

    let (result, device) = run_path(&task, &[mixed()]);
    assert_eq!(ended("warn, whole", result).outcome, TaskOutcome::Success);
    let recorded = lists(&device);
    let [list] = recorded.as_slice() else {
        panic!("warn, whole: one list: {recorded:?}");
    };
    assert_eq!(
        list.list,
        Ok(ListReadingRows {
            rows: vec![row(MEMBERS[0]), row(MEMBERS[2])],
            confidence_milli: 990,
        })
    );
    assert_eq!(
        device.inputs().len(),
        2,
        "warn, whole: open's tap and close's"
    );
}
