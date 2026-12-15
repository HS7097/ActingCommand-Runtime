// SPDX-License-Identifier: AGPL-3.0-only

//! LINEAR-AGAIN (`contracts/lab-recording.md`, "Going again after stop"; `contracts/linear-steps.md`,
//! "Going again"): a block of a stopped recording's path that a run goes through again from its
//! start when a round of it came back to the page it starts on without taking, so that `record stop`
//! generates the entry task's `again` with the package, without editing it afterwards. A request's
//! `again` (`record mark --again-first <a> --again-last <b> --again-at-most <n> --again-settle-ms
//! <ms>`, `--again-frame <png>`…) names the steps whose operations open and close the block (a
//! recorded step, or a press step inserted before one, opens it), the rounds a run may make of it,
//! the wait after a round that did not take, and frames of the screen such a round comes back to;
//! `remove_again` (`--remove-again`) gives it up. The recording takes only the member `again`;
//! nothing of its steps changes.
//!
//! The kernel's admission rules of `again` that the recording decides are judged on it, by their
//! words, where it is declared and again where `record stop` generates it ([`again_holds`]). The
//! block's page is judged on the given frames and on the frames recorded after each press of the
//! block by `record stop`'s cross-check (`crosscheck.rs`, `again_checks`). Every declaration that
//! cannot hold is `validation_failed` with its `again_problem`; no outcome code is added.

use super::looped::empty_ends_loop_at;
use super::model::{
    LAB_RECORDING_MAX_AGAIN_ROUNDS, LAB_RECORDING_MAX_AGAIN_SETTLE_MS,
    LAB_RECORDING_MIN_AGAIN_ROUNDS, LabRecording, MarkRequest, RecordingAgain, RecordingStep,
    StepTransition,
};
use super::select::empty_end_key;
use super::store::{invalid, with_details};
use actingcommand_contract::{LabError, LabResult};
use actingcommand_execution_kernel::MAX_GATED_STEPS;
use serde_json::{Value, json};

/// The role of a frame given with an `again` (`--again-frame`): the screen a round that did not take
/// comes back to.
pub(crate) const AGAIN_FRAME_ROLE: &str = "again";

/// Where an `again` lies among the effective steps of a recording in path order: the positions of
/// its first and last steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AgainPlaces {
    pub(crate) first: usize,
    pub(crate) last: usize,
}

/// `validation_failed` with why an `again` cannot hold (`again_problem`), for the step `step`, its
/// details carrying the members of `extra`.
pub(crate) fn again_invalid(
    problem: &str,
    step: Option<u32>,
    message: String,
    extra: Value,
) -> LabError {
    let mut details = json!({"step": step, "again_problem": problem});
    if let (Some(object), Some(extra)) = (details.as_object_mut(), extra.as_object()) {
        for (name, value) in extra {
            object.insert(name.clone(), value.clone());
        }
    }
    with_details(invalid("validation_failed", message), details)
}

/// An `again` declared or given up on an active recording: `recording_active`.
pub(crate) fn again_recording_active(step: Option<u32>) -> LabError {
    again_invalid(
        "recording_active",
        step,
        "the recording is active: an again is declared on a stopped recording, after record stop \
         has generated the package of the recorded path; nothing was written"
            .to_string(),
        json!({}),
    )
}

/// The members of `request` beside `again` and `remove_again`, each by its name in the request
/// form: an `again` stands alone, so a request that names one of them with it, or both of these, is
/// refused, never cut down.
fn members_beside_again(request: &MarkRequest) -> Vec<&'static str> {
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
        ("insert_before", request.insert_before.is_some()),
        ("loop", request.step_loop.is_some()),
        ("remove_loop", request.remove_loop),
        (
            "remove_again",
            request.again.is_some() && request.remove_again,
        ),
    ]
    .into_iter()
    .filter(|(_, present)| *present)
    .map(|(name, _)| name)
    .collect()
}

/// The rules of a request that declares an `again` or gives one up, before any recording is read:
/// it stands alone (`with_other_change`), and its rounds and settle lie in the declaration gate's
/// ranges ([`rounds_in_range`], [`settle_in_range`]).
pub(crate) fn validate_again_request(request: &MarkRequest) -> LabResult<()> {
    let step = request.again.as_ref().map(|again| again.first);
    let members = members_beside_again(request);
    if !members.is_empty() {
        return Err(again_invalid(
            "with_other_change",
            step,
            format!(
                "an again stands alone in its request; the request also names {}; nothing was \
                 written",
                members.join(", ")
            ),
            json!({"members": members}),
        ));
    }
    let Some(again) = &request.again else {
        return Ok(());
    };
    rounds_in_range(again.at_most, step)?;
    settle_in_range(again.settle_ms, step)
}

