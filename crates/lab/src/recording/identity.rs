// SPDX-License-Identifier: AGPL-3.0-only

//! LINEAR-IDENTITY (`contracts/lab-recording.md`, "Reading the choice back on the next step"): an
//! OCR mark of the request form on the step right after a select step may declare `identity_of`,
//! that select step's serial number. It is the name the run reads once the select's tap arrived
//! (a confirmation dialog's), which `record stop` writes as an `ocr_targets[]` entry and as the
//! select operation's `expect_after.expect_identity` (`contracts/linear-steps.md`, "Reading the
//! choice back"). It is no mark of its step's page, which the step's other marks recognize.
//!
//! - **Where it stands** ([`identity_problem`]): the kernel admits the reading on a select step's one
//!   destination page alone, so the mark stands on the next step of the path, that step and the
//!   steps between required, the select not the last step beside an ending; it is neither a mark
//!   a click follows nor a located text, no gate of another kind (a click guard, a check's member,
//!   a mark another page reuses or forbids), not on the step that takes a loop's page (whose own
//!   marks are not generated), and the one mark that reads that select back. `record mark` refuses
//!   a mark it touches that does not stand there ([`mark_time_refusals`]), `record_mark_rejected`
//!   with the reason [`IDENTITY_OF_INVALID`] and the word `problem`; `record stop` and `record
//!   ready` find one that a later change moved out of place ([`stop_refusals`]).
//! - **What it reads** ([`identity_frames`], [`read_against`]): on every live frame of its step its
//!   target's text, mapped by the select's own identity declaration (one alias table, one distance
//!   and one confidence, as the kernel maps it), is the name the select pressed in the recording;
//!   a frame on which it is another name or none is [`IDENTITY_MISMATCH`], with the read text and
//!   the nearest name. Without an OCR model it is not evaluated, never passed.

use super::generate::effective_steps;
use super::looped::loop_page_taken;
use super::marks::{EvalFrame, MarkRejection, ocr_evaluator};
use super::model::{IdentityReadView, LabRecording, RecordedMark, RecordingStep, StepTransition};
use super::select::{SELF_TEST_ERROR, identity};
use super::steps::step_ref;
use super::store::{blocked, with_details};
use crate::LabOcr;
use actingcommand_contract::{CandidateFeature, LabError, LabResult, ocr_confidence_milli};
use actingcommand_recognition_pack::{CandidateIdentityDeclaration, TargetEvaluation};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The reason, inside `record_mark_rejected`, of a mark that reads a select's choice back and does
/// not stand where the kernel admits the reading; `problem` says why.
pub(crate) const IDENTITY_OF_INVALID: &str = "identity_of_invalid";
/// The reason, inside `record_mark_rejected` (and of `record_step_self_mismatch`), of such a mark
/// whose text on a live frame of its step maps to another name than the one the select pressed
/// (`identity_state` `different`, `observed_identity`) or to none (`unknown`), the kernel's words of
/// `selection_identity_mismatch`.
pub(crate) const IDENTITY_MISMATCH: &str = "identity_mismatch";

/// Why a mark that reads a select's choice back does not stand where the kernel admits the reading
/// (`problem` of [`IDENTITY_OF_INVALID`]), in the order the rules are judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdentityProblem {
    /// `identity_of` names no select step of the path.
    NotSelect,
    /// The mark's step is not the step a run meets right after the select step: it comes before
    /// it, or a required step stands between.
    NotNextStep,
    /// The kernel's `expect_identity_optional`: the mark's step is optional, or only optional steps
    /// stand between, so the select's tap may reach their pages or the run's skip target.
    Optional,
    /// The kernel's `expect_identity_ending`: the select's tap is the path's last and the recording
    /// holds an ending, a candidate beside the mark's page.
    Ending,
    /// The step's click follows the mark.
    Followed,
    /// The mark declares `locate`.
    WithLocate,
    /// The mark is another gate: the step's click guard (or the one its key keeps), a check's
    /// member, or a mark another page reuses or forbids.
    OtherGate,
    /// The mark's step takes a loop's page, whose own marks are not generated.
    OnLoopPage,
    /// Another mark, earlier on the path, reads the same select's choice back.
    SecondMark,
}

