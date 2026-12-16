// SPDX-License-Identifier: AGPL-3.0-only

//! #463 R4 (`contracts/lab-recording.md`, "Inserting an optional step after stop"): a pop-up a run
//! met after the effect of a step, after which the path goes on, taken by a stopped recording as
//! an optional step from a frame, without recording again. A request's `optional_after` (`record
//! mark --optional-after <k>`) gives its frame, samples, page name, marks, click and settle; the
//! step takes the next serial number and `inserted_after`, the recorded step it runs after
//! (`steps.rs`, `apply_optional_after`, and `path_order`, the order the steps run in).
//! `remove_inserted` (`record mark --remove-inserted <n>`) gives one up again. `record stop`
//! generates and checks it as every optional step. Every insertion that cannot hold is
//! `record_optional_after_invalid` with its `optional_after_problem`.
//!
//! #506 T2 (`contracts/lab-recording.md`, "Inserting a press before a step after stop"): beside
//! it, a press step on the page of a recorded step, before that step's effect, from a frame the
//! recording stored or a PNG of its size: a request's `insert_before` (`record mark --insert-before
//! <k>`) gives its frame, its marks, its click and how often it presses (`--maximum`, `--presses
//! <n>`); the step takes the next serial number and `inserted_before`, and has no page of its own
//! (`steps.rs`, `apply_insert_before`; `generate.rs` generates it). `remove_inserted` gives it up
//! as R4's. Every insertion that cannot hold is `record_insert_before_invalid` with its
//! `insert_before_problem`.

use super::key::validate_inserted_key;
use super::model::{
    ClickSpec, InsertBeforeSpec, LAB_RECORDING_MAX_SETTLE_MS, MarkRequest, OptionalAfterSpec,
    PRESSES_FORMS,
};
use super::store::{blocked, invalid, page_name_valid, with_details};
use crate::codes::{InsertBeforeProblem, LabCode, OptionalAfterProblem};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{LabError, LabResult};
use serde_json::{Value, json};

/// `record_optional_after_invalid` with why, for the step `step` (the step named after or the
/// inserted step given up), its details carrying the outcome with `optional_after_problem` and the
/// members of `extra`.
pub(crate) fn optional_after_invalid(
    problem: OptionalAfterProblem,
    step: Option<u32>,
    message: String,
    extra: Value,
) -> LabError {
    let mut details = json!({
        "step": step,
        "optional_after_problem": problem.as_str(),
        "outcome": Outcome::new(LabCode::RecordOptionalAfterInvalid)
            .optional_after_problem(problem)
            .envelope(Detail::Full)
    });
    if let (Some(object), Some(extra)) = (details.as_object_mut(), extra.as_object()) {
        for (name, value) in extra {
            object.insert(name.clone(), value.clone());
        }
    }
    with_details(
        blocked(LabCode::RecordOptionalAfterInvalid.as_str(), message),
        details,
    )
}

/// The members of `request` beside `optional_after` and `remove_inserted`, each by its name in the
/// request form: an inserted step stands alone, so a request that names one of them with it, or
/// both of these, is refused, never cut down.
fn other_members(request: &MarkRequest) -> Vec<&'static str> {
    [
        ("step", request.step.is_some()),
        ("frame", request.frame.is_some()),
        ("samples", !request.samples.is_empty()),
        ("page", request.page.is_some()),
        ("add", !request.add.is_empty()),
        ("reuse", !request.reuse.is_empty()),
        ("remove", !request.remove.is_empty()),
        ("click", request.click.is_some()),
        ("click_guard", request.click_guard.is_some()),
        ("retry", request.retry.is_some()),
        ("replace_click", request.replace_click),
        ("transition", request.transition.is_some()),
        ("replace_transition", request.replace_transition),
        ("step_action", request.step_action.is_some()),
        ("application", request.application.is_some()),
        ("optional", request.optional.is_some()),
        ("optional_settle_ms", request.optional_settle_ms.is_some()),
        ("forbid", !request.forbid.is_empty()),
        ("anchor", request.anchor.is_some()),
        ("clear_anchor", request.clear_anchor),
        ("select", request.select.is_some()),
        ("clear_select", request.clear_select),
        // #463 S2-5: a box marks a recorded step or presses its click; an inserted step takes
        // its marks and click in `optional_after`.
        ("boxes", !request.boxes.is_empty()),
        // #463 S2-6: a choice marks a recorded step; an inserted step is optional, and a step
        // marked as a choice is not.
        ("choice", request.choice.is_some()),
        // #463 KR-1: a key of a recorded step; an inserted step takes its key in `optional_after`.
        ("key", request.key.is_some()),
        ("ending", request.ending.is_some()),
        ("remove_ending", request.remove_ending.is_some()),
        // #506 T2: a press step inserted before a step stands alone too.
        ("insert_before", request.insert_before.is_some()),
        // #506 T3: and so does a loop, or giving one up.
        ("loop", request.step_loop.is_some()),
        ("remove_loop", request.remove_loop),
        // LINEAR-AGAIN: and so does an again, or giving one up.
        ("again", request.again.is_some()),
        ("remove_again", request.remove_again),
        (
            "remove_inserted",
            request.optional_after.is_some() && request.remove_inserted.is_some(),
        ),
    ]
    .into_iter()
    .filter(|(_, present)| *present)
    .map(|(name, _)| name)
    .collect()
}

