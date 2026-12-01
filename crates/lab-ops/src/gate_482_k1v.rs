// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #482 K1-V (`contracts/resource-readings.md`, "What the Lab shows of a pass-over";
//! `contracts/standard-pack-trial.md`, "The end"): what a run's steps passed over, read from its
//! task diagnostic stream by the read of 6a, in the answers of `run show` (`run_show::answer_with`)
//! and of `standard-pack trial` (its members, by the same `unresolved_readings::insert`). On
//! made-up streams of the framing the Runtime writes (the fixtures of `gate_482_6a`); no Runtime,
//! no clock, no file.
//!
//! - `k1v_a_lists_passed_over_positions_are_listed`: a `read_list` step's note that passed over two
//!   positions: both answers list it as `passed_over`, its step, `step_kind` `list` and the note's
//!   values, positions included; nothing else changes.
//! - `k1v_a_select_steps_passed_over_cells_are_listed`: a single-frame select step's note naming a
//!   slot and a scan's naming positions: both listed, `step_kind` `select`, slots and positions with
//!   their `selection_blocking` as the rows hold them.
//! - `k1v_both_kinds_are_listed_in_the_streams_order`: list notes and select notes interleaved, one
//!   written outside a step: all listed in the stream's order, each with its own kind.
//! - `k1v_notes_that_passed_over_nothing_leave_the_answers_as_before`: notes of both kinds whose
//!   count is 0: nothing listed, both answers byte for byte as before.
//! - `k1v_passed_over_stands_beside_unresolved_readings`: a list that passed over a position and
//!   then missed, and a select step's note: `unresolved_readings` and `passed_over` side by side,
//!   neither holding the other's row.
//! - `k1v_a_line_naming_a_pass_over_that_does_not_read_is_named`: a note whose line is no JSON
//!   record: the notes read are listed, `passed_over_unread` names `foreign_data_error`, and the
//!   members of the misses stay absent.

use crate::gate_482_6a::{
    UNRESOLVED, ended_run, error_row, framed, record, step_started, target_row, terminal_row,
    trial_members, trial_with,
};
use crate::run_show;
use crate::unresolved_readings::{
    self, MEMBER, PASSED_OVER_MEMBER, PASSED_OVER_UNREAD_MEMBER, Readings, UNREAD_MEMBER,
};
use serde_json::{Value, json};

const LIST_NOTE: &str = "contained_task_resource_reading_passed_over";
const SELECT_NOTE: &str = "selection_passed_over";

/// A `read_list` step's note of what it passed over, written in the step of `action` as the host
/// writes it: a post-admission recognition error row without a target.
fn list_note(index: u64, action: Option<&str>, values: Value) -> Value {
    error_row(index, action, None, LIST_NOTE, "info", values)
}

/// A select step's note of what it passed over, written in the step of `action` as the host writes
/// it: a recognition error row of the phase `select` without a target.
fn select_note(index: u64, action: Option<&str>, values: Value) -> Value {
    record(
        index,
        action,
        "error",
        json!({
            "phase": "select",
            "target_id": null,
            "error": {"outcome": {"code": SELECT_NOTE, "category": "info", "values": values}}
        }),
    )
}

/// `run show`'s answer and the trial's members of `readings` are each the one they were before
/// with exactly the members of `added` beside it.
fn assert_answers_add(readings: &Readings, added: &Value) {
    let added = added.as_object().expect("the members added");
    let status = ended_run();
    for (answer, before) in [
        (
            run_show::answer_with(&status, readings),
            run_show::answer(&status),
        ),
        (
            Value::Object(trial_with(readings)),
            Value::Object(trial_members()),
        ),
    ] {
        let mut expected = before;
        let members = expected.as_object_mut().expect("an object");
        for (name, value) in added {
            members.insert(name.clone(), value.clone());
        }
        assert_eq!(answer, expected, "{answer}");
    }
}

#[test]
fn k1v_a_lists_passed_over_positions_are_listed() {
    let stream = framed(&[
        step_started(1, "action_first", 0),
        target_row(2, "action_first"),
        step_started(3, "action_second", 1),
        list_note(
            4,
            Some("action_second"),
            json!({"reading_id": "roster", "fact_key": "neutral.roster", "count": 2,
                   "passed_over_positions": [{"viewport_index": 0, "position_index": 1},
                                             {"viewport_index": 1, "position_index": 3}]}),
        ),
        terminal_row(5),
    ]);
    let readings = unresolved_readings::from_stream(&stream);
    let listed = json!([
        {"step_index": 1, "step_kind": "list", "reading_id": "roster",
         "fact_key": "neutral.roster", "count": 2,
         "passed_over_positions": [{"viewport_index": 0, "position_index": 1},
                                   {"viewport_index": 1, "position_index": 3}]}
    ]);
    assert_eq!(Value::Array(readings.passed_over.clone()), listed);
    assert!(readings.rows.is_empty(), "{:?}", readings.rows);
    assert!(readings.unread.is_none(), "{:?}", readings.unread);
    assert!(
        readings.passed_over_unread.is_none(),
        "{:?}",
        readings.passed_over_unread
    );
    assert_answers_add(&readings, &json!({PASSED_OVER_MEMBER: listed}));
}