impl IdentityProblem {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::NotSelect => "not_select",
            Self::NotNextStep => "not_next_step",
            Self::Optional => "expect_identity_optional",
            Self::Ending => "expect_identity_ending",
            Self::Followed => "followed",
            Self::WithLocate => "with_locate",
            Self::OtherGate => "other_gate",
            Self::OnLoopPage => "on_loop_page",
            Self::SecondMark => "second_mark",
        }
    }
}

/// Whether the mark `id` is a gate of another kind on `recording`: the click guard of `holder`, its
/// step, or the guard its key keeps; a member of a check of any page; or a mark another step's
/// page, a page transition or an ending reuses, or a page forbids.
fn other_gate(recording: &LabRecording, holder: &RecordingStep, id: &str) -> bool {
    let named = |ids: &[String]| ids.iter().any(|name| name.as_str() == id);
    let guard = holder.click_guard.as_deref() == Some(id)
        || holder
            .key
            .as_ref()
            .and_then(|key| key.replaced_guard.as_deref())
            == Some(id);
    if guard {
        return true;
    }
    for step in recording.steps.iter().filter(|step| step.is_effective()) {
        let (moved, moved_reused) = match &step.transition {
            Some(StepTransition::Page { marks, reused, .. }) => {
                (marks.as_slice(), reused.as_slice())
            }
            _ => (&[][..], &[][..]),
        };
        if step
            .marks
            .iter()
            .chain(moved)
            .any(|mark| named(mark.check_members()))
            || named(moved_reused)
            || named(step.forbidden.as_slice())
            || (step.index != holder.index && named(step.reused.as_slice()))
        {
            return true;
        }
    }
    recording.endings.iter().any(|ending| {
        named(ending.reused.as_slice())
            || ending.marks.iter().any(|mark| named(mark.check_members()))
    })
}

/// Where the mark `mark` of the step `holder` (its serial number) reads a select's choice back on
/// `recording` as it stands: the first [`IdentityProblem`] it meets, with the steps it names
/// (`select_step`, `step`, and `between`, the steps that stand between, where they matter); `None`
/// when it stands where the kernel admits the reading, or when the mark reads nothing back.
pub(crate) fn identity_problem(
    recording: &LabRecording,
    holder: u32,
    mark: &RecordedMark,
) -> Option<(IdentityProblem, Value)> {
    let select_step = mark.identity_of?;
    let path = effective_steps(recording);
    let named = json!({"select_step": select_step, "step": holder});
    let Some(select_at) = path
        .iter()
        .position(|step| step.index == select_step && step.select.is_some())
    else {
        return Some((IdentityProblem::NotSelect, named));
    };
    let Some(holder_at) = path
        .iter()
        .position(|step| step.index == holder)
        .filter(|at| *at > select_at)
    else {
        return Some((IdentityProblem::NotNextStep, named));
    };
    let step = path[holder_at];
    let between = &path[select_at + 1..holder_at];
    if !between.is_empty() {
        let problem = if between.iter().all(|step| step.optional.is_some()) {
            IdentityProblem::Optional
        } else {
            IdentityProblem::NotNextStep
        };
        let mut detail = named;
        detail["between"] = json!(between.iter().map(|step| step.index).collect::<Vec<_>>());
        return Some((problem, detail));
    }
    let problem = if step.optional.is_some() {
        IdentityProblem::Optional
    } else if !recording.endings.is_empty() && holder_at + 1 == path.len() {
        IdentityProblem::Ending
    } else if step
        .click
        .as_ref()
        .and_then(|click| click.follow.as_ref())
        .is_some_and(|follow| follow.mark_id == mark.id)
    {
        IdentityProblem::Followed
    } else if mark.locates_text() {
        IdentityProblem::WithLocate
    } else if other_gate(recording, step, &mark.id) {
        IdentityProblem::OtherGate
    } else if loop_page_taken(recording).is_some_and(|(returning, _)| returning == holder) {
        IdentityProblem::OnLoopPage
    } else {
        // The first mark on the path that reads this select back is the one that stands.
        let first = path.iter().find_map(|reader| {
            reader
                .marks
                .iter()
                .find(|other| other.identity_of == Some(select_step))
                .map(|other| (reader.index, other.id.as_str()))
        });
        if first == Some((holder, mark.id.as_str())) {
            return None;
        }
        let mut detail = named;
        if let Some((_, first)) = first {
            detail["first_mark"] = json!(first);
        }
        return Some((IdentityProblem::SecondMark, detail));
    };
    Some((problem, named))
}