/// The rules of a request that inserts an optional step or gives one up, before any recording is
/// read: it stands alone (`with_other_change`), its page name keeps the grammar of a step's page
/// (`validation_failed`, exit 2, as a step's `--page`), its settle lies in 0..=60000
/// (`record_optional_settle_invalid`, exit 2, as `--settle-ms`), and it names a mark (`no_marks`)
/// and (#463 KR-1) an effect, a click or a key (`no_effect`).
pub(crate) fn validate_optional_after_request(request: &MarkRequest) -> LabResult<()> {
    let step = request
        .optional_after
        .as_ref()
        .map(|spec| spec.step)
        .or(request.remove_inserted);
    let members = other_members(request);
    if !members.is_empty() {
        return Err(optional_after_invalid(
            OptionalAfterProblem::WithOtherChange,
            step,
            format!(
                "an inserted optional step stands alone in its request; the request also names \
                 {}; nothing was written",
                members.join(", ")
            ),
            json!({"members": members}),
        ));
    }
    let Some(spec) = &request.optional_after else {
        return Ok(());
    };
    validate_spec(spec)
}

fn validate_spec(spec: &OptionalAfterSpec) -> LabResult<()> {
    if let Some(page) = &spec.page
        && !page_name_valid(page)
    {
        return Err(invalid(
            "validation_failed",
            format!("the inserted step's page '{page}' must match ^[a-z0-9][a-z0-9_]{{0,47}}$"),
        ));
    }
    if let Some(settle_ms) = spec.settle_ms
        && settle_ms > LAB_RECORDING_MAX_SETTLE_MS
    {
        return Err(with_details(
            invalid(
                "record_optional_settle_invalid",
                format!(
                    "the inserted step's settle_ms must be in 0..={LAB_RECORDING_MAX_SETTLE_MS}, \
                     got {settle_ms}"
                ),
            ),
            json!({"settle_ms": settle_ms, "max_settle_ms": LAB_RECORDING_MAX_SETTLE_MS}),
        ));
    }
    if spec.add.is_empty() && spec.reuse.is_empty() {
        return Err(optional_after_invalid(
            OptionalAfterProblem::NoMarks,
            Some(spec.step),
            "the inserted step adds and reuses no mark, so its page would recognize nothing; add \
             a mark of the pop-up, such as a template of its title; nothing was written"
                .to_string(),
            json!({}),
        ));
    }
    // #463 KR-1: its effect is its click or its key, exactly one of the two.
    if spec.click.is_none() && spec.key.is_none() {
        return Err(optional_after_invalid(
            OptionalAfterProblem::NoEffect,
            Some(spec.step),
            "the inserted step declares no effect, no click and no key, so nothing would close \
             its pop-up; give the click or the key that closes it; nothing was written"
                .to_string(),
            json!({}),
        ));
    }
    validate_inserted_key(spec)
}

/// An insertion on an active recording, or a step given up there: `recording_active`.
pub(crate) fn recording_active(step: u32) -> LabError {
    optional_after_invalid(
        OptionalAfterProblem::RecordingActive,
        Some(step),
        "the recording is active: an optional step is inserted or given up on a stopped \
         recording, after record stop has generated the package of the recorded path; nothing was \
         written"
            .to_string(),
        json!({}),
    )
}

/// #506 T2: `record_insert_before_invalid` with why, for the step `step` (the step named), its
/// details carrying the outcome with `insert_before_problem` and the members of `extra`.
pub(crate) fn insert_before_invalid(
    problem: InsertBeforeProblem,
    step: Option<u32>,
    message: String,
    extra: Value,
) -> LabError {
    let mut details = json!({
        "step": step,
        "insert_before_problem": problem.as_str(),
        "outcome": Outcome::new(LabCode::RecordInsertBeforeInvalid)
            .insert_before_problem(problem)
            .envelope(Detail::Full)
    });
    if let (Some(object), Some(extra)) = (details.as_object_mut(), extra.as_object()) {
        for (name, value) in extra {
            object.insert(name.clone(), value.clone());
        }
    }
    with_details(
        blocked(LabCode::RecordInsertBeforeInvalid.as_str(), message),
        details,
    )
}

