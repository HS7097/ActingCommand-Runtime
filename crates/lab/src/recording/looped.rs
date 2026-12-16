// SPDX-License-Identifier: AGPL-3.0-only

//! #506 T3 (`contracts/lab-recording.md`, "Declaring a loop after stop"; `contracts/linear-steps.md`,
//! "A bounded loop"): a bounded loop a stopped recording declares over steps of its path, so that
//! `record stop` generates the entry task's `loop` with the package, without editing it afterwards.
//! A request's `loop` (`record mark --loop-first <a> --loop-last <b> --rounds-at-most <n>
//! --round-ms <ms>`, `--continue <mark>`) names the recorded steps whose operations open and close
//! each round; `remove_loop` (`--remove-loop`) gives it up. The recording only takes the member
//! `loop`; nothing of its steps changes.
//!
//! The kernel's loop admission rules that the recording decides are judged on it, by their words,
//! when the loop is declared and again where `record stop` generates it ([`loop_holds`]): the
//! bounds, the loop page, the step after `last`, the step bound, the condition, the members, the
//! optional steps, a select `first`'s scan end, `first`'s retry and the `continue` mark. The step
//! after `last` (the first one after it that is no press step inserted before a step) takes the loop
//! page, `first`'s (its name, the marks it requires and those it forbids), as a press step takes
//! the page it presses on; its own marks are not generated, so a mark of it that anything else
//! names refuses the loop (`record_mark_in_use`), and `first`'s page must hold on its live frames
//! (`steps.rs`, `apply_loop`; `record_mark_rejected` otherwise). Every loop that cannot hold is
//! `record_loop_invalid` with its `loop_problem`.
//!
//! #482 R2 (`contracts/linear-steps.md`, "What a round reads"): a loop may name the recording's
//! readings each round reads for itself (`reads`, `--loop-reads <id,…>`), which `record stop`
//! generates as the loop's `reads`; the kernel's rules of them are judged with the others
//! ([`loop_reads_hold`]).
//!
//! LAB-SELECT-B (`contracts/lab-recording.md`, "Declaring a loop after stop"; request form only): a
//! loop whose first step is a select may say that that select's empty decision ends the whole run
//! (`empty_ends_run: true`), which `record stop` generates as the select's `on_empty` and its
//! mapping on the loop page ([`empty_ends_loop_at`]).

use super::generate::effective_steps;
use super::marks::validate_mark_id;
use super::model::{
    LAB_RECORDING_MAX_LOOP_READS, LAB_RECORDING_MAX_LOOP_ROUNDS, LAB_RECORDING_MAX_ROUND_MS,
    LabRecording, MarkRequest, RecordedMark, RecordingLoop, RecordingStep, StepTransition,
};
use super::steps::inserted_on_stop;
use super::store::{blocked, invalid, with_details};
use crate::codes::{LabCode, LoopProblem};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{LabError, LabResult};
use actingcommand_execution_kernel::MAX_GATED_STEPS;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// #506 T3: the reason of a mark of the loop's first page that does not hold on a live frame of
/// the step that takes the loop page (`record_mark_rejected`).
pub(crate) const LOOP_PAGE_MISMATCH: &str = "loop_page_mismatch";

/// #506 T3: where a loop lies among the effective steps of a recording in path order: its first
/// and last steps, and the step that takes the loop page (`returning`), the first step after `last`
/// that is no press step inserted before a step (the press steps between take its page).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LoopPlaces {
    pub(crate) first: usize,
    pub(crate) last: usize,
    pub(crate) returning: usize,
}

/// `record_loop_invalid` with why, for the step `step`, its details carrying the outcome with
/// `loop_problem` and the members of `extra`.
pub(crate) fn loop_invalid(
    problem: LoopProblem,
    step: Option<u32>,
    message: String,
    extra: Value,
) -> LabError {
    let mut details = json!({
        "step": step,
        "loop_problem": problem.as_str(),
        "outcome": Outcome::new(LabCode::RecordLoopInvalid)
            .loop_problem(problem)
            .envelope(Detail::Full)
    });
    if let (Some(object), Some(extra)) = (details.as_object_mut(), extra.as_object()) {
        for (name, value) in extra {
            object.insert(name.clone(), value.clone());
        }
    }
    with_details(
        blocked(LabCode::RecordLoopInvalid.as_str(), message),
        details,
    )
}