/// `at_most` lies in 2..=10, the rounds a run may make of the block (`again_rounds`).
fn rounds_in_range(at_most: u32, step: Option<u32>) -> LabResult<()> {
    if (LAB_RECORDING_MIN_AGAIN_ROUNDS..=LAB_RECORDING_MAX_AGAIN_ROUNDS).contains(&at_most) {
        return Ok(());
    }
    Err(again_invalid(
        "again_rounds",
        step,
        format!(
            "again.at_most (--again-at-most) is a whole number from \
             {LAB_RECORDING_MIN_AGAIN_ROUNDS} to {LAB_RECORDING_MAX_AGAIN_ROUNDS}, the rounds a run \
             may make of the block, got {at_most}; nothing was written"
        ),
        json!({"at_most": at_most}),
    ))
}

/// `settle_ms` lies in 0..=60000, the wait after a round that did not take (`again_settle`).
fn settle_in_range(settle_ms: u64, step: Option<u32>) -> LabResult<()> {
    if settle_ms <= LAB_RECORDING_MAX_AGAIN_SETTLE_MS {
        return Ok(());
    }
    Err(again_invalid(
        "again_settle",
        step,
        format!(
            "again.settle_ms (--again-settle-ms) is a whole number of milliseconds from 0 to \
             {LAB_RECORDING_MAX_AGAIN_SETTLE_MS}, got {settle_ms}; nothing was written"
        ),
        json!({"settle_ms": settle_ms}),
    ))
}

/// `remove_again`: the stopped recording gives up its `again`; a recording that declares none is
/// `not_declared`. Returns the `again` as the recording held it; its stored frames stay, as every
/// stored file does.
pub(crate) fn take_again(recording: &mut LabRecording, stopped: bool) -> LabResult<RecordingAgain> {
    if !stopped {
        return Err(again_recording_active(None));
    }
    recording.again.take().ok_or_else(|| {
        again_invalid(
            "not_declared",
            None,
            "the recording declares no again to give up; nothing was written".to_string(),
            json!({}),
        )
    })
}