/// The refusal of the mark `mark` for `problem`, with what it names (`detail`).
fn misplaced(mark: &RecordedMark, problem: IdentityProblem, detail: Value) -> MarkRejection {
    let mut detail = detail;
    detail["problem"] = json!(problem.as_str());
    MarkRejection::new(&mark.id, IDENTITY_OF_INVALID, detail)
}

/// `record mark` on the step `target` (`recording` as the command leaves it): every mark that reads
/// a select's choice back and that the command touches, one of the step's own, one whose select is
/// the step, or one the step names (it reuses or forbids it, its click guard or click follows it, or
/// a check of it names it), refused where it does not stand ([`identity_problem`]).
pub(crate) fn mark_time_refusals(recording: &LabRecording, target: u32) -> Vec<MarkRejection> {
    let path = effective_steps(recording);
    let mut touched = BTreeSet::new();
    if let Some(step) = path.iter().find(|step| step.index == target) {
        touched.extend(step.reused.iter().cloned());
        touched.extend(step.forbidden.iter().cloned());
        touched.extend(step.click_guard.iter().cloned());
        touched.extend(
            step.click
                .as_ref()
                .and_then(|click| click.follow.as_ref())
                .map(|follow| follow.mark_id.clone()),
        );
        for mark in &step.marks {
            touched.extend(mark.check_members().iter().cloned());
        }
    }
    let mut refusals = Vec::new();
    for holder in &path {
        for mark in holder.marks.iter().filter(|mark| mark.reads_choice_back()) {
            let touches = holder.index == target
                || mark.identity_of == Some(target)
                || touched.contains(&mark.id);
            if !touches {
                continue;
            }
            if let Some((problem, detail)) = identity_problem(recording, holder.index, mark) {
                refusals.push(misplaced(mark, problem, detail));
            }
        }
    }
    refusals
}

/// [`mark_time_refusals`] of `record mark` on the step `target`, its own marks `own`, the marks it
/// reuses `reused` and those it forbids `forbidden` as the command leaves them, on `recording`
/// otherwise as it stands. A recording without a mark that reads a choice back is not copied.
pub(crate) fn proposed_refusals(
    recording: &LabRecording,
    target: u32,
    own: &[RecordedMark],
    reused: &[String],
    forbidden: &[String],
) -> Vec<MarkRejection> {
    let any = own.iter().any(RecordedMark::reads_choice_back)
        || recording
            .steps
            .iter()
            .any(|step| step.marks.iter().any(RecordedMark::reads_choice_back));
    if !any {
        return Vec::new();
    }
    let mut proposed = recording.clone();
    if let Some(step) = proposed.steps.iter_mut().find(|step| step.index == target) {
        step.marks = own.to_vec();
        step.reused = reused.to_vec();
        step.forbidden = forbidden.to_vec();
    }
    mark_time_refusals(&proposed, target)
}

/// `record stop`'s and `record ready`'s pre-check: every mark of an effective step that reads a
/// select's choice back and does not stand where the kernel admits the reading, as the step it
/// stands on (its serial number) and `record_mark_rejected` naming it with [`IDENTITY_OF_INVALID`]
/// and its `problem`, in path order.
pub(crate) fn stop_refusals(recording: &LabRecording) -> Vec<(u32, LabError)> {
    let mut refusals = Vec::new();
    for holder in effective_steps(recording) {
        for mark in holder.marks.iter().filter(|mark| mark.reads_choice_back()) {
            let Some((problem, detail)) = identity_problem(recording, holder.index, mark) else {
                continue;
            };
            let refusal = misplaced(mark, problem, detail);
            refusals.push((
                holder.index,
                with_details(
                    blocked(
                        "record_mark_rejected",
                        format!(
                            "mark '{}' of step {} reads the choice of step {} back and no longer \
                             stands where the kernel admits that reading ({}); take it off, or \
                             give the recording its shape back",
                            mark.id,
                            holder.index,
                            mark.identity_of.unwrap_or_default(),
                            problem.as_str()
                        ),
                    ),
                    json!({"step": holder.index, "marks": [refusal.to_json()]}),
                ),
            ));
        }
    }
    refusals
}