#[test]
fn k1v_a_select_steps_passed_over_cells_are_listed() {
    let stream = framed(&[
        step_started(1, "action_pick", 0),
        select_note(
            2,
            Some("action_pick"),
            json!({"pack_operation_id": "pick_card", "count": 1,
                   "passed_over_slots": [{"slot_index": 0,
                                          "selection_blocking": "unknown_instances"}]}),
        ),
        step_started(3, "action_scan", 1),
        select_note(
            4,
            Some("action_scan"),
            json!({"pack_operation_id": "scan_card", "count": 2,
                   "passed_over_positions": [
                       {"viewport_index": 0, "position_index": 2},
                       {"viewport_index": 1, "position_index": 4,
                        "selection_blocking": "outranked_possible"}]}),
        ),
        terminal_row(5),
    ]);
    let readings = unresolved_readings::from_stream(&stream);
    let listed = json!([
        {"step_index": 0, "step_kind": "select", "pack_operation_id": "pick_card", "count": 1,
         "passed_over_slots": [{"slot_index": 0, "selection_blocking": "unknown_instances"}]},
        {"step_index": 1, "step_kind": "select", "pack_operation_id": "scan_card", "count": 2,
         "passed_over_positions": [
             {"viewport_index": 0, "position_index": 2},
             {"viewport_index": 1, "position_index": 4,
              "selection_blocking": "outranked_possible"}]}
    ]);
    assert_eq!(Value::Array(readings.passed_over.clone()), listed);
    assert!(readings.rows.is_empty(), "{:?}", readings.rows);
    assert!(
        readings.passed_over_unread.is_none(),
        "{:?}",
        readings.passed_over_unread
    );
    assert_answers_add(&readings, &json!({PASSED_OVER_MEMBER: listed}));
}

#[test]
fn k1v_both_kinds_are_listed_in_the_streams_order() {
    let stream = framed(&[
        step_started(1, "action_first", 0),
        list_note(
            2,
            Some("action_first"),
            json!({"reading_id": "roster", "fact_key": "neutral.roster", "count": 1,
                   "passed_over_positions": [{"viewport_index": 0, "position_index": 0}]}),
        ),
        step_started(3, "action_second", 1),
        select_note(
            4,
            Some("action_second"),
            json!({"pack_operation_id": "pick_card", "count": 1,
                   "passed_over_slots": [{"slot_index": 2}]}),
        ),
        step_started(5, "action_third", 2),
        list_note(
            6,
            Some("action_third"),
            json!({"reading_id": "depot", "fact_key": "neutral.depot", "count": 1,
                   "passed_over_positions": [{"viewport_index": 2, "position_index": 5}]}),
        ),
        // A select note written outside a step.
        select_note(
            7,
            None,
            json!({"pack_operation_id": "pick_last", "count": 1,
                   "passed_over_slots": [{"slot_index": 1}]}),
        ),
        terminal_row(8),
    ]);
    let readings = unresolved_readings::from_stream(&stream);
    let listed = json!([
        {"step_index": 0, "step_kind": "list", "reading_id": "roster",
         "fact_key": "neutral.roster", "count": 1,
         "passed_over_positions": [{"viewport_index": 0, "position_index": 0}]},
        {"step_index": 1, "step_kind": "select", "pack_operation_id": "pick_card", "count": 1,
         "passed_over_slots": [{"slot_index": 2}]},
        {"step_index": 2, "step_kind": "list", "reading_id": "depot",
         "fact_key": "neutral.depot", "count": 1,
         "passed_over_positions": [{"viewport_index": 2, "position_index": 5}]},
        {"step_kind": "select", "pack_operation_id": "pick_last", "count": 1,
         "passed_over_slots": [{"slot_index": 1}]}
    ]);
    assert_eq!(Value::Array(readings.passed_over.clone()), listed);
    assert!(
        readings.passed_over_unread.is_none(),
        "{:?}",
        readings.passed_over_unread
    );
    assert_answers_add(&readings, &json!({PASSED_OVER_MEMBER: listed}));
}

