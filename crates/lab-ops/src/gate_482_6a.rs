// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #482 6a (`contracts/resource-readings.md`, "What the Lab shows of a miss";
//! `contracts/standard-pack-trial.md`, "The end"): the readings a run left unresolved, read from
//! its task diagnostic stream, in the answers of `run show` (`run_show::answer_with`) and of
//! `standard-pack trial` (its members, by the same `unresolved_readings::insert`). On made-up
//! streams of the framing the Runtime writes; no Runtime, no clock, no file.
//!
//! - `u6a_a_runs_misses_are_listed_in_run_show_and_the_trial`: a stream with a mark's miss in its
//!   first step, a list's miss with its count in its second, one written outside a step, beside a
//!   target row, a list's info note and the terminal: both answers list the three misses, in the
//!   stream's order, each with its step (none for the third) and the warning's values, and
//!   nothing else of the stream; the rest of each answer is as before.
//! - `u6a_a_run_read_whole_answers_as_before`: a stream with steps and rows but no miss, and a run
//!   without a stream: both answers are the ones they were, byte for byte.
//! - `u6a_a_line_naming_a_miss_that_does_not_read_is_named`: a miss whose line is no JSON record:
//!   the misses read are listed and the answer names `foreign_data_error` beside them.
//!
//! Workflow #482 K1-V: the list's info note of these streams passes over nothing (`count` 0),
//! since one that passes over something is listed as `passed_over` (`gate_482_k1v`, which shares
//! these fixtures).

use crate::run_show;
use crate::unresolved_readings::{self, MEMBER, Readings, UNREAD_MEMBER};
use actingcommand_contract::ContainedRunEvidence;
use actingcommand_runtime_client::{ContainedRunState, ContainedRunStatus, RunDispatch, RunOrigin};
use serde_json::{Map, Value, json};

pub(crate) const UNRESOLVED: &str = "contained_task_resource_reading_unresolved";

/// A stream of `records`, framed as the Runtime writes one: the header's line, one record a line
/// (each after the first led by a comma), the footer.
pub(crate) fn framed(records: &[Value]) -> Vec<u8> {
    let mut text = String::from(
        "{\"schema_version\":\"actingcommand.runtime.task-diagnostic.v2\",\"records\":[\n",
    );
    for (place, row) in records.iter().enumerate() {
        if place > 0 {
            text.push(',');
        }
        text.push_str(&row.to_string());
        text.push('\n');
    }
    text.push_str("]}\n");
    text.into_bytes()
}

/// The record at `index` of the kind `kind` with `data`, written in the step of `action`.
pub(crate) fn record(index: u64, action: Option<&str>, kind: &str, data: Value) -> Value {
    json!({
        "index": index,
        "frame_id": null,
        "step_action_id": action,
        "physical_action_id": null,
        "parent_index": null,
        "kind": kind,
        "data": data
    })
}

pub(crate) fn step_started(index: u64, action: &str, step: u64) -> Value {
    record(
        index,
        Some(action),
        "step_started",
        json!({"step_index": step, "monotonic_ms": 1000 + index}),
    )
}

/// A post-admission recognition error row whose outcome is `code` with `values`.
pub(crate) fn error_row(
    index: u64,
    action: Option<&str>,
    target: Option<&str>,
    code: &str,
    category: &str,
    values: Value,
) -> Value {
    record(
        index,
        action,
        "error",
        json!({
            "phase": "post_admission",
            "target_id": target,
            "error": {"outcome": {"code": code, "category": category, "values": values}}
        }),
    )
}

/// The rows every stream of these tests holds that are no miss: a target row of the first step,
/// and the terminal.
pub(crate) fn target_row(index: u64, action: &str) -> Value {
    record(
        index,
        Some(action),
        "target",
        json!({"id": "stock_text", "kind": "ocr", "passed": true, "template": null,
               "color": null, "source": {"role": "Required", "group_index": null, "index": 0}}),
    )
}