/// What one evaluation of a mark's target says against the select's pressed name `pressed`, the
/// target's text mapped by the select's identity declaration `declaration` as the kernel maps it
/// after the select's arrival: `None` when it is the pressed name; otherwise the refusal's detail,
/// `identity_state` `different` with `observed_identity`, or `unknown` (no known name, no text
/// read), with `expected_identity` and `read`, what the mapping says of the text (as read, its
/// confidence, its mark, why it names no key, the nearest name; `null` without a text).
pub(crate) fn read_against(
    declaration: &CandidateIdentityDeclaration,
    evaluation: &TargetEvaluation,
    pressed: &str,
) -> Option<Value> {
    let read = evaluation.ocr.as_deref();
    let mapped = read.map(|ocr| {
        let confidence = ocr_confidence_milli(ocr.confidence);
        (
            declaration.map_ocr(&ocr.text, confidence),
            declaration.read_ocr(&ocr.text, confidence),
        )
    });
    let reading = mapped
        .as_ref()
        .map_or(Value::Null, |(_, reading)| json!(reading));
    match mapped.map(|(feature, _)| feature) {
        Some(CandidateFeature::Identity { value, .. }) if value == pressed => None,
        Some(CandidateFeature::Identity { value, .. }) => Some(json!({
            "identity_state": "different",
            "expected_identity": pressed,
            "observed_identity": value,
            "read": reading
        })),
        _ => Some(json!({
            "identity_state": "unknown",
            "expected_identity": pressed,
            "read": reading
        })),
    }
}

/// The mark-time self-test of every mark of `own` that reads a select's choice back, on the live
/// frames `frames` of its step: its target evaluated by its own OCR target, as its self-test
/// evaluates it, and mapped by the identity declaration of the select it names on `recording`
/// ([`read_against`] with the select's pressed name). A frame on which it is not that name is
/// [`IDENTITY_MISMATCH`] (`frame_id`, `select_step`, the mapping's detail), an evaluation error
/// `self_test_error`. Without an OCR model nothing is evaluated and nothing refused: the mark's own
/// self-test is `not_evaluated`, never passed.
pub(crate) fn identity_frames(
    recording: &LabRecording,
    own: &[RecordedMark],
    frames: &[EvalFrame<'_>],
    ocr: &LabOcr,
) -> LabResult<Vec<MarkRejection>> {
    let Some(provider) = ocr.ocr_provider() else {
        return Ok(Vec::new());
    };
    let Some(first) = frames.first() else {
        return Ok(Vec::new());
    };
    let mut rejections = Vec::new();
    for mark in own {
        let Some(select_step) = mark.identity_of else {
            continue;
        };
        // A mark whose select is no select step was refused where it stands.
        let Some(spec) = step_ref(recording, select_step)
            .and_then(|step| step.select.as_ref())
            .map(|select| &select.declaration)
        else {
            continue;
        };
        let declaration = identity(spec);
        let pressed = spec.pressed_name();
        let evaluator = ocr_evaluator(mark, first.frame.size(), provider.clone())?;
        for eval in frames {
            match evaluator.evaluate_target(&eval.frame.scene, &mark.id) {
                Ok(evaluation) => {
                    if let Some(mut detail) = read_against(&declaration, &evaluation, pressed) {
                        detail["frame_id"] = json!(eval.id);
                        detail["select_step"] = json!(select_step);
                        rejections.push(MarkRejection::new(&mark.id, IDENTITY_MISMATCH, detail));
                    }
                }
                Err(error) => rejections.push(MarkRejection::new(
                    &mark.id,
                    SELF_TEST_ERROR,
                    json!({"frame_id": eval.id, "error": error.to_string()}),
                )),
            }
        }
    }
    Ok(rejections)
}

/// `record status` and `record review` on the select step `select_step`: the first mark on the
/// path that reads its choice back, with its step; `None` on every other step.
pub(crate) fn identity_read_of(
    recording: &LabRecording,
    select_step: &RecordingStep,
) -> Option<IdentityReadView> {
    select_step.select.as_ref()?;
    effective_steps(recording).into_iter().find_map(|step| {
        step.marks
            .iter()
            .find(|mark| mark.identity_of == Some(select_step.index))
            .map(|mark| IdentityReadView {
                mark_id: mark.id.clone(),
                step: step.index,
            })
    })
}