/// A loop declared or given up on an active recording: `recording_active`.
pub(crate) fn loop_recording_active(step: Option<u32>) -> LabError {
    loop_invalid(
        LoopProblem::RecordingActive,
        step,
        "the recording is active: a loop is declared on a stopped recording, after record stop has \
         generated the package of the recorded path; nothing was written"
            .to_string(),
        json!({}),
    )
}

/// The members of `request` beside `loop` and `remove_loop`, each by its name in the request form:
/// a loop stands alone, so a request that names one of them with it, or both of these, is refused,
/// never cut down.
fn members_beside_loop(request: &MarkRequest) -> Vec<&'static str> {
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
        // LINEAR-AGAIN: an again, or giving one up, stands alone too.
        ("again", request.again.is_some()),
        ("remove_again", request.remove_again),
        (
            "remove_loop",
            request.step_loop.is_some() && request.remove_loop,
        ),
    ]
    .into_iter()
    .filter(|(_, present)| *present)
    .map(|(name, _)| name)
    .collect()
}

/// The rules of a request that declares a loop or gives one up, before any recording is read: it
/// stands alone (`with_other_change`); its rounds lie in 1..=1000, its round's time in
/// 1..=1800000, its `continue` keeps a mark id's grammar and (#482 R2) its `reads` names 1 to 16
/// readings (`validation_failed`, exit 2, as a malformed member).
pub(crate) fn validate_loop_request(request: &MarkRequest) -> LabResult<()> {
    let step = request.step_loop.as_ref().map(|declared| declared.first);
    let members = members_beside_loop(request);
    if !members.is_empty() {
        return Err(loop_invalid(
            LoopProblem::WithOtherChange,
            step,
            format!(
                "a loop stands alone in its request; the request also names {}; nothing was \
                 written",
                members.join(", ")
            ),
            json!({"members": members}),
        ));
    }
    let Some(declared) = &request.step_loop else {
        return Ok(());
    };
    if !(1..=LAB_RECORDING_MAX_LOOP_ROUNDS).contains(&declared.rounds_at_most) {
        return Err(invalid(
            "validation_failed",
            format!(
                "loop.rounds_at_most (--rounds-at-most) is a whole number from 1 to \
                 {LAB_RECORDING_MAX_LOOP_ROUNDS}, got {}",
                declared.rounds_at_most
            ),
        ));
    }
    if !(1..=LAB_RECORDING_MAX_ROUND_MS).contains(&declared.round_ms) {
        return Err(invalid(
            "validation_failed",
            format!(
                "loop.round_ms (--round-ms) is a whole number of milliseconds from 1 to \
                 {LAB_RECORDING_MAX_ROUND_MS}, got {}",
                declared.round_ms
            ),
        ));
    }
    if let Some(mark) = &declared.continue_mark {
        validate_mark_id(mark)?;
    }
    // #482 R2: the declaration gate's form of `reads`, 1 to 16 entries (`reads: null` is none).
    if let Some(reads) = &declared.reads
        && !(1..=LAB_RECORDING_MAX_LOOP_READS).contains(&reads.len())
    {
        return Err(invalid(
            "validation_failed",
            format!(
                "loop.reads (--loop-reads) names 1 to {LAB_RECORDING_MAX_LOOP_READS} readings, got \
                 {}",
                reads.len()
            ),
        ));
    }
    Ok(())
}

/// `remove_loop`: the stopped recording gives up its loop; a recording that declares none is
/// `not_declared`. Returns the loop as the recording held it.
pub(crate) fn take_loop(recording: &mut LabRecording, stopped: bool) -> LabResult<RecordingLoop> {
    if !stopped {
        return Err(loop_recording_active(None));
    }
    recording.step_loop.take().ok_or_else(|| {
        loop_invalid(
            LoopProblem::NotDeclared,
            None,
            "the recording declares no loop to give up; nothing was written".to_string(),
            json!({}),
        )
    })
}

/// The loop `declared` on the path of `recording` as it stands (`effective`, its effective steps
/// in path order): where it lies, once it keeps every rule of the kernel's loop admission the
/// recording decides ([`loop_places`]; #482 R2: and those of its `reads`, [`loop_reads_hold`],
/// which tell nothing of where the loop lies) and no mark of the step that takes the loop page is
/// named by anything else ([`returning_marks_in_use`]).
pub(crate) fn loop_holds(
    recording: &LabRecording,
    effective: &[&RecordingStep],
    declared: &RecordingLoop,
) -> LabResult<LoopPlaces> {
    let places = loop_places(recording, effective, declared)?;
    if let Some(reads) = &declared.reads {
        loop_reads_hold(recording, effective, declared, reads, places)?;
    }
    returning_marks_in_use(recording, effective, places.returning)?;
    Ok(places)
}