pub(crate) fn terminal_row(index: u64) -> Value {
    record(
        index,
        None,
        "terminal",
        json!({"task_result": "success", "executed_steps": 2, "final_page": "neutral/home"}),
    )
}

/// A run that ended normally as `run show` reads it (its terminal left out: the answer does not
/// read it; the stream is given to the answer as its readings).
pub(crate) fn ended_run() -> ContainedRunStatus {
    ContainedRunStatus {
        schema_version: "actingcommand.run-status.v1",
        request_id: None,
        correlation_id: None,
        run_id: None,
        task_id: None,
        instance_id: None,
        dispatch: RunDispatch::Manual,
        origin: RunOrigin::Lab,
        package_label: Some("neutral.test.trial".to_owned()),
        recovery_package_labels: Vec::new(),
        external: Vec::new(),
        state: ContainedRunState::Succeeded,
        terminal: None,
        lease: None,
        progress: None,
        evidence: ContainedRunEvidence {
            snapshot_ledger_position: 12,
            admitted_sequence: Some(2),
            restarted_after_admission: false,
        },
        external_probes: Vec::new(),
    }
}

/// The members a trial's answer holds before its readings: what it sent, its plan, the run and
/// its end.
pub(crate) fn trial_members() -> Map<String, Value> {
    let Value::Object(members) = json!({
        "sent": true,
        "plan": {"package_id": "neutral.test.trial", "authorization": "board item 482"},
        "request_id": "request_0123456789abcdef0123456789abcdef",
        "end": {"state": "succeeded", "outcome_key": "task_done", "final_page": "neutral/done"}
    }) else {
        unreachable!("an object")
    };
    members
}

/// A trial's members with `readings` inserted, as the trial inserts them after its end.
pub(crate) fn trial_with(readings: &Readings) -> Map<String, Value> {
    let mut members = trial_members();
    unresolved_readings::insert(&mut members, readings);
    members
}

#[test]
fn u6a_a_runs_misses_are_listed_in_run_show_and_the_trial() {
    let stream = framed(&[
        step_started(1, "action_first", 0),
        target_row(2, "action_first"),
        error_row(
            3,
            Some("action_first"),
            Some("stock_text"),
            UNRESOLVED,
            "warning",
            json!({"reading_id": "stock", "fact_key": "neutral.stock",
                   "reading_problem": "no_agreement"}),
        ),
        step_started(4, "action_second", 1),
        // A list that passes over: an info note, no miss (K1-V: of nothing, so none is listed).
        error_row(
            5,
            Some("action_second"),
            None,
            "contained_task_resource_reading_passed_over",
            "info",
            json!({"reading_id": "roster", "fact_key": "neutral.roster", "count": 0}),
        ),
        error_row(
            6,
            Some("action_second"),
            None,
            UNRESOLVED,
            "warning",
            json!({"reading_id": "roster", "fact_key": "neutral.roster",
                   "reading_problem": "list_position_unread", "count": 2}),
        ),
        // A miss written outside a step.
        error_row(
            7,
            None,
            Some("gold_text"),
            UNRESOLVED,
            "warning",
            json!({"reading_id": "gold", "fact_key": "neutral.gold",
                   "reading_problem": "invalid_integer"}),
        ),
        terminal_row(8),
    ]);
    let readings = unresolved_readings::from_stream(&stream);
    let listed = json!([
        {"step_index": 0, "reading_id": "stock", "fact_key": "neutral.stock",
         "reading_problem": "no_agreement"},
        {"step_index": 1, "reading_id": "roster", "fact_key": "neutral.roster",
         "reading_problem": "list_position_unread", "count": 2},
        {"reading_id": "gold", "fact_key": "neutral.gold", "reading_problem": "invalid_integer"}
    ]);
    assert_eq!(Value::Array(readings.rows.clone()), listed);
    assert!(readings.unread.is_none(), "{:?}", readings.unread);

    // `run show`: the projection, and the misses beside it.
    let status = ended_run();
    let shown = run_show::answer_with(&status, &readings);
    assert_eq!(shown[MEMBER], listed, "{shown}");
    assert!(shown.get(UNREAD_MEMBER).is_none(), "{shown}");
    let mut without = shown.clone();
    let taken = without.as_object_mut().expect("an object").remove(MEMBER);
    assert_eq!(taken, Some(listed.clone()), "{shown}");
    assert_eq!(without, run_show::answer(&status), "{shown}");

    // The trial: its members, and the same misses beside them.
    let mut trial = trial_with(&readings);
    assert!(trial.get(UNREAD_MEMBER).is_none());
    assert_eq!(trial.remove(MEMBER), Some(listed));
    assert_eq!(trial, trial_members());
}