/// #506 T2: the members of `request` beside `insert_before`, each by its name in the request form:
/// a press step inserted before a step stands alone, so a request that names one of them with it
/// is refused, never cut down.
fn members_beside_insert_before(request: &MarkRequest) -> Vec<&'static str> {
    [
        ("step", request.step.is_some()),
        ("frame", request.frame.is_some()),
        ("samples", !request.samples.is_empty()),
        ("page", request.page.is_some()),
        ("add", !request.add.is_empty()),
        ("reuse", !request.reuse.is_empty()),
        ("remove", !request.remove.is_empty()),
        ("click", request.click.is_some()),
        ("click_guard", request.click_guard.is_some()),
        ("retry", request.retry.is_some()),
        ("replace_click", request.replace_click),
        ("transition", request.transition.is_some()),
        ("replace_transition", request.replace_transition),
        ("step_action", request.step_action.is_some()),
        ("application", request.application.is_some()),
        ("optional", request.optional.is_some()),
        ("optional_settle_ms", request.optional_settle_ms.is_some()),
        ("forbid", !request.forbid.is_empty()),
        ("anchor", request.anchor.is_some()),
        ("clear_anchor", request.clear_anchor),
        ("select", request.select.is_some()),
        ("clear_select", request.clear_select),
        ("boxes", !request.boxes.is_empty()),
        ("choice", request.choice.is_some()),
        ("key", request.key.is_some()),
        ("ending", request.ending.is_some()),
        ("remove_ending", request.remove_ending.is_some()),
        ("optional_after", request.optional_after.is_some()),
        ("remove_inserted", request.remove_inserted.is_some()),
        // #506 T3: a loop, or giving one up, stands alone.
        ("loop", request.step_loop.is_some()),
        ("remove_loop", request.remove_loop),
        // LINEAR-AGAIN: and so does an again, or giving one up.
        ("again", request.again.is_some()),
        ("remove_again", request.remove_again),
    ]
    .into_iter()
    .filter(|(_, present)| *present)
    .map(|(name, _)| name)
    .collect()
}

/// #506 T2: the rules of a request that inserts a press step before a step, before any recording
/// is read: it stands alone (`with_other_change`); its frame is a PNG file or a frame the recording
/// stored, exactly one of the two, and it says how often it presses (`validation_failed`, exit 2,
/// as a malformed member); it names a mark (`no_marks`) and a click (`no_effect`), a click of one
/// press (a drag, a long press or another gesture is `validation_failed`).
pub(crate) fn validate_insert_before_request(request: &MarkRequest) -> LabResult<()> {
    let Some(spec) = &request.insert_before else {
        return Ok(());
    };
    let members = members_beside_insert_before(request);
    if !members.is_empty() {
        return Err(insert_before_invalid(
            InsertBeforeProblem::WithOtherChange,
            Some(spec.step),
            format!(
                "a press step inserted before a step stands alone in its request; the request also \
                 names {}; nothing was written",
                members.join(", ")
            ),
            json!({"members": members}),
        ));
    }
    validate_insert_before_spec(spec)
}

fn validate_insert_before_spec(spec: &InsertBeforeSpec) -> LabResult<()> {
    if spec.frame.is_some() == spec.frame_id.is_some() {
        return Err(invalid(
            "validation_failed",
            "insert_before takes its frame as a PNG file of the recording's size (frame, \
             --frame <png>) or as a frame this recording stored (frame_id, the request form \
             only), exactly one of the two",
        ));
    }
    if spec.presses.is_none() {
        return Err(invalid(
            "validation_failed",
            format!(
                "insert_before says how often the step presses: {PRESSES_FORMS} (--presses <n> \
                 or --maximum)"
            ),
        ));
    }
    if spec.add.is_empty() && spec.reuse.is_empty() {
        return Err(insert_before_invalid(
            InsertBeforeProblem::NoMarks,
            Some(spec.step),
            "the press step adds and reuses no mark, so nothing would guard its press; add a mark \
             of the control it presses, such as a template of it; nothing was written"
                .to_string(),
            json!({}),
        ));
    }
    let Some(click) = &spec.click else {
        return Err(insert_before_invalid(
            InsertBeforeProblem::NoEffect,
            Some(spec.step),
            "the press step declares no click, so it would press nothing; give the rectangle of \
             the control it presses; nothing was written"
                .to_string(),
            json!({}),
        ));
    };
    if press_gesture(click) {
        return Err(invalid(
            "validation_failed",
            "a press step presses its control once: its click is a rectangle, a mark's region or \
             a template it follows, never a drag, a long press or another gesture",
        ));
    }
    Ok(())
}

/// #506 T2: whether the click declaration names a gesture, which a press step never takes.
fn press_gesture(click: &ClickSpec) -> bool {
    click.drag_to.is_some()
        || click.long_press.is_some()
        || click.duration_ms.is_some()
        || click.brake_corner.is_some()
        || click.path_drag.is_some()
}

/// #506 T2: an insertion on an active recording: `recording_active`.
pub(crate) fn insert_before_recording_active(step: u32) -> LabError {
    insert_before_invalid(
        InsertBeforeProblem::RecordingActive,
        Some(step),
        "the recording is active: a press step is inserted before a step of a stopped recording, \
         after record stop has generated the package of the recorded path; nothing was written"
            .to_string(),
        json!({}),
    )
}