/// The step that takes the loop page and the loop's first step, by their serial numbers, where the
/// recording declares a loop that holds on its path as it stands; `None` otherwise.
pub(crate) fn loop_page_taken(recording: &LabRecording) -> Option<(u32, u32)> {
    let declared = recording.step_loop.as_ref()?;
    let effective = effective_steps(recording);
    let places = loop_places(recording, &effective, declared).ok()?;
    Some((effective.get(places.returning)?.index, declared.first))
}

/// #482 L1: the serial number of the step whose select's empty decision ends the recording's loop,
/// the loop's first step, where the recording declares a loop that holds ([`loop_page_taken`]);
/// such a select declares no `on_empty`. LAB-SELECT-B: `None` too where the loop declares
/// `empty_ends_run`: its first step's empty decision ends the run with that select's `on_empty`
/// key, as any select's does.
pub(crate) fn empty_ends_loop_at(recording: &LabRecording) -> Option<u32> {
    if recording
        .step_loop
        .as_ref()
        .is_some_and(RecordingLoop::empty_ends_run)
    {
        return None;
    }
    loop_page_taken(recording).map(|(_, first)| first)
}

/// The kernel's loop admission rules (`contracts/linear-steps.md`, "A bounded loop") the recording
/// decides, in the kernel's order, each refused by its word: `loop_bounds` (`first` and `last`
/// are steps recorded on the path, `first` not after `last`), `loop_page` (`first` has a page: it
/// is not the application entry step), `loop_last` (a step follows `last`, and it and the step that
/// takes the loop page have an effect of their own), `loop_rounds` (the operations and the body
/// again for every round after the first, at most 1000), `loop_condition` (`continue`, or a select
/// step as `first`), `loop_member` (no application step from `first` to `last`), `loop_optional`
/// (`first`, `last` and the step after `last` are not optional), `loop_scan_end_absent` (#482 L1:
/// a select `first` reads its whole list, so that its empty decision, the loop's exit, can be made:
/// not a scrolling select straight to the wanted item without an end mark, the kernel's `loop
/// scan_end=absent`; every other select `first` is generated without `on_empty`, its empty decision
/// the loop's exit, [`super::select::ends_run_empty`]; the kernel's `loop_select_on_empty`, which
/// refused one with `on_empty` until 0.12.111, is gone since LOOP-EMPTY), `loop_empty_first`
/// (LAB-SELECT-B: `empty_ends_run: true` only where a select step is `first`, whose empty decision
/// then ends the run with its `on_empty` key, the kernel's LOOP-EMPTY), `loop_first_retry`
/// (`first`'s click declares no retry) and `loop_continue` (`continue`
/// names a mark the package declares: an own mark of an effective step other than the step that
/// takes the loop page, a mark of a page transition or of an ending). The rest of the kernel's rules
/// are its admission's at `record stop` (`record_artifact_admission_failed`).
pub(crate) fn loop_places(
    recording: &LabRecording,
    effective: &[&RecordingStep],
    declared: &RecordingLoop,
) -> LabResult<LoopPlaces> {
    let step = Some(declared.first);
    let refused = |problem: LoopProblem, step: Option<u32>, message: String| {
        loop_invalid(problem, step, message, json!({"loop": declared}))
    };
    let recorded = |index: u32| {
        effective
            .iter()
            .position(|other| other.index == index && !inserted_on_stop(other))
    };
    let (Some(first), Some(last)) = (recorded(declared.first), recorded(declared.last)) else {
        return Err(refused(
            LoopProblem::LoopBounds,
            step,
            format!(
                "loop {}..{} names a step that is no step recorded on the path (none, a dropped \
                 or converted one, or a step a stopped recording inserted); record status lists \
                 the steps in the order they run; nothing was written",
                declared.first, declared.last
            ),
        ));
    };
    if first > last {
        return Err(refused(
            LoopProblem::LoopBounds,
            step,
            format!(
                "step {} comes after step {} on the path: a loop runs from its first step to its \
                 last in the order the steps run; nothing was written",
                declared.first, declared.last
            ),
        ));
    }
    if effective[first].is_application_entry() {
        return Err(refused(
            LoopProblem::LoopPage,
            step,
            format!(
                "step {} is the application entry step, which has no page for a round to start \
                 on; nothing was written",
                declared.first
            ),
        ));
    }
    let after = last + 1;
    let returning = (after..effective.len()).find(|position| {
        effective
            .get(*position)
            .is_some_and(|other| other.inserted_before.is_none())
    });
    let without_effect = [Some(after), returning]
        .into_iter()
        .flatten()
        .find(|position| {
            effective
                .get(*position)
                .is_none_or(|other| !other.has_effect())
        });
    let Some(returning) = returning.filter(|_| without_effect.is_none()) else {
        return Err(refused(
            LoopProblem::LoopLast,
            Some(declared.last),
            format!(
                "no step with an effect of its own follows step {} on the path: the step after a \
                 loop's last shows the loop's page again and presses on to leave it; record one \
                 more screen after it; nothing was written",
                declared.last
            ),
        ));
    };
    let operations = effective.iter().filter(|other| other.has_effect()).count();
    let body = effective[first..=last]
        .iter()
        .filter(|other| other.has_effect())
        .count();
    let bound = u64::try_from(operations)
        .unwrap_or(u64::MAX)
        .saturating_add(
            u64::from(declared.rounds_at_most.saturating_sub(1))
                .saturating_mul(u64::try_from(body).unwrap_or(u64::MAX)),
        );
    if bound > MAX_GATED_STEPS {
        return Err(refused(
            LoopProblem::LoopRounds,
            step,
            format!(
                "a run of the loop may execute {bound} steps, the {operations} operations and the \
                 body of {body} again in each round after the first, more than {MAX_GATED_STEPS}; \
                 declare fewer rounds or a shorter body; nothing was written"
            ),
        ));
    }
    if declared.continue_mark.is_none() && effective[first].select.is_none() {
        return Err(refused(
            LoopProblem::LoopCondition,
            step,
            format!(
                "the loop has no condition: give --continue <mark>, a mark of step {}'s screen \
                 that shows while a round can go on, or let a select step open each round; \
                 nothing was written",
                declared.first
            ),
        ));
    }
    if let Some(member) = effective[first..=last]
        .iter()
        .find(|other| other.application.is_some())
    {
        return Err(refused(
            LoopProblem::LoopMember,
            Some(member.index),
            format!(
                "step {} of the loop's body is an application step: a round never launches, \
                 restarts or stops the application; nothing was written",
                member.index
            ),
        ));
    }
    if let Some(optional) = [first, last, after]
        .into_iter()
        .filter_map(|position| effective.get(position))
        .find(|other| other.optional.is_some())
    {
        return Err(refused(
            LoopProblem::LoopOptional,
            Some(optional.index),
            format!(
                "step {} is optional: the loop's first and last steps and the step after the \
                 last are not; nothing was written",
                optional.index
            ),
        ));
    }
    // #482 L1: a select that cannot end a run empty is the scrolling one straight to the wanted
    // item without an end mark, which never reads its list to an end.
    if effective[first]
        .select
        .as_ref()
        .is_some_and(|select| !super::scan::ends_empty(&select.declaration))
    {
        return Err(refused(
            LoopProblem::LoopScanEndAbsent,
            step,
            format!(
                "step {} is a select step that scrolls straight to the wanted item and declares \
                 no end mark: its scan never reads the list to its end, so it cannot decide that \
                 nothing is left to choose, the decision that ends a loop it opens; record the \
                 list's end once and declare its end mark, or let another step open each round; \
                 nothing was written",
                declared.first
            ),
        ));
    }
    // LAB-SELECT-B: a loop whose first step is no select has no empty decision to end the run.
    if declared.empty_ends_run() && effective[first].select.is_none() {
        return Err(refused(
            LoopProblem::LoopEmptyFirst,
            step,
            format!(
                "the loop gives empty_ends_run true, and step {} is no select step: only the empty \
                 decision of a select step that opens each round can end the run; let a select \
                 step open the loop, or leave empty_ends_run out; nothing was written",
                declared.first
            ),
        ));
    }
    if effective[first]
        .click
        .as_ref()
        .is_some_and(|click| click.retry.is_some())
    {
        return Err(refused(
            LoopProblem::LoopFirstRetry,
            step,
            format!(
                "step {}'s click declares a retry: a round's condition is judged on its first \
                 attempt; nothing was written",
                declared.first
            ),
        ));
    }
    if let Some(mark) = &declared.continue_mark {
        let returning_index = effective[returning].index;
        let generated = effective.iter().any(|other| {
            (other.index != returning_index && other.marks.iter().any(|own| &own.id == mark))
                || matches!(
                    &other.transition,
                    Some(StepTransition::Page { marks, .. })
                        if marks.iter().any(|own| &own.id == mark)
                )
        }) || recording
            .endings
            .iter()
            .any(|ending| ending.marks.iter().any(|own| &own.id == mark));
        if !generated {
            return Err(refused(
                LoopProblem::LoopContinue,
                step,
                format!(
                    "--continue names '{mark}', which is no mark the package declares (no mark of \
                     the recording, or a mark of step {returning_index}, which takes the loop page \
                     and whose own marks are not generated); nothing was written"
                ),
            ));
        }
    }
    Ok(LoopPlaces {
        first,
        last,
        returning,
    })
}