/// The kernel's admission rules of `again` (`contracts/linear-steps.md`, "Going again") the
/// recording decides, on `declared` over the path of `recording` as it stands (`effective`, its
/// effective steps in path order), in the kernel's order, each refused by its word:
/// `again_bounds` (`first` and `last` are steps on the path with an operation, so neither is the
/// last step, which only recognizes; `first` not after `last`), `again_page` (the block's page P,
/// the page `first` presses on, is a page and not the last step's, the target page), `again_last`
/// (the step after `last` is not on P: `last` does not arrive on P), `again_member` (no application
/// step and no select step generated with `on_empty` in the block), `again_optional` (no optional
/// step in the block, nor right after `last`), `again_retry` (a step of the block on P declares no
/// retry), `again_transition` (a step of the block on another page declares no page transition),
/// `again_loop` (the recording declares no loop beside it), `again_rounds` (`at_most` from 2 to 10,
/// and the operations and the block again for every round after the first at most 1000) and
/// `again_settle` (`settle_ms` at most 60000). A press step presses on the page of the next step
/// that is none, as `record stop` generates it. The kernel's other rules (a loading page, a
/// resource adjustment, a settle below the task timeout) are its admission's at `record stop`
/// (`record_artifact_admission_failed`).
pub(crate) fn again_holds(
    recording: &LabRecording,
    effective: &[&RecordingStep],
    declared: &RecordingAgain,
) -> LabResult<AgainPlaces> {
    let step = Some(declared.first);
    let named = json!({"again": {"first": declared.first, "last": declared.last,
                                 "at_most": declared.at_most, "settle_ms": declared.settle_ms}});
    let refused = |problem: &str, step: Option<u32>, message: String| {
        again_invalid(problem, step, message, named.clone())
    };
    let position = |index: u32| {
        effective
            .iter()
            .position(|other| other.index == index && other.has_effect())
    };
    let (Some(first), Some(last)) = (position(declared.first), position(declared.last)) else {
        return Err(refused(
            "again_bounds",
            step,
            format!(
                "again {}..{} names a step that is no step with an operation on the path (none, a \
                 dropped or converted one, or the last step, which only recognizes); record status \
                 lists the steps in the order they run; nothing was written",
                declared.first, declared.last
            ),
        ));
    };
    if first > last {
        return Err(refused(
            "again_bounds",
            step,
            format!(
                "step {} comes after step {} on the path: a block runs from its first step to its \
                 last in the order the steps run; nothing was written",
                declared.first, declared.last
            ),
        ));
    }
    // A press step presses on the page of the next step that is none.
    let page_of = |position: usize| {
        (position..effective.len()).find(|page| effective[*page].inserted_before.is_none())
    };
    let page = page_of(first);
    if page.is_none_or(|page| effective[page].is_application_entry() || page + 1 == effective.len())
    {
        return Err(refused(
            "again_page",
            step,
            format!(
                "step {} presses on no page a round can come back to (the application entry step, \
                 or the last step's page, where every run ends); nothing was written",
                declared.first
            ),
        ));
    }
    if page_of(last + 1) == page {
        return Err(refused(
            "again_last",
            Some(declared.last),
            format!(
                "step {}'s press arrives on the page the block starts on, which then could not \
                 tell a round that took from one that did not; nothing was written",
                declared.last
            ),
        ));
    }
    // #482 L1: the select that opens each round of a loop declares no `on_empty`.
    let opening = empty_ends_loop_at(recording);
    if let Some(member) = effective[first..=last].iter().find(|other| {
        other.application.is_some()
            || other.select.as_ref().is_some_and(|select| {
                empty_end_key(
                    &recording.task_id,
                    &select.declaration,
                    opening == Some(other.index),
                )
                .is_some()
            })
    }) {
        return Err(refused(
            "again_member",
            Some(member.index),
            format!(
                "step {} of the block is an application step, or a select step whose empty \
                 decision ends the run: a round neither launches, restarts or stops the \
                 application nor ends the run on an empty list; nothing was written",
                member.index
            ),
        ));
    }
    if let Some(optional) = (first..=last + 1)
        .filter_map(|position| effective.get(position))
        .find(|other| other.optional.is_some())
    {
        return Err(refused(
            "again_optional",
            Some(optional.index),
            format!(
                "step {} is optional: no step of the block is, nor the step after its last; \
                 nothing was written",
                optional.index
            ),
        ));
    }
    let on_page = |position: usize| page_of(position) == page;
    if let Some(retried) = (first..=last)
        .filter(|position| on_page(*position))
        .map(|position| effective[position])
        .find(|other| {
            other
                .click
                .as_ref()
                .is_some_and(|click| click.retry.is_some())
        })
    {
        return Err(refused(
            "again_retry",
            Some(retried.index),
            format!(
                "step {}'s click declares a retry: on the block's page, the page passing after its \
                 press means that the round did not take, and nothing else; nothing was written",
                retried.index
            ),
        ));
    }
    if let Some(intermediate) = (first..=last)
        .filter(|position| !on_page(*position))
        .map(|position| effective[position])
        .find(|other| matches!(&other.transition, Some(StepTransition::Page { .. })))
    {
        return Err(refused(
            "again_transition",
            Some(intermediate.index),
            format!(
                "step {} of the block declares a page transition: its wait would await the \
                 transition's page alone and miss the block's page; nothing was written",
                intermediate.index
            ),
        ));
    }
    if recording.step_loop.is_some() {
        return Err(refused(
            "again_loop",
            None,
            "the recording declares a loop: an again does not stand beside one; give the loop up \
             with record mark --remove-loop first; nothing was written"
                .to_string(),
        ));
    }
    rounds_in_range(declared.at_most, step)?;
    let operations = effective.iter().filter(|other| other.has_effect()).count();
    let block = effective[first..=last]
        .iter()
        .filter(|other| other.has_effect())
        .count();
    let bound = u64::try_from(operations)
        .unwrap_or(u64::MAX)
        .saturating_add(
            u64::from(declared.at_most.saturating_sub(1))
                .saturating_mul(u64::try_from(block).unwrap_or(u64::MAX)),
        );
    if bound > MAX_GATED_STEPS {
        return Err(refused(
            "again_rounds",
            step,
            format!(
                "a run of the block may execute {bound} steps, the {operations} operations and the \
                 block of {block} again in each round after the first, more than \
                 {MAX_GATED_STEPS}; declare fewer rounds or a shorter block; nothing was written"
            ),
        ));
    }
    settle_in_range(declared.settle_ms, step)?;
    Ok(AgainPlaces { first, last })
}