#[test]
fn k1v_notes_that_passed_over_nothing_leave_the_answers_as_before() {
    let status = ended_run();
    let before = serde_json::to_vec(&run_show::answer(&status)).expect("the answer encodes");
    let trial_before = serde_json::to_vec(&trial_members()).expect("the members encode");
    let readings = unresolved_readings::from_stream(&framed(&[
        step_started(1, "action_first", 0),
        list_note(
            2,
            Some("action_first"),
            json!({"reading_id": "roster", "fact_key": "neutral.roster", "count": 0}),
        ),
        step_started(3, "action_second", 1),
        select_note(
            4,
            Some("action_second"),
            json!({"pack_operation_id": "pick_card", "count": 0}),
        ),
        terminal_row(5),
    ]));
    assert!(
        readings.passed_over.is_empty(),
        "{:?}",
        readings.passed_over
    );
    assert!(
        readings.passed_over_unread.is_none(),
        "{:?}",
        readings.passed_over_unread
    );
    assert_eq!(
        serde_json::to_vec(&run_show::answer_with(&status, &readings)).expect("the answer encodes"),
        before
    );
    assert_eq!(
        serde_json::to_vec(&trial_with(&readings)).expect("the members encode"),
        trial_before
    );
}

#[test]
fn k1v_passed_over_stands_beside_unresolved_readings() {
    let stream = framed(&[
        step_started(1, "action_first", 0),
        // A list that passed over a position, then missed: its note, then its warning.
        list_note(
            2,
            Some("action_first"),
            json!({"reading_id": "roster", "fact_key": "neutral.roster", "count": 1,
                   "passed_over_positions": [{"viewport_index": 1, "position_index": 2}]}),
        ),
        error_row(
            3,
            Some("action_first"),
            None,
            UNRESOLVED,
            "warning",
            json!({"reading_id": "roster", "fact_key": "neutral.roster",
                   "reading_problem": "list_position_unread", "count": 1}),
        ),
        step_started(4, "action_second", 1),
        select_note(
            5,
            Some("action_second"),
            json!({"pack_operation_id": "pick_card", "count": 1,
                   "passed_over_slots": [{"slot_index": 0}]}),
        ),
        terminal_row(6),
    ]);
    let readings = unresolved_readings::from_stream(&stream);
    let misses = json!([
        {"step_index": 0, "reading_id": "roster", "fact_key": "neutral.roster",
         "reading_problem": "list_position_unread", "count": 1}
    ]);
    let passed = json!([
        {"step_index": 0, "step_kind": "list", "reading_id": "roster",
         "fact_key": "neutral.roster", "count": 1,
         "passed_over_positions": [{"viewport_index": 1, "position_index": 2}]},
        {"step_index": 1, "step_kind": "select", "pack_operation_id": "pick_card", "count": 1,
         "passed_over_slots": [{"slot_index": 0}]}
    ]);
    assert_eq!(Value::Array(readings.rows.clone()), misses);
    assert_eq!(Value::Array(readings.passed_over.clone()), passed);
    assert!(readings.unread.is_none(), "{:?}", readings.unread);
    assert!(
        readings.passed_over_unread.is_none(),
        "{:?}",
        readings.passed_over_unread
    );
    assert_answers_add(
        &readings,
        &json!({MEMBER: misses, PASSED_OVER_MEMBER: passed}),
    );
}

#[test]
fn k1v_a_line_naming_a_pass_over_that_does_not_read_is_named() {
    let mut stream = framed(&[
        step_started(1, "action_first", 0),
        select_note(
            2,
            Some("action_first"),
            json!({"pack_operation_id": "pick_card", "count": 1,
                   "passed_over_slots": [{"slot_index": 0}]}),
        ),
    ]);
    // A line that names a select step's note and is cut short (its last two characters), before
    // the footer.
    let whole = select_note(
        3,
        Some("action_first"),
        json!({"pack_operation_id": "pick_card", "count": 1,
               "passed_over_slots": [{"slot_index": 1}]}),
    )
    .to_string();
    let footer = stream.split_off(stream.len() - "]}\n".len());
    stream.push(b',');
    stream.extend_from_slice(&whole.as_bytes()[..whole.len() - 2]);
    stream.push(b'\n');
    stream.extend_from_slice(&footer);
    let readings = unresolved_readings::from_stream(&stream);
    let listed = json!([
        {"step_index": 0, "step_kind": "select", "pack_operation_id": "pick_card", "count": 1,
         "passed_over_slots": [{"slot_index": 0}]}
    ]);
    assert_eq!(Value::Array(readings.passed_over.clone()), listed);
    let unread = readings
        .passed_over_unread
        .as_ref()
        .expect("the line not read is named");
    assert_eq!(unread.code().as_str(), "foreign_data_error", "{unread}");
    // The line names no step's start and no miss: the misses' read stands whole.
    assert!(readings.rows.is_empty(), "{:?}", readings.rows);
    assert!(readings.unread.is_none(), "{:?}", readings.unread);

    for answer in [
        run_show::answer_with(&ended_run(), &readings),
        Value::Object(trial_with(&readings)),
    ] {
        assert_eq!(answer[PASSED_OVER_MEMBER], listed, "{answer}");
        assert_eq!(
            answer[PASSED_OVER_UNREAD_MEMBER]["code"], "foreign_data_error",
            "{answer}"
        );
        assert!(answer.get(MEMBER).is_none(), "{answer}");
        assert!(answer.get(UNREAD_MEMBER).is_none(), "{answer}");
    }
}