/// #482 R2: where a reading the package declares lies: on an own mark of the effective step at its
/// position, or on a mark of an ending.
enum ReadingPlace {
    Step(usize),
    Ending,
}

/// #482 R2: whether `mark` declares the reading `id`.
fn declares_reading(mark: &RecordedMark, id: &str) -> bool {
    mark.reading
        .as_ref()
        .is_some_and(|reading| reading.id == id)
}

/// #482 R2: the place of the reading `id` among the marks with a reading the package generates
/// (`generate.rs`, `resource_readings`): an own mark of an effective step (`effective`) but the
/// step at `returning`, which takes the loop page and whose own marks are not generated, or a mark
/// of an ending; `None` where none declares it (the id of no mark's reading, one of a dropped
/// step's mark or of the step that takes the loop page; a mark of a page transition declares none).
fn reading_place(
    recording: &LabRecording,
    effective: &[&RecordingStep],
    returning: usize,
    id: &str,
) -> Option<ReadingPlace> {
    if let Some(position) = (0..effective.len()).find(|position| {
        *position != returning
            && effective[*position]
                .marks
                .iter()
                .any(|mark| declares_reading(mark, id))
    }) {
        return Some(ReadingPlace::Step(position));
    }
    recording
        .endings
        .iter()
        .any(|ending| ending.marks.iter().any(|mark| declares_reading(mark, id)))
        .then_some(ReadingPlace::Ending)
}