#[test]
fn u6a_a_run_read_whole_answers_as_before() {
    let status = ended_run();
    let before = serde_json::to_vec(&run_show::answer(&status)).expect("the answer encodes");
    let trial_before = serde_json::to_vec(&trial_members()).expect("the members encode");

    // A stream read whole that holds steps, a target row, a list's info note (K1-V: of nothing
    // passed over) and the terminal, and no miss.
    let whole = unresolved_readings::from_stream(&framed(&[
        step_started(1, "action_first", 0),
        target_row(2, "action_first"),
        error_row(
            3,
            Some("action_first"),
            None,
            "contained_task_resource_reading_passed_over",
            "info",
            json!({"reading_id": "roster", "fact_key": "neutral.roster", "count": 0}),
        ),
        terminal_row(4),
    ]));
    assert!(whole.rows.is_empty(), "{:?}", whole.rows);
    assert!(whole.unread.is_none(), "{:?}", whole.unread);
    // And a run without a stream to read.
    for readings in [whole, Readings::default()] {
        assert_eq!(
            serde_json::to_vec(&run_show::answer_with(&status, &readings))
                .expect("the answer encodes"),
            before
        );
        assert_eq!(
            serde_json::to_vec(&trial_with(&readings)).expect("the members encode"),
            trial_before
        );
    }
}

#[test]
fn u6a_a_line_naming_a_miss_that_does_not_read_is_named() {
    let mut stream = framed(&[
        step_started(1, "action_first", 0),
        error_row(
            2,
            Some("action_first"),
            Some("stock_text"),
            UNRESOLVED,
            "warning",
            json!({"reading_id": "stock", "fact_key": "neutral.stock",
                   "reading_problem": "provider_failed"}),
        ),
    ]);
    // A line that names the warning and is cut short (its last two braces), before the footer.
    let whole = error_row(
        3,
        Some("action_first"),
        None,
        UNRESOLVED,
        "warning",
        json!({"reading_id": "gold", "fact_key": "neutral.gold",
               "reading_problem": "invalid_integer"}),
    )
    .to_string();
    let footer = stream.split_off(stream.len() - "]}\n".len());
    stream.push(b',');
    stream.extend_from_slice(&whole.as_bytes()[..whole.len() - 2]);
    stream.push(b'\n');
    stream.extend_from_slice(&footer);
    let readings = unresolved_readings::from_stream(&stream);
    let listed = json!([
        {"step_index": 0, "reading_id": "stock", "fact_key": "neutral.stock",
         "reading_problem": "provider_failed"}
    ]);
    assert_eq!(Value::Array(readings.rows.clone()), listed);
    let unread = readings
        .unread
        .as_ref()
        .expect("the line not read is named");
    assert_eq!(unread.code().as_str(), "foreign_data_error", "{unread}");

    for answer in [
        run_show::answer_with(&ended_run(), &readings),
        Value::Object(trial_with(&readings)),
    ] {
        assert_eq!(answer[MEMBER], listed, "{answer}");
        assert_eq!(
            answer[UNREAD_MEMBER]["code"], "foreign_data_error",
            "{answer}"
        );
    }
}