/// #482 R2: whether the own marks of the effective step at `position` recognize the loop page, as
/// `record stop` gives a step's marks their page: the page of the step itself or, for a press step
/// inserted before a step, of the next step that is none; the loop page is the page of `first` and
/// of the step that takes it (`returning`, after the press steps between `last` and it).
fn on_loop_page(effective: &[&RecordingStep], position: usize, places: LoopPlaces) -> bool {
    (position..effective.len())
        .find(|page| effective[*page].inserted_before.is_none())
        .is_some_and(|page| page == places.first || page == places.returning)
}

/// #482 R2 (`contracts/linear-steps.md`, "What a round reads"): the kernel's rules of a loop's
/// `reads` the recording decides, in the kernel's order, each refused by its word:
/// `loop_reads_first` (`reads` stands only where a select step is `first`, whose decision judges
/// it in every round); then for each entry in its order, naming it (`reading_id`),
/// `loop_reads_duplicate` (named once), `loop_reads_mark` (a reading the package declares, of a
/// mark it generates) and `loop_reads_page` (its mark recognizes the loop page, `first`'s: an own
/// mark of `first` or of a press step whose page that is), the last two the kernel's
/// `loop_reads_mark` by its two causes. The kernel's `loop_reads_agreement` holds of every reading
/// a recording declares, which asks no frames to agree, and its `loop_select_fact` and
/// `loop_reads_substitute` of every select step it generates, whose policy reads no fact but the
/// dispatch's own values.
fn loop_reads_hold(
    recording: &LabRecording,
    effective: &[&RecordingStep],
    declared: &RecordingLoop,
    reads: &[String],
    places: LoopPlaces,
) -> LabResult<()> {
    if effective[places.first].select.is_none() {
        return Err(loop_invalid(
            LoopProblem::LoopReadsFirst,
            Some(declared.first),
            format!(
                "--loop-reads is given, but step {} is no select step: a round's readings serve \
                 the decision of the select step that opens it; nothing was written",
                declared.first
            ),
            json!({"loop": declared}),
        ));
    }
    let returning_index = effective[places.returning].index;
    for (index, id) in reads.iter().enumerate() {
        let refused = |problem: LoopProblem, step: Option<u32>, message: String| {
            loop_invalid(
                problem,
                step,
                message,
                json!({"loop": declared, "reading_id": id}),
            )
        };
        if reads[..index].contains(id) {
            return Err(refused(
                LoopProblem::LoopReadsDuplicate,
                Some(declared.first),
                format!("--loop-reads names the reading '{id}' twice; nothing was written"),
            ));
        }
        let step = match reading_place(recording, effective, places.returning, id) {
            None => {
                return Err(refused(
                    LoopProblem::LoopReadsMark,
                    Some(declared.first),
                    format!(
                        "--loop-reads names '{id}', which is no reading the package declares: \
                         the id of no mark's reading (a mark's reading{{id}} names it, not the \
                         mark's id), or of a reading of a dropped step's mark or of a mark of step \
                         {returning_index}, which takes the loop page and whose own marks are not \
                         generated; nothing was written"
                    ),
                ));
            }
            Some(ReadingPlace::Step(position)) if on_loop_page(effective, position, places) => {
                continue;
            }
            Some(ReadingPlace::Step(position)) => Some(effective[position].index),
            Some(ReadingPlace::Ending) => None,
        };
        return Err(refused(
            LoopProblem::LoopReadsPage,
            step,
            format!(
                "--loop-reads names '{id}', a reading of a mark of {} and not of the loop page, \
                 step {}'s: a round reads its readings on the frame its select step decides on; \
                 nothing was written",
                step.map_or_else(|| "an ending".to_string(), |step| format!("step {step}")),
                declared.first
            ),
        ));
    }
    Ok(())
}

/// The own marks of the step at `returning`, which takes the loop page and whose own marks are not
/// generated, that anything else names: another step's page (reused or forbidden) or check, a page
/// transition (its own's too) or an ending, or its own click, which follows it; #482 R1: and those
/// that declare a reading, which would never be read. One is `record_mark_in_use`, as for
/// `--drop-step`, naming them.
fn returning_marks_in_use(
    recording: &LabRecording,
    effective: &[&RecordingStep],
    returning: usize,
) -> LabResult<()> {
    let Some(step) = effective.get(returning) else {
        return Ok(());
    };
    let ids = step
        .marks
        .iter()
        .map(|mark| mark.id.clone())
        .collect::<BTreeSet<_>>();
    let mut named = Vec::new();
    for other in effective {
        if other.index == step.index {
            named.extend(
                other
                    .click
                    .as_ref()
                    .and_then(|click| click.follow.as_ref())
                    .map(|follow| follow.mark_id.clone()),
            );
        } else {
            named.extend(other.reused.iter().cloned());
            named.extend(other.forbidden.iter().cloned());
            for mark in &other.marks {
                named.extend(mark.check_members().iter().cloned());
            }
        }
        if let Some(StepTransition::Page { marks, reused, .. }) = &other.transition {
            named.extend(reused.iter().cloned());
            for mark in marks {
                named.extend(mark.check_members().iter().cloned());
            }
        }
    }
    for ending in &recording.endings {
        named.extend(ending.reused.iter().cloned());
        for mark in &ending.marks {
            named.extend(mark.check_members().iter().cloned());
        }
    }
    // #482 R1: a mark of it that declares a reading, which the package would never read.
    named.extend(
        step.marks
            .iter()
            .filter(|mark| mark.reading.is_some())
            .map(|mark| mark.id.clone()),
    );
    let used = named
        .into_iter()
        .filter(|id| ids.contains(id))
        .collect::<BTreeSet<_>>();
    if used.is_empty() {
        return Ok(());
    }
    Err(with_details(
        blocked(
            "record_mark_in_use",
            format!(
                "step {} takes the loop page, so its own marks are not generated, and marks of it \
                 are named elsewhere or declare a reading; reuse a mark of the loop's first step \
                 there instead, and declare a reading on another step's mark; nothing was written",
                step.index
            ),
        ),
        json!({"step": step.index, "marks": used}),
    ))
}
