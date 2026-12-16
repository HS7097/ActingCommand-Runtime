// SPDX-License-Identifier: AGPL-3.0-only

//! `record stop` package generation (Workflow #336 L4, frozen model section 4): the effective
//! steps numbered again 1..n, one page per step and per page transition, the `linear_steps`
//! task, control and resources documents, the guard of every click, and the timeouts with
//! their clamp warnings. Everything here is computed in memory; nothing is written.

use super::again::{AgainPlaces, again_holds};
use super::crosscheck::public_self_test;
use super::ending::{ending_page_id, ending_rule_refusals};
use super::fold::scan_not_selected;
use super::follow::{follow_invalid, located_page_problem};
use super::inserted::insert_before_invalid;
use super::key::key_invalid;
use super::looped::{LoopPlaces, loop_holds};
use super::marks::{reading_declaration, value_test_declaration, value_test_side_ocr};
use super::model::{
    ClickFollowForm, ClickGesture, LabRecording, MarkFamily, RecordDestination, RecordRect,
    RecordSize, RecordedFrame, RecordedKey, RecordedMark, RecordingAgain, RecordingDefaults,
    RecordingEnding, RecordingLoop, RecordingStep, ScanNumber, SelectConfirmSpec, SelectNameSpec,
    SelectSpec, SelfTest, SelfTestMargin, SelfTestStatus, StepClick, StepOptional, StepPresses,
    StepSelect, StepTransition,
};
use super::select::{empty_end_key, on_empty_key, select_invalid};
use super::steps::path_order;
use super::store::{blocked, invalid, with_details};
use crate::codes::{
    ClickFollowProblem, InsertBeforeProblem, KeyProblem, ReadyMissing, SelectProblem,
};
use actingcommand_contract::{
    LabError, LabResult, MAX_FACT_TTL_MS, MAX_GOAL_ORDERED_COUNT, MAX_PACK_CATALOG_TITLE_BYTES,
    ORDERED_VARIABLE_KEY_COLUMN, ORDERED_VARIABLE_RANK_COLUMN, ResourceReadingDeclaration,
    SEGMENTED_SWIPE_BRAKE_DISTANCE_PX, SEGMENTED_SWIPE_BRAKE_DURATION_MS,
    SEGMENTED_SWIPE_CORNER_HOLD_MS, SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS, TaskSchema,
    VARIABLE_FACT_KEY_PREFIX, package_id_names_one_path_segment,
};
use actingcommand_execution_kernel::{linear_main_interface, prerequisite_package_id_valid};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The largest task timeout and transition bound (`taskflow.rs`).
pub(crate) const MAX_TIMEOUT_MS: u64 = 1_800_000;
/// The largest control `step_timeout_ms`.
pub(crate) const MAX_STEP_TIMEOUT_MS: u64 = 60_000;
pub(crate) const DEFAULT_ARRIVAL_TIMEOUT_MS: u64 = 15_000;
pub(crate) const DEFAULT_APPLICATION_ARRIVAL_TIMEOUT_MS: u64 = 90_000;
/// The kernel's largest step count.
pub(crate) const MAX_EFFECT_STEPS: usize = 1_000;
const CLICK_POST_DELAY_MS: u64 = 200;
const APPLICATION_POST_DELAY_MS: u64 = 1_000;
const ARRIVAL_INTERVAL_MS: u64 = 500;
/// The margin of one application operation itself (R24 section 4.3).
const APPLICATION_MARGIN_MS: u64 = 10_000;
const TIMEOUT_MARGIN_MS: u64 = 10_000;
const CONTROL_SCHEMA: &str = "Lab-1y.control.v2";
/// The task schema the generator writes.
const TASK_SCHEMA: TaskSchema = TaskSchema::V0_9;

/// The settings of one `record stop`, resolved from its options and the recording.
#[derive(Debug, Clone)]
pub(crate) struct StopSettings {
    pub(crate) game: Option<String>,
    pub(crate) server: Option<String>,
    pub(crate) locale: Option<String>,
    pub(crate) package_id: Option<String>,
    pub(crate) requires: Option<String>,
    pub(crate) timeout_ms: Option<u64>,
    pub(crate) arrival_timeout_ms: u64,
    pub(crate) application_arrival_timeout_ms: u64,
}

/// One effective step with its package number and pages.
#[derive(Debug, Clone)]
pub(crate) struct PlanStep {
    pub(crate) number: u32,
    pub(crate) step: RecordingStep,
    /// `None` for the application entry step (`from:"any"`).
    pub(crate) page: Option<String>,
    /// The marks the step's page requires; #463 L2 fix 1: never the located-text mark its click
    /// follows, which is the click's guard only.
    pub(crate) required: Vec<String>,
    /// Workflow #390 LAB-2: the marks the step's page forbids (mark ids).
    pub(crate) forbidden: Vec<String>,
    /// Workflow #390 LAB-2: the own template mark that anchors the step's page; it is one of
    /// `required`.
    pub(crate) anchor: Option<String>,
    /// The page of a recognizable transition after this step's effect.
    pub(crate) transition_page: Option<String>,
    pub(crate) transition_required: Vec<String>,
}

impl PlanStep {
    pub(crate) fn is_entry(&self) -> bool {
        self.step.is_application_entry()
    }

    /// #506 T2: a press step a stopped recording inserted before a step: it presses on that step's
    /// page (its `page`, `required` and `forbidden` are that page's) and stays there.
    pub(crate) fn is_press(&self) -> bool {
        self.step.inserted_before.is_some()
    }

    /// A click, an application operation or (#463 KR-1) a key.
    pub(crate) fn has_effect(&self) -> bool {
        self.step.has_effect()
    }

    /// The live (not superseded) frames of the step: its primary frame and samples.
    pub(crate) fn live_frames(&self) -> Vec<&RecordedFrame> {
        self.step
            .frames
            .iter()
            .filter(|frame| !frame.superseded)
            .collect()
    }

    pub(crate) fn primary(&self) -> Option<&RecordedFrame> {
        self.step
            .frames
            .iter()
            .rev()
            .find(|frame| frame.role == "primary" && !frame.superseded)
    }

    /// The live frames of the step's page transition (`--to-transition` keeps the
    /// `superseded` flag of the frames it moves).
    pub(crate) fn transition_live_frames(&self) -> Vec<&RecordedFrame> {
        match &self.step.transition {
            Some(StepTransition::Page { frames, .. }) => {
                frames.iter().filter(|frame| !frame.superseded).collect()
            }
            _ => Vec::new(),
        }
    }

    pub(crate) fn window(&self) -> Option<(u64, u64)> {
        match &self.step.transition {
            Some(StepTransition::Window { min_ms, max_ms }) => Some((*min_ms, *max_ms)),
            _ => None,
        }
    }

    /// The settle of an optional step (Workflow #339); `None` for a required step.
    pub(crate) fn settle_ms(&self) -> Option<u64> {
        self.step
            .optional
            .as_ref()
            .map(|optional| optional.settle_ms)
    }

    /// The step's page; every step but the application entry step has one.
    pub(crate) fn page_id(&self) -> LabResult<&str> {
        self.page.as_deref().ok_or_else(|| {
            blocked(
                "record_step_frame_missing",
                format!("step {} has no page", self.step.index),
            )
        })
    }
}

/// A maximal run of consecutive optional steps (Workflow #339 section 3.1), as indices into
/// `Plan::steps`: the required step before it, its members in path order, and the step whose
/// page follows the run (its skip target N).
#[derive(Debug, Clone)]
pub(crate) struct OptionalRun {
    pub(crate) previous: usize,
    pub(crate) members: Vec<usize>,
    pub(crate) skip: usize,
}

impl OptionalRun {
    /// A run settles at most once, so it adds its largest settle (section 2.5).
    fn settle_ms(&self, steps: &[PlanStep]) -> u64 {
        self.members
            .iter()
            .filter_map(|&member| steps[member].settle_ms())
            .max()
            .unwrap_or(0)
    }
}

/// The runs of optional steps in path order. The pre-checks keep step 1 and the last step
/// required, so every run has a required step before it and a skip target after it.
fn optional_runs(steps: &[PlanStep]) -> LabResult<Vec<OptionalRun>> {
    let mut runs = Vec::new();
    let mut index = 0;
    while index < steps.len() {
        if steps[index].settle_ms().is_none() {
            index += 1;
            continue;
        }
        let start = index;
        while steps
            .get(index)
            .is_some_and(|step| step.settle_ms().is_some())
        {
            index += 1;
        }
        let previous = start
            .checked_sub(1)
            .filter(|_| index < steps.len())
            .ok_or_else(|| {
                invalid(
                    "validation_failed",
                    "a run of optional steps has no required step before or after it",
                )
            })?;
        runs.push(OptionalRun {
            previous,
            members: (start..index).collect(),
            skip: index,
        });
    }
    Ok(runs)
}

/// #463 R2: one ending of the recording with its package number (from 1, in the order the
/// recording took them), its page and the marks its page requires.
#[derive(Debug, Clone)]
pub(crate) struct PlanEnding {
    pub(crate) number: u32,
    pub(crate) ending: RecordingEnding,
    pub(crate) page: String,
    pub(crate) required: Vec<String>,
}

impl PlanEnding {
    /// Its live frames: the primary frame and the samples.
    pub(crate) fn live_frames(&self) -> Vec<&RecordedFrame> {
        self.ending.live_frames()
    }
}

/// #506 T3: the recording's loop as the package declares it: where it lies among the plan's steps
/// (the indexes of its first and last steps and of the step that takes the loop page) and the loop
/// as the recording declared it.
#[derive(Debug, Clone)]
pub(crate) struct PlanLoop {
    pub(crate) places: LoopPlaces,
    pub(crate) declared: RecordingLoop,
}

/// LINEAR-AGAIN: the recording's again as the package declares it: where its block lies among the
/// plan's steps (the indexes of its first and last steps) and the again as the recording declared
/// it, its given frames among it.
#[derive(Debug, Clone)]
pub(crate) struct PlanAgain {
    pub(crate) places: AgainPlaces,
    pub(crate) declared: RecordingAgain,
}

/// The package a recording generates, before it is encoded.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub(crate) record_id: String,
    pub(crate) task_id: String,
    pub(crate) game: String,
    pub(crate) server: String,
    pub(crate) locale: String,
    pub(crate) package_id: String,
    pub(crate) requires: Option<String>,
    pub(crate) size: RecordSize,
    pub(crate) defaults: RecordingDefaults,
    pub(crate) generated_at_unix_ms: u64,
    pub(crate) steps: Vec<PlanStep>,
    /// The runs of optional steps (Workflow #339), in path order.
    pub(crate) runs: Vec<OptionalRun>,
    /// Every emitted mark (own marks of the effective steps and their transitions), by id.
    pub(crate) marks: BTreeMap<String, RecordedMark>,
    /// The emitted mark ids in package order.
    pub(crate) emitted: Vec<String>,
    /// Workflow #390 LAB-2: each anchor mark and the page it anchors; the package declares it as
    /// that page's `anchors[]` entry, whose target is `page/<page>`.
    pub(crate) anchor_pages: BTreeMap<String, String>,
    pub(crate) width: usize,
    pub(crate) arrival_timeout_ms: u64,
    pub(crate) application_arrival_timeout_ms: u64,
    pub(crate) step_timeout_ms: u64,
    pub(crate) timeout_ms: u64,
    /// Warnings known before the self-checks: clamps, the requires prefix, stop targets.
    pub(crate) warnings: Vec<Value>,
    /// Steps with a click or application operation marked `needs_review`; #463 KR-1 fix round 1: a
    /// key step whose replaced press is marked so.
    pub(crate) needs_review: Vec<Value>,
    /// #463 R2: the recording's endings, in the order it took them.
    pub(crate) endings: Vec<PlanEnding>,
    /// #463 PRIV-3: the recording's destination: a local package's entry task marks it
    /// (`provenance.destination: "local"`), and a public recording's regression cases hold no pixel
    /// of a value reading (`cases::scene_regions`).
    pub(crate) destination: RecordDestination,
    /// #506 T3: the recording's loop, generated as the entry task's `loop`; `None` without one.
    pub(crate) step_loop: Option<PlanLoop>,
    /// LINEAR-AGAIN: the recording's again, generated as the entry task's `again`; `None` without
    /// one.
    pub(crate) again: Option<PlanAgain>,
}

impl Plan {
    /// #506 T3: whether the step at `index` is the step after the loop's last, which takes the loop
    /// page (its page, required and forbidden marks are the loop's first step's, whose rule that
    /// step writes).
    pub(crate) fn takes_loop_page(&self, index: usize) -> bool {
        self.step_loop
            .as_ref()
            .is_some_and(|looped| looped.places.returning == index)
    }

    /// #482 L1: whether `step` is the loop's first step, which opens each round, and its select's
    /// empty decision ends the loop, not the run, so that it declares no `on_empty`
    /// ([`super::select::ends_run_empty`]). LAB-SELECT-B: not where the loop declares
    /// `empty_ends_run`: that select's empty decision ends the run with its `on_empty` key.
    pub(crate) fn empty_ends_loop(&self, step: &PlanStep) -> bool {
        self.step_loop.as_ref().is_some_and(|looped| {
            !looped.declared.empty_ends_run()
                && self
                    .steps
                    .get(looped.places.first)
                    .is_some_and(|first| first.number == step.number)
        })
    }

    pub(crate) fn numbered(&self, number: u32) -> String {
        format!("{number:0width$}", width = self.width)
    }

    pub(crate) fn operation_id(&self, step: &PlanStep) -> String {
        let kind = if step.step.application.is_some() {
            "app"
        } else if step.step.key.is_some() {
            // #463 KR-1: a key step's operation.
            "key"
        } else if step.step.select.is_some() {
            // #463 R1: a select step's operation.
            "select"
        } else if step.is_press() {
            // #506 T2: a press step inserted before a step.
            "press"
        } else {
            "click"
        };
        format!("step_{}_{kind}", self.numbered(step.number))
    }

    /// #506 T2: the step on whose page the press step at `index` presses: the next step that is no
    /// press step.
    pub(crate) fn pressed_page_step(&self, index: usize) -> Option<&PlanStep> {
        self.steps
            .get(index + 1..)?
            .iter()
            .find(|step| !step.is_press())
    }

    /// #463 R1: the candidate layout of the select of `step`, `layout/step_ii`.
    pub(crate) fn select_layout_id(&self, step: &PlanStep) -> String {
        format!("layout/step_{}", self.numbered(step.number))
    }

    /// #463 R1: the OCR target that reads the name in slot `slot` of the select of `step`,
    /// `select/step_ii/slot_kk`.
    pub(crate) fn select_slot_target_id(&self, step: &PlanStep, slot: usize) -> String {
        format!("select/step_{}/slot_{slot:02}", self.numbered(step.number))
    }

    /// #463 R1: the policy document of the select of `step`, `policies/step_ii_select.json`
    /// below the task directory.
    pub(crate) fn select_policy_path(&self, step: &PlanStep) -> String {
        format!("policies/{}.json", self.operation_id(step))
    }

    /// LINEAR-IDENTITY: the mark that reads the choice of the select step `step` back, on the step
    /// after it (`identity_of`, its serial number); `None` for a step without a select or one whose
    /// choice no mark reads back. The pre-checks keep at most one, on the next step. Only the
    /// steps' own marks are looked at, as `record status` and the pre-checks look at them: a mark of
    /// a page transition or of an ending never reads a choice back.
    pub(crate) fn identity_mark_of(&self, step: &PlanStep) -> Option<&RecordedMark> {
        step.step.select.as_ref()?;
        self.steps
            .iter()
            .flat_map(|other| other.step.marks.iter())
            .find(|mark| mark.identity_of == Some(step.step.index))
    }

    /// #463 R1: the select steps of the package, in path order, with their selects.
    pub(crate) fn select_steps(&self) -> Vec<(&PlanStep, &StepSelect)> {
        self.steps
            .iter()
            .filter_map(|step| step.step.select.as_ref().map(|select| (step, select)))
            .collect()
    }

    /// The page the effect of step `index` (0-based) must reach: the next step's page.
    pub(crate) fn next_page(&self, index: usize) -> LabResult<&str> {
        self.steps
            .get(index + 1)
            .and_then(|step| step.page.as_deref())
            .ok_or_else(|| invalid("validation_failed", "a step after an effect has no page"))
    }

    /// The first page a run waits for after the effect of step `index`: the transition page,
    /// or the next step's page; with its required marks and (Workflow #390 LAB-2) the marks it
    /// forbids.
    pub(crate) fn gate(&self, index: usize) -> LabResult<(String, Vec<String>, Vec<String>)> {
        let step = &self.steps[index];
        if let Some(page) = &step.transition_page {
            return Ok((page.clone(), step.transition_required.clone(), Vec::new()));
        }
        let next = self
            .steps
            .get(index + 1)
            .ok_or_else(|| invalid("validation_failed", "a step after an effect is missing"))?;
        Ok((
            self.next_page(index)?.to_string(),
            next.required.clone(),
            next.forbidden.clone(),
        ))
    }

    pub(crate) fn effect_steps(&self) -> usize {
        self.steps.iter().filter(|step| step.has_effect()).count()
    }

    /// The run of optional steps that step `index` (0-based) comes right before.
    pub(crate) fn run_after(&self, index: usize) -> Option<&OptionalRun> {
        self.runs.iter().find(|run| run.previous == index)
    }

    /// The run of optional steps that step `index` (0-based) belongs to.
    pub(crate) fn run_of(&self, index: usize) -> Option<&OptionalRun> {
        self.runs.iter().find(|run| run.members.contains(&index))
    }

    pub(crate) fn has_application_step(&self) -> bool {
        self.steps
            .iter()
            .any(|step| step.step.application.is_some())
    }

    /// #463 R2: the steps after whose effect the run awaits the endings (`linear-steps.md`,
    /// "Endings": only at the path's end): the step before the last, and, when it belongs to a run
    /// of optional steps (which then ends the path), the step before that run and the run's
    /// members, in path order.
    pub(crate) fn ending_awaiting_steps(&self) -> Vec<&PlanStep> {
        let Some(last_effect) = self.steps.len().checked_sub(2) else {
            return Vec::new();
        };
        match self.run_of(last_effect) {
            Some(run) => std::iter::once(run.previous)
                .chain(run.members.iter().copied())
                .filter_map(|index| self.steps.get(index))
                .collect(),
            None => self.steps.get(last_effect).into_iter().collect(),
        }
    }

    /// Workflow #390 LAB-2: the target id the package gives mark `id`: `page/<page>` for the
    /// template that anchors a page, the mark id otherwise.
    pub(crate) fn target_id(&self, id: &str) -> String {
        match self.anchor_pages.get(id) {
            Some(page) => format!("page/{page}"),
            None => id.to_string(),
        }
    }

    pub(crate) fn mark(&self, id: &str) -> LabResult<&RecordedMark> {
        self.marks.get(id).ok_or_else(|| {
            with_details(
                blocked(
                    "record_mark_rejected",
                    format!("mark '{id}' is not a mark of an effective step"),
                ),
                json!({"marks": [{"id": id, "reason": "reuse_source_missing"}]}),
            )
        })
    }

    /// Whether the marks `required` of a page involve OCR: an OCR mark or (#411 Lab B-9) a value
    /// test, or a check with such a member.
    pub(crate) fn involves_ocr(&self, required: &[String]) -> LabResult<bool> {
        for id in required {
            let mark = self.mark(id)?;
            match mark.family {
                MarkFamily::Ocr | MarkFamily::ValueTest => return Ok(true),
                MarkFamily::Check => {
                    for member in mark.check_members() {
                        if matches!(
                            self.mark(member)?.family,
                            MarkFamily::Ocr | MarkFamily::ValueTest
                        ) {
                            return Ok(true);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(false)
    }

    /// #463 R2 fix 1: whether a page whose rule requires the marks `required` rests on OCR alone:
    /// it requires a mark, and every mark it requires reads OCR (an OCR mark or a value test, or a
    /// check whose members all do), so that without an OCR model none of them decides anything.
    pub(crate) fn rests_on_ocr(&self, required: &[String]) -> LabResult<bool> {
        let reads_ocr =
            |family: MarkFamily| matches!(family, MarkFamily::Ocr | MarkFamily::ValueTest);
        for id in required {
            let mark = self.mark(id)?;
            let alone = if mark.family == MarkFamily::Check {
                let members = mark.check_members();
                let mut all = !members.is_empty();
                for member in members {
                    all &= reads_ocr(self.mark(member)?.family);
                }
                all
            } else {
                reads_ocr(mark.family)
            };
            if !alone {
                return Ok(false);
            }
        }
        Ok(!required.is_empty())
    }

    /// The template marks whose crops the package carries, as `(mark id, asset path)`.
    pub(crate) fn template_assets(&self) -> Vec<(String, String)> {
        self.emitted
            .iter()
            .filter_map(|id| self.marks.get(id))
            .filter_map(|mark| {
                mark.crop
                    .as_ref()
                    .filter(|_| mark.family == MarkFamily::Template)
                    .map(|crop| (mark.id.clone(), crop.asset.clone()))
            })
            .collect()
    }

    pub(crate) fn task_dir(&self) -> String {
        format!("resources/operations/{}", self.task_id)
    }
}

/// The effective steps (neither dropped nor converted), by serial number; #463 R4: each step a
/// stopped recording inserted after the step it runs after (`path_order`).
pub(crate) fn effective_steps(recording: &LabRecording) -> Vec<&RecordingStep> {
    path_order(recording)
        .into_iter()
        .filter(|step| step.is_effective())
        .collect()
}

fn stop_blocked(code: &str, message: String, details: Value) -> LabError {
    with_details(blocked(code, message), details)
}

/// #463 S2-1: where `record stop` points its refusal of a recording that fails a pre-check.
const READY_HINT: &str = "record ready";

/// #463 S2-1 (`contracts/lab-recording.md`, "What a recording still lacks: `record ready`"): one
/// pre-check of `record stop` that the recording fails: its word, the step it names (its serial
/// number and its number in the package; `None` for an item of the whole recording) and the refusal
/// `record stop` answers for it. Fix round 2: `outcome_key`, the ending a failed pre-check of an
/// ending is about where its refusal does not name it (`ending_mark_missing`).
#[derive(Debug, Clone)]
pub(crate) struct Lack {
    pub(crate) what: ReadyMissing,
    pub(crate) step: Option<(u32, u32)>,
    pub(crate) error: LabError,
    pub(crate) outcome_key: Option<String>,
}

/// #463 S2-1: what the pre-checks found: the plan when the recording passes every one, otherwise
/// every pre-check it fails, in the order the generator checks them (never none).
pub(crate) enum Survey {
    Planned(Box<Plan>),
    Lacking(Vec<Lack>),
}

/// #463 S2-1: the pre-checks the recording fails, as the generator meets them.
#[derive(Default)]
struct Lacks(Vec<Lack>);

impl Lacks {
    fn push(&mut self, what: ReadyMissing, step: Option<(u32, u32)>, error: LabError) {
        self.0.push(Lack {
            what,
            step,
            error,
            outcome_key: None,
        });
    }

    /// Fix round 2: a failed pre-check of the ending `outcome_key` whose refusal does not name it.
    fn push_ending(&mut self, what: ReadyMissing, outcome_key: &str, error: LabError) {
        self.0.push(Lack {
            what,
            step: None,
            error,
            outcome_key: Some(outcome_key.to_string()),
        });
    }

    /// A refusal that is no pre-check of the recording (an option of `record stop` out of its
    /// form): the answer when the recording failed no pre-check before it, which is where the
    /// generator meets it; otherwise the failed pre-checks are the answer, the first of them the
    /// refusal the generator met first. Fix round 2: in that case the option is passed over and
    /// the generator goes on, so that every pre-check the recording fails is collected
    /// (`missing_total` counted only those before the option).
    fn or_refusal(&self, error: LabError) -> LabResult<()> {
        if self.0.is_empty() {
            Err(error)
        } else {
            Ok(())
        }
    }
}

/// #463 S2-1: the serial number of the effective step `step` at `position` (from 0) and its number
/// in the package.
fn numbered_step(position: usize, step: &RecordingStep) -> Option<(u32, u32)> {
    Some((step.index, u32::try_from(position + 1).unwrap_or(u32::MAX)))
}

/// #463 S2-1: the serial number of the package step `step` and its number in the package.
fn plan_step_number(step: &PlanStep) -> Option<(u32, u32)> {
    Some((step.step.index, step.number))
}

/// Workflow #339 section 2.5: where an optional step cannot be. Step 1 is the only page the
/// entry gate checks, every run ends on the last step, an optional application step would be a
/// conditional restart, and a launch or restart is complete only on the main interface (R25),
/// which every run must therefore reach. #463 S2-1: every step in such a place is a failed
/// pre-check, in that order; the last rule needs the game, and without it waits for it.
fn optional_positions(steps: &[PlanStep], game: Option<&str>, lacks: &mut Lacks) {
    let mut refused = |what: ReadyMissing, code: &str, step: &PlanStep, message: String| {
        lacks.push(
            what,
            plan_step_number(step),
            stop_blocked(
                code,
                message,
                json!({"step": step.step.index, "artifact_step": step.number}),
            ),
        );
    };
    if let Some(first) = steps.first().filter(|step| step.settle_ms().is_some()) {
        refused(
            ReadyMissing::OptionalFirstStep,
            "record_optional_first_step",
            first,
            format!(
                "step {} is optional but is the first step of the package: the package starts \
                 from its page and a run checks only that page before its first effect; clear it \
                 with `record mark --step {} --not-optional` or record from one screen earlier",
                first.step.index, first.step.index
            ),
        );
    }
    if let Some(last) = steps.last().filter(|step| step.settle_ms().is_some()) {
        refused(
            ReadyMissing::OptionalFinalStep,
            "record_optional_final_step",
            last,
            format!(
                "the last step {} is optional: the package ends on its page, which every run must \
                 reach; clear it with `record mark --step {} --not-optional`",
                last.step.index, last.step.index
            ),
        );
    }
    for step in steps
        .iter()
        .filter(|step| step.settle_ms().is_some() && step.step.application.is_some())
    {
        refused(
            ReadyMissing::OptionalApplication,
            "record_optional_application",
            step,
            format!(
                "step {} is optional and has an application operation: an application step \
                 cannot be optional (there is no conditional restart); clear it with `record \
                 mark --step {} --not-optional`",
                step.step.index, step.step.index
            ),
        );
    }
    if let Some(game) = game
        && let Some(start) = steps.iter().rposition(|step| {
            step.step.application.as_ref().is_some_and(|application| {
                matches!(application.action.as_str(), "launch" | "restart")
            })
        })
        && let Some(home) = steps[start + 1..].iter().find(|step| {
            step.page
                .as_deref()
                .is_some_and(|page| linear_main_interface(game, page))
        })
        && home.settle_ms().is_some()
    {
        refused(
            ReadyMissing::OptionalRestartHome,
            "record_optional_restart_segment_end",
            home,
            format!(
                "step {} ({}) is the main interface after the last launch or restart and is \
                 optional: a launch or restart is complete only on the main interface, which \
                 every run must reach; mark the screens before it optional and clear it with \
                 `record mark --step {} --not-optional`",
                home.step.index,
                home.page.as_deref().unwrap_or_default(),
                home.step.index
            ),
        );
    }
}

/// #463 R1: the rules every select step of the package keeps, as `record mark` checks them: it is
/// not optional and its click declares no retry, gesture or follow; its `on_empty` key is neither
/// the usual ending's nor another select step's, and its wanted value's name is its own. Each is
/// `record_select_invalid` with its word. #463 S2-1: every rule a select step breaks is a failed
/// pre-check, by step and in that order. #482 L1: the select of the step at `opening`, which opens
/// each round of the loop and whose empty decision ends it (LAB-SELECT-B: none where the loop
/// declares `empty_ends_run`), declares no `on_empty`, so its key keeps none of these rules.
fn select_rules(steps: &[PlanStep], task_id: &str, opening: Option<usize>, lacks: &mut Lacks) {
    let done = done_key(task_id);
    let mut keys = BTreeMap::new();
    let mut wanted = BTreeMap::new();
    for (position, step) in steps.iter().enumerate() {
        let Some(select) = &step.step.select else {
            continue;
        };
        let index = step.step.index;
        let at = plan_step_number(step);
        let mut refuse = |what: ReadyMissing, problem: SelectProblem, message: String| {
            lacks.push(what, at, select_invalid(Some(index), problem, message));
        };
        if step.step.optional.is_some() {
            refuse(
                ReadyMissing::SelectOptional,
                SelectProblem::OnOptionalStep,
                format!(
                    "step {index} selects in a list and is optional; a select step's page is its \
                     list"
                ),
            );
        }
        if let Some(click) = &step.step.click {
            if click.retry.is_some() {
                refuse(
                    ReadyMissing::SelectRetry,
                    SelectProblem::WithRetry,
                    format!("step {index} selects in a list and its click declares a retry"),
                );
            }
            if click.gesture.is_some() {
                refuse(
                    ReadyMissing::SelectGesture,
                    SelectProblem::WithGesture,
                    format!("step {index} selects in a list and its click declares a gesture"),
                );
            }
            if click.follow.is_some() {
                refuse(
                    ReadyMissing::SelectFollow,
                    SelectProblem::WithFollow,
                    format!("step {index} selects in a list and its click follows a mark"),
                );
            }
        }
        // #463 S2-9b: a select that declares no `on_empty` has no key to keep these rules.
        if let Some(key) = empty_end_key(task_id, &select.declaration, opening == Some(position)) {
            if key == done {
                refuse(
                    ReadyMissing::SelectKeyReserved,
                    SelectProblem::OnEmptyKeyReserved,
                    format!("the on_empty key '{key}' of step {index} is the usual ending's key"),
                );
            } else if let Some(other) = keys.insert(key.clone(), index) {
                refuse(
                    ReadyMissing::SelectKeyTaken,
                    SelectProblem::OnEmptyKeyTaken,
                    format!("the on_empty key '{key}' of step {index} is also step {other}'s"),
                );
            }
        }
        let name = select.declaration.wanted.name.clone();
        if let Some(other) = wanted.insert(name.clone(), index) {
            refuse(
                ReadyMissing::SelectWantedTaken,
                SelectProblem::WantedNameTaken,
                format!("the wanted name '{name}' of step {index} is also step {other}'s"),
            );
        }
    }
}

/// #463 S2-6 (`contracts/lab-recording.md`, "Marking a choice first"): every step of the package
/// marked as holding a choice that no select refines yet is a failed pre-check
/// (`select_unrefined`; `record_select_invalid` with `choice_not_refined`), by step: a marked choice
/// knows no names yet, and a package never presses by position where a name can be read.
fn unrefined_choices(steps: &[PlanStep], lacks: &mut Lacks) {
    for step in steps
        .iter()
        .filter(|step| step.step.choice.is_some() && step.step.select.is_none())
    {
        let index = step.step.index;
        lacks.push(
            ReadyMissing::SelectUnrefined,
            plan_step_number(step),
            select_invalid(
                Some(index),
                SelectProblem::ChoiceNotRefined,
                format!(
                    "step {index} is marked as holding a choice and no select refines it yet: a \
                     marked choice knows no names, and a package never presses by position; \
                     refine it with `record mark --step {index}` and its select (slots, read, \
                     names, match, wanted), or take the mark off with choice false; nothing was \
                     written"
                ),
            ),
        );
    }
}

/// #463 S2-8' (`contracts/lab-recording.md`, "Folding swipes into a scrolling search"): every step
/// of the package whose recorded swipes are folded into its scrolling search is a failed pre-check
/// (`scan_without_select`; `record_scan_invalid` with `scan_not_selected`), by step: the fold
/// stands for a scrolling select, which this build does not declare, so no package is made of a
/// recording with a fold yet. The folded swipes are no effective steps and have no page here.
fn unselected_scans(steps: &[PlanStep], lacks: &mut Lacks) {
    for step in steps {
        // #463 S2-9a: a fold that a scrolling select reads is generated.
        if let Some(fold) = &step.step.scan_fold
            && !super::scan::scrolls(&step.step)
        {
            lacks.push(
                ReadyMissing::ScanWithoutSelect,
                plan_step_number(step),
                scan_not_selected(step.step.index, fold),
            );
        }
    }
}

/// #463 S2-9a (`contracts/lab-recording.md`, "A scrolling choice: reading the list to its end"):
/// every scrolling select of the package that reads its list to its end and declares no end mark
/// is a failed pre-check (`scan_end_not_recorded`; `record_scan_invalid` with
/// `end_not_recorded`), by step: the demonstration never reached the list's end, and the scan
/// would have no end to stop at.
fn unrecorded_scan_ends(steps: &[PlanStep], lacks: &mut Lacks) {
    for step in steps {
        if let Some(refusal) = super::scan::end_not_recorded(&step.step) {
            lacks.push(
                ReadyMissing::ScanEndNotRecorded,
                plan_step_number(step),
                refusal,
            );
        }
    }
}

/// #463 KR-1 (`contracts/lab-recording.md`, "Key steps"): every step of the package that presses a
/// key and gets no guard is a failed pre-check (`key_guard_missing`; `record_key_invalid` with
/// `guard_missing`), by step. Fix round 1 (the coordinator's ruling on the review's answer 1): a
/// key step is guarded by the rule a click step is ([`page_guard`], the one [`guard_target`]
/// writes for a step whose click follows no mark): the guard it names, else its page's first
/// template, colour or colour digest, or check mark. A click step whose page gives none is pressed
/// as a trusted coordinate; a key has no coordinate to trust, so only then is a key step listed
/// here. The judgement reads what the generator will write, so that a named guard it passes over
/// (no mark the page requires, a member of an `any_of` check) is never met first at admission. A
/// mark the page names that no effective step has is a failed pre-check of its own
/// (`reused_mark_missing`); the guard is looked for among the others.
fn key_guards(steps: &[PlanStep], marks: &BTreeMap<String, RecordedMark>, lacks: &mut Lacks) {
    for step in steps.iter().filter(|step| step.step.key.is_some()) {
        let required = step
            .required
            .iter()
            .filter_map(|id| marks.get(id))
            .collect::<Vec<_>>();
        if page_guard(&required, &step.step).is_none() {
            lacks.push(
                ReadyMissing::KeyGuardMissing,
                plan_step_number(step),
                key_guard_missing(step),
            );
        }
    }
}

/// #463 KR-1: `record_key_invalid` with `guard_missing` for the key step `step`, whose page gives
/// it no guard ([`key_guards`]).
fn key_guard_missing(step: &PlanStep) -> LabError {
    let index = step.step.index;
    key_invalid(
        KeyProblem::GuardMissing,
        Some(index),
        format!(
            "step {index} presses a key and gets no guard: a key step is guarded by the click \
             guard it names, else by the first template, color, color digest or check mark its \
             page requires, and its page requires none of these (only text or value-test marks) \
             and it names none the page requires; a key has no coordinate to trust: add such a \
             mark to its page (`record mark --step {index} --template <id>=x,y,w,h`), or name a \
             value-test mark of its page with --click-guard; nothing was written"
        ),
        json!({"artifact_step": step.number}),
    )
}

/// The key of the usual ending, `<task_id>_done`.
pub(crate) fn done_key(task_id: &str) -> String {
    format!("{task_id}_done")
}

/// A timeout given on the command line must lie in 1..=1800000 (`validation_failed`, exit 2).
pub(crate) fn validate_timeout_option(name: &str, value: Option<u64>) -> LabResult<()> {
    if value.is_some_and(|value| !(1..=MAX_TIMEOUT_MS).contains(&value)) {
        return Err(with_details(
            invalid(
                "validation_failed",
                format!("{name} must be in 1..={MAX_TIMEOUT_MS}"),
            ),
            json!({"option": name, "value": value, "max": MAX_TIMEOUT_MS}),
        ));
    }
    Ok(())
}

fn requires_invalid(requires: &str, reason: &str, message: String) -> LabError {
    with_details(
        invalid("record_requires_invalid", message),
        json!({"requires": requires, "reason": reason}),
    )
}

/// The marks of a page: own marks then reused ids, without the members of its `any_of`
/// checks (a member of an `any_of` check is not required on its own).
pub(crate) fn required_ids(
    own: &[RecordedMark],
    reused: &[String],
    marks: &BTreeMap<String, RecordedMark>,
) -> Vec<String> {
    let ids = own
        .iter()
        .map(|mark| mark.id.clone())
        .chain(reused.iter().cloned())
        .collect::<Vec<_>>();
    let any_of_members = ids
        .iter()
        .filter_map(|id| marks.get(id))
        .filter_map(|mark| mark.any_of.as_ref())
        .flatten()
        .cloned()
        .collect::<BTreeSet<_>>();
    ids.into_iter()
        .filter(|id| !any_of_members.contains(id))
        .collect()
}

/// The marks a step's page requires in the package: [`required_ids`] of its own and reused marks,
/// without (#463 L2 fix 1) the located-text mark its click follows, which is the click's guard
/// and target and no mark of the page. `marks` holds every mark the page names. #463 R1 fix 1:
/// the mark-time check that no other step's page passes on a select's frames reads it too.
/// LINEAR-IDENTITY: nor a mark of the step that reads a select's choice back, which the select's
/// operation reads after its arrival (`expect_identity`).
pub(crate) fn page_required(
    step: &RecordingStep,
    marks: &BTreeMap<String, RecordedMark>,
) -> Vec<String> {
    let followed_text = step
        .click
        .as_ref()
        .and_then(|click| click.follow.as_ref())
        .map(|follow| follow.mark_id.as_str())
        .filter(|id| marks.get(*id).is_some_and(RecordedMark::locates_text));
    let reads_back = |id: &str| {
        step.marks
            .iter()
            .any(|mark| mark.id == id && mark.reads_choice_back())
    };
    required_ids(&step.marks, &step.reused, marks)
        .into_iter()
        .filter(|id| Some(id.as_str()) != followed_text && !reads_back(id.as_str()))
        .collect()
}

/// Section 4.1 pre-checks (with the R24 and R25 rules), section 4.2 pages and the timeouts of
/// section 4.3. Any refusal leaves the recording unchanged. #463 S2-1: a recording that fails a
/// pre-check is refused with the first one the generator meets, as before, its details adding how
/// many it fails (`missing_total`) and where they are all listed (`hint`, `record ready`).
pub(crate) fn plan(recording: &LabRecording, settings: &StopSettings) -> LabResult<Plan> {
    match survey(recording, settings)? {
        Survey::Planned(plan) => Ok(*plan),
        Survey::Lacking(lacks) => Err(first_lack(lacks)),
    }
}

/// #463 S2-1: the refusal `record stop` answers for the failed pre-checks `lacks`: the first the
/// generator met, with `details.missing_total` and `details.hint`.
fn first_lack(lacks: Vec<Lack>) -> LabError {
    let total = lacks.len();
    let Some(first) = lacks.into_iter().next() else {
        return invalid("validation_failed", "no failed pre-check was given");
    };
    let mut details = match first.error.details.clone() {
        Some(Value::Object(details)) => details,
        Some(other) => {
            let mut details = Map::new();
            details.insert("cause".to_string(), other);
            details
        }
        None => Map::new(),
    };
    details.insert("missing_total".to_string(), json!(total));
    details.insert("hint".to_string(), json!(READY_HINT));
    first.error.with_details(Value::Object(details))
}

/// #463 S2-1: the pre-checks of [`plan`], each collected where it fails, so that the generator
/// goes on to the next: the plan when the recording passes all of them, otherwise every one it
/// fails. A check that needs what a failed one did not give waits for it: the package's id and the
/// main-interface rules need the game (and the id the server), and nothing after the pre-checks
/// runs once one failed. A refusal that is no pre-check of the recording (a `record stop` option
/// out of its form) ends the survey where the generator meets it when no pre-check failed before
/// it, and is passed over when one did (`Lacks::or_refusal`, fix round 2).
pub(crate) fn survey(recording: &LabRecording, settings: &StopSettings) -> LabResult<Survey> {
    validate_timeout_option("--timeout-ms", settings.timeout_ms)?;
    let effective = effective_steps(recording);
    let n = effective.len();
    let mut lacks = Lacks::default();
    if n < 2 {
        lacks.push(
            ReadyMissing::TooFewSteps,
            None,
            stop_blocked(
                "record_no_steps",
                format!(
                    "the recording has {n} effective step(s); a package needs at least two: a \
                     screen with its effect and the screen it arrives at"
                ),
                json!({"effective_steps": n}),
            ),
        );
    }
    for (position, step) in effective.iter().enumerate() {
        if position > 0 && step.is_application_entry() {
            lacks.push(
                ReadyMissing::ApplicationEntryNotFirst,
                numbered_step(position, step),
                stop_blocked(
                    "record_application_entry_not_first",
                    format!(
                        "step {} is an application entry step (no frame) but not the first \
                         effective step",
                        step.index
                    ),
                    json!({"step": step.index}),
                ),
            );
        }
    }
    for (position, step) in effective.iter().enumerate() {
        // #463 KR-1: a key is an effect too.
        let effect = step.has_effect();
        let number = position + 1;
        if number < n && !effect {
            lacks.push(
                ReadyMissing::EffectMissing,
                numbered_step(position, step),
                stop_blocked(
                    "record_step_click_missing",
                    format!(
                        "step {} (package step {number}) has no effect: every step before the \
                         last needs a click or an application operation; if it shows a loading \
                         screen, turn it into a transition with `record mark --to-transition {}`",
                        step.index, step.index
                    ),
                    json!({"step": step.index, "artifact_step": number}),
                ),
            );
        }
        if number == n && effect {
            lacks.push(
                ReadyMissing::FinalHasEffect,
                numbered_step(position, step),
                stop_blocked(
                    "record_final_step_has_click",
                    format!(
                        "the last step {} has an effect; the last step only recognizes the screen \
                         the package arrives at: capture and mark the screen after its effect",
                        step.index
                    ),
                    json!({"step": step.index, "artifact_step": number}),
                ),
            );
        }
    }
    for (position, step) in effective.iter().enumerate() {
        // LINEAR-IDENTITY: a mark that reads a select's choice back recognizes no page.
        if !step.is_application_entry()
            && step.marks.iter().all(RecordedMark::reads_choice_back)
            && step.reused.is_empty()
        {
            lacks.push(
                ReadyMissing::PageRecognition,
                numbered_step(position, step),
                stop_blocked(
                    "record_step_without_recognition",
                    format!("step {} has no recognition mark", step.index),
                    json!({"step": step.index}),
                ),
            );
        }
        if let Some(StepTransition::Page { marks, reused, .. }) = &step.transition
            && marks.is_empty()
            && reused.is_empty()
        {
            lacks.push(
                ReadyMissing::TransitionRecognition,
                numbered_step(position, step),
                stop_blocked(
                    "record_step_without_recognition",
                    format!(
                        "the page transition of step {} has no recognition mark",
                        step.index
                    ),
                    json!({"step": step.index, "transition": "page"}),
                ),
            );
        }
    }
    let effect_steps = n.saturating_sub(1);
    if effect_steps > MAX_EFFECT_STEPS {
        lacks.push(
            ReadyMissing::TooManyEffects,
            None,
            stop_blocked(
                "record_too_many_steps",
                format!(
                    "the recording has {effect_steps} steps with an effect; a package has at most \
                     {MAX_EFFECT_STEPS}"
                ),
                json!({"effect_steps": effect_steps, "max": MAX_EFFECT_STEPS}),
            ),
        );
    }
    // One refusal names every part that is missing; each part is a failed pre-check of its own.
    let absent = [
        (ReadyMissing::Game, "game", settings.game.is_none()),
        (ReadyMissing::Server, "server", settings.server.is_none()),
        (ReadyMissing::Locale, "locale", settings.locale.is_none()),
    ]
    .into_iter()
    .filter(|(_, _, absent)| *absent)
    .map(|(what, name, _)| (what, name))
    .collect::<Vec<_>>();
    if !absent.is_empty() {
        let missing = absent.iter().map(|(_, name)| *name).collect::<Vec<_>>();
        let refusal = with_details(
            invalid(
                "record_locale_missing",
                format!(
                    "the package needs its game, server and locale; missing: {}; give them on \
                     record start or record stop (--game, --server, --locale) to build with \
                     them, or to record ready to check with them (it writes them nowhere)",
                    missing.join(", ")
                ),
            ),
            json!({"missing": missing}),
        );
        for (what, _) in &absent {
            lacks.push(*what, None, refusal.clone());
        }
    }
    let game = settings.game.as_deref();
    let package_id = match (game, settings.server.as_deref()) {
        (Some(game), Some(server)) => {
            let package_id = settings
                .package_id
                .clone()
                .unwrap_or_else(|| format!("{game}.{server}.{}", recording.task_id));
            // Workflow #336 PKG-S5 (D9): the package is written as `<package_id>.<ext>`, so its id
            // is one path segment.
            if !prerequisite_package_id_valid(&package_id)
                || !package_id_names_one_path_segment(&package_id)
            {
                lacks.or_refusal(with_details(
                    invalid(
                        "validation_failed",
                        "--package-id must be non-empty, at most 256 bytes, without control \
                         characters and usable as a file name (one path segment)",
                    ),
                    json!({"package_id": package_id}),
                ))?;
            }
            Some(package_id)
        }
        _ => None,
    };
    let mut warnings = Vec::new();
    if let Some(requires) = &settings.requires {
        if !prerequisite_package_id_valid(requires) {
            lacks.or_refusal(requires_invalid(
                requires,
                "prerequisite_id_invalid",
                "--requires must be non-empty, at most 256 bytes and without control characters"
                    .to_string(),
            ))?;
        }
        if let Some(package_id) = &package_id
            && requires == package_id
        {
            lacks.or_refusal(requires_invalid(
                requires,
                "prerequisite_self",
                format!("--requires names this package itself ({package_id})"),
            ))?;
        }
        if effective
            .first()
            .is_some_and(|step| step.is_application_entry())
        {
            lacks.or_refusal(requires_invalid(
                requires,
                "application_entry",
                "the first step is an application entry step: it recognizes nothing before its \
                 operation, so there is no first step a prerequisite package could lead to"
                    .to_string(),
            ))?;
        }
        if let (Some(game), Some(server)) = (game, settings.server.as_deref()) {
            let prefix = format!("{game}.{server}.");
            if !requires.starts_with(&prefix) {
                warnings.push(json!({
                    "code": "requires_prefix_mismatch",
                    "requires": requires,
                    "expected_prefix": prefix,
                    "message": format!(
                        "--requires {requires} does not start with {prefix}: a prerequisite \
                         package runs on the same game and server"
                    )
                }));
            }
        }
    }
    // #506 T2: a press step presses on the page of the step it was inserted before, which must be
    // the next step on the path that is no press step; one whose step is no longer there generates
    // no package.
    for (position, step) in effective.iter().enumerate() {
        let Some(before) = step.inserted_before else {
            continue;
        };
        let next = effective[position + 1..]
            .iter()
            .find(|other| other.inserted_before.is_none());
        if next.map(|other| other.index) != Some(before) {
            lacks.or_refusal(insert_before_invalid(
                InsertBeforeProblem::StepUnknown,
                Some(before),
                format!(
                    "the press step {} was inserted before step {before}, which is no longer the \
                     next step on the path; give it up with record mark --remove-inserted {}; \
                     nothing was written",
                    step.index, step.index
                ),
                json!({"press_step": step.index}),
            ))?;
        }
    }
    // #506 T3: the recording's loop holds on its path as it stands (the rules of the kernel's loop
    // admission the recording decides, and no own mark of the step that takes the loop page named
    // elsewhere); one that no longer holds generates no package.
    let mut looped = None;
    if let Some(declared) = &recording.step_loop {
        match loop_holds(recording, &effective, declared) {
            Ok(places) => looped = Some(places),
            Err(error) => lacks.or_refusal(error)?,
        }
    }
    // LINEAR-AGAIN: so does the recording's again (the rules of the kernel's admission the
    // recording decides); one that no longer holds generates no package.
    let mut again_places = None;
    if let Some(declared) = &recording.again {
        match again_holds(recording, &effective, declared) {
            Ok(places) => again_places = Some(places),
            Err(error) => lacks.or_refusal(error)?,
        }
    }
    let returning_index = looped.map(|places| effective[places.returning].index);
    for (position, pair) in effective.windows(2).enumerate() {
        let after_stop = pair[0]
            .application
            .as_ref()
            .is_some_and(|application| application.action == "stop");
        // #463 KR-1: a key is an input, refused after a stop as a click is.
        let next_invalid = pair[1].click.is_some()
            || pair[1].key.is_some()
            || pair[1]
                .application
                .as_ref()
                .is_some_and(|application| application.action == "stop");
        if after_stop && next_invalid {
            lacks.push(
                ReadyMissing::EffectAfterStop,
                numbered_step(position, pair[0]),
                stop_blocked(
                    "record_step_after_stop_invalid",
                    format!(
                        "step {} stops the application, so the effect of step {} can only be a \
                         launch or a restart: the foreground gate refuses every pointer input \
                         while the assigned application is not in the foreground",
                        pair[0].index, pair[1].index
                    ),
                    json!({"step": pair[0].index, "next_step": pair[1].index}),
                ),
            );
        }
    }

    // Section 4.2: pages, numbered to one width (at least two digits).
    let width = n.to_string().len().max(2);
    let numbered = |number: usize| format!("{number:0width$}");
    let mut marks = BTreeMap::new();
    let mut emitted = Vec::new();
    // #506 T3: the step that takes the loop page generates none of its own marks.
    for step in effective
        .iter()
        .filter(|step| Some(step.index) != returning_index)
    {
        for mark in &step.marks {
            emitted.push(mark.id.clone());
            marks.insert(mark.id.clone(), mark.clone());
        }
    }
    for step in &effective {
        if let Some(StepTransition::Page {
            marks: transition_marks,
            ..
        }) = &step.transition
        {
            for mark in transition_marks {
                emitted.push(mark.id.clone());
                marks.insert(mark.id.clone(), mark.clone());
            }
        }
    }
    // #463 R2: the endings' own marks, after the steps' and the transitions'.
    for mark in recording
        .endings
        .iter()
        .flat_map(|ending| ending.marks.iter())
    {
        emitted.push(mark.id.clone());
        marks.insert(mark.id.clone(), mark.clone());
    }
    let mut steps: Vec<PlanStep> = Vec::with_capacity(n);
    for (position, step) in effective.iter().enumerate() {
        let number = position + 1;
        let at = numbered_step(position, step);
        // #506 T3: the step after the loop's last takes the loop page, as a press step takes the
        // page it presses on: the name, the marks it requires and those it forbids of the loop's
        // first step, which comes before it and whose own marks were checked there. Its own marks,
        // the marks it reuses or forbids and its anchor name no page of the package.
        let loop_page = looped
            .filter(|places| places.returning == position)
            .and_then(|places| steps.get(places.first))
            .map(|first| {
                (
                    first.page.clone(),
                    first.required.clone(),
                    first.forbidden.clone(),
                )
            });
        // #506 T2: a press step has no page of its own; it takes the next step's below.
        let page = (!step.is_application_entry() && step.inserted_before.is_none()).then(|| {
            match &step.page {
                Some(name) => format!("step_{}_{name}", numbered(number)),
                None => format!("step_{}", numbered(number)),
            }
        });
        // #463 L2 fix 1: the located-text mark a click follows is the click's guard and target,
        // and no mark of the step's page, which its other marks recognize.
        let required = page_required(step, &marks);
        let (transition_page, transition_required) = match &step.transition {
            Some(StepTransition::Page {
                marks: transition_marks,
                reused,
                ..
            }) => (
                Some(format!("transition_{}", numbered(number))),
                required_ids(transition_marks, reused, &marks),
            ),
            _ => (None, Vec::new()),
        };
        let own_required: &[String] = if loop_page.is_some() { &[] } else { &required };
        let own_forbidden: &[String] = if loop_page.is_some() {
            &[]
        } else {
            &step.forbidden
        };
        for id in own_required.iter().chain(&transition_required) {
            if !marks.contains_key(id) {
                lacks.push(
                    ReadyMissing::ReusedMarkMissing,
                    at,
                    with_details(
                        blocked(
                            "record_mark_rejected",
                            format!(
                                "step {} names mark '{id}', which is not a mark of an effective \
                                 step",
                                step.index
                            ),
                        ),
                        json!({"marks": [{"id": id, "reason": "reuse_source_missing"}]}),
                    ),
                );
            }
        }
        // Workflow #390 LAB-2: the forbidden marks are marks of other effective steps, and the
        // anchor is an own template mark of the step.
        for id in own_forbidden {
            if !marks.contains_key(id) {
                lacks.push(
                    ReadyMissing::ForbiddenMarkMissing,
                    at,
                    with_details(
                        blocked(
                            "record_mark_rejected",
                            format!(
                                "step {} forbids mark '{id}', which is not a mark of an effective \
                                 step",
                                step.index
                            ),
                        ),
                        json!({"marks": [{"id": id, "reason": "forbidden_source_missing"}]}),
                    ),
                );
            }
        }
        if let Some(id) = step.anchor.as_ref().filter(|_| loop_page.is_none())
            && !step
                .marks
                .iter()
                .any(|mark| &mark.id == id && mark.family == MarkFamily::Template)
        {
            lacks.push(
                ReadyMissing::AnchorNotOwnTemplate,
                at,
                with_details(
                    blocked(
                        "record_mark_rejected",
                        format!(
                            "step {} is anchored by '{id}', which is not an own template mark of it",
                            step.index
                        ),
                    ),
                    json!({"marks": [{"id": id, "reason": "anchor_invalid", "problem": "not_own_template"}]}),
                ),
            );
        }
        let mut planned = (*step).clone();
        let (page, required, forbidden, anchor) = match loop_page {
            Some((page, required, forbidden)) => {
                planned.marks.clear();
                planned.reused.clear();
                planned.forbidden.clear();
                planned.anchor = None;
                (page, required, forbidden, None)
            }
            None => (page, required, step.forbidden.clone(), step.anchor.clone()),
        };
        steps.push(PlanStep {
            number: u32::try_from(number).unwrap_or(u32::MAX),
            step: planned,
            page,
            required,
            forbidden,
            anchor,
            transition_page,
            transition_required,
        });
    }
    // #506 T2: a press step presses on the page of the step after it (another press step before
    // the same step takes it from that one): that page's name, the marks it requires and those it
    // forbids, which are the next step's to declare.
    for position in (0..steps.len()).rev() {
        if !steps[position].is_press() {
            continue;
        }
        let Some((page, required, forbidden)) = steps.get(position + 1).map(|next| {
            (
                next.page.clone(),
                next.required.clone(),
                next.forbidden.clone(),
            )
        }) else {
            continue;
        };
        let press = &mut steps[position];
        press.page = page;
        press.required = required;
        press.forbidden = forbidden;
    }
    let anchor_pages = steps
        .iter()
        .filter_map(|step| Some((step.anchor.clone()?, step.page.clone()?)))
        .collect::<BTreeMap<_, _>>();

    // R25: a launch or restart is complete only on the main interface; one such page must
    // follow the last of them (the kernel predicate `linear_main_interface`, which needs the game).
    if let Some(game) = game
        && let Some(start) = steps.iter().rposition(|step| {
            step.step.application.as_ref().is_some_and(|application| {
                matches!(application.action.as_str(), "launch" | "restart")
            })
        })
    {
        let later = steps[start + 1..]
            .iter()
            .filter_map(|step| step.page.clone())
            .collect::<Vec<_>>();
        if !later.iter().any(|page| linear_main_interface(game, page)) {
            let step = &steps[start];
            lacks.push(
                ReadyMissing::ApplicationWithoutHome,
                plan_step_number(step),
                stop_blocked(
                    "record_application_without_home",
                    format!(
                        "step {} ({}) launches or restarts the application, but no later step is \
                         the main interface: a launch or restart is complete only on the main \
                         interface; mark that step with `record mark --step <k> --page home` (its \
                         page step_<nn>_home is the main interface)",
                        step.step.index,
                        step.step
                            .application
                            .as_ref()
                            .map_or("application", |application| application.action.as_str())
                    ),
                    json!({"step": step.step.index, "artifact_step": step.number, "later_pages": later}),
                ),
            );
        }
    }
    optional_positions(&steps, game, &mut lacks);
    // #463 S2-6: a step marked as holding a choice and not refined by a select generates no
    // package.
    unrefined_choices(&steps, &mut lacks);
    // #463 R1: the rules a select step keeps from its marking on, checked again where the package
    // is generated.
    select_rules(
        &steps,
        &recording.task_id,
        looped
            .filter(|_| {
                !recording
                    .step_loop
                    .as_ref()
                    .is_some_and(RecordingLoop::empty_ends_run)
            })
            .map(|places| places.first),
        &mut lacks,
    );
    // LINEAR-IDENTITY: a mark that reads a select's choice back still stands where the kernel
    // admits the reading; a later change that moved it out of place generates no package.
    for (holder, refusal) in super::identity::stop_refusals(recording) {
        let at = effective
            .iter()
            .position(|step| step.index == holder)
            .and_then(|position| numbered_step(position, effective[position]));
        lacks.push(ReadyMissing::IdentityOfInvalid, at, refusal);
    }
    // #463 S2-8': a press step whose swipes are folded into it and which declares no scrolling
    // select generates no package.
    unselected_scans(&steps, &mut lacks);
    // #463 S2-9a: nor does a scrolling select whose demonstration never reached the list's end.
    unrecorded_scan_ends(&steps, &mut lacks);
    // #463 KR-1: a key step is generated only with a guard (fix round 1: the one the generator
    // writes, by a click step's rule).
    key_guards(&steps, &marks, &mut lacks);
    // #463 R2: so are an ending's, a select declared after it among them; then each ending's page
    // `ending_kk` (or `ending_kk_<page>`), numbered to the width of the steps' pages.
    for (what, refusal) in ending_rule_refusals(recording) {
        lacks.push(what, None, refusal);
    }
    let mut endings = Vec::with_capacity(recording.endings.len());
    for (position, ending) in recording.endings.iter().enumerate() {
        let required = required_ids(&ending.marks, &ending.reused, &marks);
        if let Some(id) = required.iter().find(|id| !marks.contains_key(*id)) {
            lacks.push_ending(
                ReadyMissing::EndingMarkMissing,
                &ending.outcome_key,
                with_details(
                    blocked(
                        "record_mark_rejected",
                        format!(
                            "the ending '{}' names mark '{id}', which is not a mark of an \
                             effective step",
                            ending.outcome_key
                        ),
                    ),
                    json!({"marks": [{"id": id, "reason": "reuse_source_missing"}]}),
                ),
            );
        }
        endings.push(PlanEnding {
            number: u32::try_from(position + 1).unwrap_or(u32::MAX),
            page: ending_page_id(&numbered(position + 1), ending.page.as_deref()),
            required,
            ending: ending.clone(),
        });
    }
    // Every pre-check has run: the generation goes on only with a recording that passes them all.
    if !lacks.0.is_empty() {
        return Ok(Survey::Lacking(lacks.0));
    }
    let (Some(game), Some(server), Some(locale), Some(package_id)) = (
        settings.game.clone(),
        settings.server.clone(),
        settings.locale.clone(),
        package_id,
    ) else {
        return Err(invalid(
            "validation_failed",
            "the package's game, server, locale and id were checked by the pre-checks",
        ));
    };
    let runs = optional_runs(&steps)?;

    let size = recording.coordinate_space.ok_or_else(|| {
        blocked(
            "record_step_frame_missing",
            "the recording has no frame, so it has no coordinate space",
        )
    })?;

    // Timeouts (section 4.3 with the R24 formula).
    validate_timeout_option("--arrival-timeout-ms", Some(settings.arrival_timeout_ms))?;
    validate_timeout_option(
        "--application-arrival-timeout-ms",
        Some(settings.application_arrival_timeout_ms),
    )?;
    let arrival = settings.arrival_timeout_ms;
    let application_arrival = settings.application_arrival_timeout_ms;
    let step_timeout = arrival.min(MAX_STEP_TIMEOUT_MS);
    if arrival > MAX_STEP_TIMEOUT_MS {
        warnings.push(json!({
            "code": "step_timeout_clamped",
            "arrival_timeout_ms": arrival,
            "step_timeout_ms": step_timeout,
            "message": format!(
                "control step_timeout_ms is min(arrival timeout, {MAX_STEP_TIMEOUT_MS}): \
                 {arrival} was clamped to {step_timeout}; operations keep expect_after \
                 timeout_ms {arrival}"
            )
        }));
    }
    // #506 T3: the recording's loop as the package declares it.
    let step_loop = looped
        .zip(recording.step_loop.clone())
        .map(|(places, declared)| PlanLoop { places, declared });
    // LINEAR-AGAIN: the recording's again as the package declares it.
    let again = again_places
        .zip(recording.again.clone())
        .map(|(places, declared)| PlanAgain { places, declared });
    let timeout_ms = match settings.timeout_ms {
        Some(timeout) => timeout,
        None => {
            // #506 T3: and the loop's rounds after the first, each the time it declares.
            let rounds_after_first = step_loop.as_ref().map_or(0, |looped| {
                u64::from(looped.declared.rounds_at_most.saturating_sub(1))
                    .saturating_mul(looped.declared.round_ms)
            });
            // LINEAR-AGAIN: and the again's rounds after the first, each the default time of its
            // block's steps alone (the formula below over the block: the wait for the block's
            // page, its steps, the margin) and its settle.
            let again_after_first = again.as_ref().map_or(0, |again| {
                let block = steps
                    .get(again.places.first..=again.places.last)
                    .unwrap_or_default();
                u64::from(again.declared.at_most.saturating_sub(1)).saturating_mul(
                    default_timeout(block, &[], step_timeout, arrival, application_arrival)
                        .saturating_add(again.declared.settle_ms),
                )
            });
            let computed =
                default_timeout(&steps, &runs, step_timeout, arrival, application_arrival)
                    .saturating_add(rounds_after_first)
                    .saturating_add(again_after_first);
            if computed > MAX_TIMEOUT_MS {
                warnings.push(json!({
                    "code": "task_timeout_clamped",
                    "computed_ms": computed,
                    "timeout_ms": MAX_TIMEOUT_MS,
                    "message": format!(
                        "the default task timeout {computed} ms exceeds {MAX_TIMEOUT_MS} ms and \
                         was clamped; give --timeout-ms to choose another value"
                    )
                }));
                MAX_TIMEOUT_MS
            } else {
                computed
            }
        }
    };

    // R24: the page after a stop is outside the game.
    for step in steps.iter().filter(
        |step| matches!(&step.step.application, Some(application) if application.action == "stop"),
    ) {
        warnings.push(json!({
            "code": "application_stop_target_external",
            "step": step.number,
            "message": "the screen after a stop is the desktop or the launcher: it changes with the \
                        instance's launcher and wallpaper and is reliable only on the instance it \
                        was recorded on"
        }));
    }
    // #463 KR-1 fix round 1 (the coordinator's ruling on the review's answer 5): a key step by the
    // press it replaced, whose frames the steps after it come from. #506 T2: and every press step
    // inserted before a step, whose screens after its presses were never recorded.
    let needs_review = steps
        .iter()
        .filter(|step| {
            step.step
                .recorded_click()
                .is_some_and(|click| click.needs_review)
                || step
                    .step
                    .application
                    .as_ref()
                    .is_some_and(|application| application.needs_review)
                || step.is_press()
        })
        .map(|step| json!({"step": step.number, "record_index": step.step.index}))
        .collect();

    Ok(Survey::Planned(Box::new(Plan {
        record_id: recording.record_id.clone(),
        task_id: recording.task_id.clone(),
        game,
        server,
        locale,
        package_id,
        requires: settings.requires.clone(),
        size,
        defaults: recording.defaults.clone(),
        generated_at_unix_ms: recording.updated_at_unix_ms,
        steps,
        runs,
        marks,
        emitted,
        anchor_pages,
        width,
        arrival_timeout_ms: arrival,
        application_arrival_timeout_ms: application_arrival,
        step_timeout_ms: step_timeout,
        timeout_ms,
        warnings,
        needs_review,
        endings,
        destination: recording.destination,
        step_loop,
        again,
    })))
}

/// The default task timeout (R24 section 4.3 with Workflow #339 section 2.5):
/// `S·[step 1 is no application entry] + Σ a·(g + w + (b − w)⁺ + p + T) + Σ_app E +
/// Σ (a − 1)·(r + S) + Σ_runs max(settle) + 10000`, where `g` is the duration of a drag or a
/// long press (Workflow #390 LAB-2) and 0 for a tap; #463 R1: plus `S` for each select step, its
/// confirmation on a fresh frame; #506 T2: a press step's attempt once per press (once for the
/// maximum); LINEAR-IDENTITY: plus `T` for each select step whose choice a mark of the next step
/// reads back, which it reads for up to its arrival's bound after the arrival.
///
/// The sums before the settles take every optional step as shown, the longest path; a run
/// settles only when it is skipped, at most once, so it adds its largest settle.
fn default_timeout(
    steps: &[PlanStep],
    runs: &[OptionalRun],
    step_timeout: u64,
    arrival: u64,
    application_arrival: u64,
) -> u64 {
    let mut total = if steps.first().is_some_and(PlanStep::is_entry) {
        0
    } else {
        step_timeout
    };
    // LINEAR-IDENTITY: the select steps whose choice a mark reads back, by their serial numbers.
    let read_back = steps
        .iter()
        .flat_map(|step| step.step.marks.iter())
        .filter_map(|mark| mark.identity_of)
        .collect::<BTreeSet<_>>();
    for step in steps.iter().filter(|step| step.has_effect()) {
        let application = step.step.application.is_some();
        let (attempts, retry_interval) = match step
            .step
            .click
            .as_ref()
            .and_then(|click| click.retry.as_ref())
        {
            Some(retry) if !application => (u64::from(retry.max_attempts), retry.interval_ms),
            _ => (1, 0),
        };
        let (post_delay, arrival_k) = if application {
            (APPLICATION_POST_DELAY_MS, application_arrival)
        } else {
            (CLICK_POST_DELAY_MS, arrival)
        };
        let (wait, upper) = match step.window() {
            Some((min, max)) => (post_delay.max(min), max),
            None => (post_delay, 0),
        };
        let page_timeout = match &step.step.transition {
            Some(StepTransition::Page { timeout_ms, .. }) => timeout_ms.unwrap_or(arrival_k),
            _ => 0,
        };
        // Workflow #390 LAB-2: a drag or a long press lasts its duration before the wait; #411
        // Lab BD: a brake drag lasts its fixed 550 ms.
        let gesture = step
            .step
            .click
            .as_ref()
            .and_then(|click| click.gesture)
            .map_or(0, ClickGesture::duration_ms);
        let attempt = gesture
            .saturating_add(wait)
            .saturating_add(upper.saturating_sub(wait))
            .saturating_add(page_timeout)
            .saturating_add(arrival_k);
        // #506 T2: a press step makes its attempt once per press.
        let presses = u64::from(step.step.presses.map_or(1, StepPresses::most));
        total = total.saturating_add(attempts.saturating_mul(attempt).saturating_mul(presses));
        if application {
            total = total.saturating_add(APPLICATION_MARGIN_MS);
        }
        // #463 R1: a single-frame select confirms its choice on one fresh frame of its page.
        if step.step.select.is_some() {
            total = total.saturating_add(step_timeout);
            // LINEAR-IDENTITY: and reads its choice back after the arrival, up to its bound.
            if read_back.contains(&step.step.index) {
                total = total.saturating_add(arrival_k);
            }
        }
        // #463 S2-9a: a scrolling select observes within its scan's time.
        if let Some(scan) = step
            .step
            .select
            .as_ref()
            .and_then(|select| select.scan.as_ref())
        {
            total = total.saturating_add(scan.number(ScanNumber::MaxMs));
        }
        total = total.saturating_add(
            attempts
                .saturating_sub(1)
                .saturating_mul(retry_interval.saturating_add(step_timeout)),
        );
    }
    for run in runs {
        total = total.saturating_add(run.settle_ms(steps));
    }
    total.saturating_add(TIMEOUT_MARGIN_MS)
}

fn rect_json(rect: RecordRect) -> Value {
    json!({"x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height})
}

fn region_json(rect: RecordRect) -> Value {
    json!({"mode": "rect", "rect": rect_json(rect)})
}

fn mark_region(mark: &RecordedMark) -> LabResult<RecordRect> {
    mark.region.ok_or_else(|| {
        invalid(
            "validation_failed",
            format!("mark '{}' has no region", mark.id),
        )
    })
}

/// The bounding box of `rects`, which hold at least one rectangle.
fn bounding_box(rects: &[RecordRect], mark: &RecordedMark) -> LabResult<RecordRect> {
    if rects.is_empty() {
        return Err(invalid(
            "validation_failed",
            format!("{} '{}' has no members", mark.family.as_str(), mark.id),
        ));
    }
    bounding_rect(rects.iter().copied()).ok_or_else(|| {
        invalid(
            "validation_failed",
            format!("{} bounding box overflow", mark.family.as_str()),
        )
    })
}

/// The rectangle a mark that is no check stands for in a guard: a template's search area, a
/// color or digest region, (#411 Lab B-9) the bounding box of a value test's sides.
fn mark_rect(mark: &RecordedMark) -> LabResult<RecordRect> {
    match mark.family {
        MarkFamily::Template => Ok(mark.search.unwrap_or(mark_region(mark)?)),
        MarkFamily::ValueTest => {
            let test = mark.value_test.as_ref().ok_or_else(|| {
                invalid(
                    "validation_failed",
                    format!("value_test '{}' has no declaration", mark.id),
                )
            })?;
            let sides = test
                .sides(&mark.id)
                .into_iter()
                .map(|(_, side)| side.region)
                .collect::<Vec<_>>();
            bounding_box(&sides, mark)
        }
        _ => mark_region(mark),
    }
}

/// The rectangle a guard expects for a mark: a template's search area, a color or digest
/// region, the bounding box of a value test's sides or of a check's members.
fn guard_rect(plan: &Plan, mark: &RecordedMark) -> LabResult<RecordRect> {
    match mark.family {
        MarkFamily::Check => {
            let members = mark
                .check_members()
                .iter()
                .map(|member| plan.mark(member).and_then(mark_rect))
                .collect::<LabResult<Vec<_>>>()?;
            bounding_box(&members, mark)
        }
        _ => mark_rect(mark),
    }
}

/// #463 L2: whether the click of `step` follows a located-text mark: its guard is then that
/// mark's text (`verify_text`), confirmed on a fresh frame before the input.
pub(crate) fn follows_located_text(plan: &Plan, step: &PlanStep) -> LabResult<bool> {
    match step
        .step
        .click
        .as_ref()
        .and_then(|click| click.follow.as_ref())
    {
        Some(follow) => Ok(plan.mark(&follow.mark_id)?.locates_text()),
        None => Ok(false),
    }
}

/// The marks the guard of `step` is chosen from: its page's required marks; #506 T2: a press
/// step's own marks (own and reused, as a page names them), the control it presses, which the page
/// it presses on (the next step's) does not require.
pub(crate) fn guard_marks(plan: &Plan, step: &PlanStep) -> Vec<String> {
    if step.is_press() {
        page_required(&step.step, &plan.marks)
    } else {
        step.required.clone()
    }
}

/// The guard target of a click step (section 4.3), only from the page's required marks (#506 T2:
/// a press step's from its own marks, [`guard_marks`]):
/// the declared click guard, the click source (not OCR), the first template, the first color
/// or color digest, the first check. `None` when the page has only OCR marks: the click is
/// then a trusted coordinate. Workflow #396 REC-4: a click that follows a template is guarded
/// by that template, which the kernel requires of a `target` or `offset` click; #463 L2: one that
/// follows a located-text mark by that mark (`verify_text`), which (fix 1) is a mark of the step
/// but none of its page: the page stands on the step's other marks (`page_needs_followed_text`
/// otherwise). #463 KR-1 fix round 1 (the coordinator's ruling): a key step, which has no click and
/// so follows no mark, by [`page_guard`], as a click step that follows none.
pub(crate) fn guard_target<'p>(
    plan: &'p Plan,
    step: &PlanStep,
) -> LabResult<Option<&'p RecordedMark>> {
    let required = guard_marks(plan, step)
        .iter()
        .map(|id| plan.mark(id))
        .collect::<LabResult<Vec<_>>>()?;
    if let Some(follow) = step
        .step
        .click
        .as_ref()
        .and_then(|click| click.follow.as_ref())
    {
        let id = follow.mark_id.as_str();
        // #463 L2 fix 1: a followed located-text mark of the step is no mark of its page; the
        // page stands on the step's other marks.
        let of_step = step.step.marks.iter().any(|mark| mark.id == id)
            || step.step.reused.iter().any(|reused| reused == id);
        if of_step && plan.mark(id)?.locates_text() {
            let mut step_marks = step.step.marks.iter().collect::<Vec<_>>();
            for reused in &step.step.reused {
                step_marks.push(plan.mark(reused)?);
            }
            let any_of_member = step_marks.iter().any(|mark| {
                mark.any_of
                    .as_ref()
                    .is_some_and(|members| members.iter().any(|member| member == id))
            });
            if any_of_member {
                return Err(follow_invalid(
                    step.step.index,
                    id,
                    ClickFollowProblem::NotRequired,
                    format!(
                        "step {} follows '{id}', which only an any_of check of its page names",
                        step.step.index
                    ),
                ));
            }
            if let Some(message) = located_page_problem(id, &step_marks) {
                return Err(follow_invalid(
                    step.step.index,
                    id,
                    ClickFollowProblem::PageNeedsFollowedText,
                    format!("step {}: {message}", step.step.index),
                ));
            }
            return Ok(Some(plan.mark(id)?));
        }
        return match required.iter().copied().find(|mark| mark.id == id) {
            Some(mark) if mark.family == MarkFamily::Template => Ok(Some(mark)),
            Some(_) => Err(follow_invalid(
                step.step.index,
                id,
                ClickFollowProblem::NotTemplate,
                format!(
                    "step {} follows '{id}', which is neither a template nor a located-text mark",
                    step.step.index
                ),
            )),
            None => Err(follow_invalid(
                step.step.index,
                id,
                ClickFollowProblem::NotRequired,
                format!(
                    "step {} follows '{id}', which is not a required mark of its page",
                    step.step.index
                ),
            )),
        };
    }
    Ok(page_guard(&required, &step.step))
}

/// The guard of `step`, a step whose click follows no mark (section 4.3), from `required`, the
/// marks its page requires: the click guard it names, then its click's source mark, each only when
/// it is one of them and no OCR mark; then the first template, the first color or color digest,
/// the first check. `None` when none is (a page of OCR and value-test marks alone, none named): a
/// click is then a trusted coordinate. #463 KR-1 fix round 1 (the coordinator's ruling on the
/// review's answer 1): a key step's by this one rule; it has no click, so no source mark.
fn page_guard<'m>(required: &[&'m RecordedMark], step: &RecordingStep) -> Option<&'m RecordedMark> {
    let named = |id: Option<&String>| {
        id.and_then(|id| required.iter().copied().find(|mark| &mark.id == id))
            .filter(|mark| mark.family != MarkFamily::Ocr)
    };
    if let Some(mark) = named(step.click_guard.as_ref()) {
        return Some(mark);
    }
    if let Some(mark) = named(step.click.as_ref().and_then(|click| click.from.as_ref())) {
        return Some(mark);
    }
    [
        &[MarkFamily::Template][..],
        &[MarkFamily::Color, MarkFamily::ColorDigest][..],
        &[MarkFamily::Check][..],
    ]
    .into_iter()
    .find_map(|families| {
        required
            .iter()
            .copied()
            .find(|mark| families.contains(&mark.family))
    })
}

fn guard_json(plan: &Plan, step: &PlanStep, page: &str) -> LabResult<Option<Value>> {
    let Some(mark) = guard_target(plan, step)? else {
        return Ok(None);
    };
    let mut guard = Map::new();
    guard.insert("page_id".into(), json!(page));
    // Workflow #390 LAB-2: an anchor's target is `page/<page>`.
    guard.insert("target_id".into(), json!(plan.target_id(&mark.id)));
    guard.insert("expected_rect".into(), rect_json(guard_rect(plan, mark)?));
    match mark.family {
        MarkFamily::Template => {
            let crop = mark.crop.as_ref().ok_or_else(|| {
                invalid(
                    "validation_failed",
                    format!("template '{}' has no crop", mark.id),
                )
            })?;
            guard.insert("verify_template".into(), json!(crop.asset));
        }
        MarkFamily::Color | MarkFamily::ColorDigest => {
            guard.insert("color_probe".into(), json!(mark.id));
        }
        // #411 Lab B-9: a value test guards the input as a check does.
        MarkFamily::Check | MarkFamily::ValueTest => {
            guard.insert("check".into(), json!(mark.id));
        }
        // #463 L2: a located text guards the click that follows it, its own target.
        MarkFamily::Ocr if mark.locates_text() => {
            guard.insert("verify_text".into(), json!(mark.id));
        }
        MarkFamily::Ocr => return Ok(None),
    }
    Ok(Some(Value::Object(guard)))
}

fn margin_json(margin: &Option<SelfTestMargin>) -> Value {
    match margin {
        None => Value::Null,
        Some(SelfTestMargin::Value(value)) => json!(value),
        Some(SelfTestMargin::Digest {
            mean_milli,
            max_cell,
        }) => json!({"mean_milli": mean_milli, "max_cell": max_cell}),
    }
}

fn mark_summaries(plan: &Plan, own: &[RecordedMark], reused: &[String]) -> LabResult<Vec<Value>> {
    let mut summaries = Vec::new();
    for mark in own {
        summaries.push(json!({
            "id": mark.id,
            "family": mark.family.as_str(),
            "self_test": mark.self_test.status.as_str(),
            "margin": margin_json(&mark.self_test.margin)
        }));
    }
    for id in reused {
        let mark = plan.mark(id)?;
        summaries.push(json!({
            "id": mark.id,
            "family": mark.family.as_str(),
            "reused": true,
            "self_test": mark.self_test.status.as_str(),
            "margin": margin_json(&mark.self_test.margin)
        }));
    }
    Ok(summaries)
}

fn transition_json(step: &PlanStep) -> Option<Value> {
    match &step.step.transition {
        None => None,
        Some(StepTransition::Window { min_ms, max_ms }) => {
            Some(json!({"kind": "window", "min_ms": min_ms, "max_ms": max_ms}))
        }
        Some(StepTransition::Page { timeout_ms, .. }) => {
            let mut transition = Map::new();
            transition.insert("kind".into(), json!("page"));
            transition.insert("page_id".into(), json!(step.transition_page));
            if let Some(timeout) = timeout_ms {
                transition.insert("timeout_ms".into(), json!(timeout));
            }
            Some(Value::Object(transition))
        }
    }
}

/// The `transitions` summary of the output.
pub(crate) fn transitions_summary(plan: &Plan) -> Vec<Value> {
    plan.steps
        .iter()
        .filter_map(|step| match &step.step.transition {
            None => None,
            Some(StepTransition::Window { min_ms, max_ms }) => Some(json!({
                "step": step.number, "kind": "window", "min_ms": min_ms, "max_ms": max_ms
            })),
            Some(StepTransition::Page {
                timeout_ms, source, ..
            }) => Some(json!({
                "step": step.number, "kind": "page", "page": step.transition_page,
                "timeout_ms": timeout_ms, "source": source
            })),
        })
        .collect()
}

/// The `application_steps` summary of the output (R24 section 4.8).
pub(crate) fn application_steps_summary(plan: &Plan) -> Vec<Value> {
    plan.steps
        .iter()
        .filter_map(|step| {
            step.step.application.as_ref().map(|application| {
                json!({
                    "step": step.number,
                    "op": plan.operation_id(step),
                    "action": application.action,
                    "source": application.source
                })
            })
        })
        .collect()
}

/// #463 KR-1: the `key_steps` summary of the output: every key step with its operation, its key,
/// the guard (fix round 1: the mark the generator guards it by, [`guard_target`], named or by the
/// page's rule) and whether it replaced a recorded click.
pub(crate) fn key_steps_summary(plan: &Plan) -> LabResult<Vec<Value>> {
    let mut summary = Vec::new();
    for step in &plan.steps {
        let Some(key) = &step.step.key else {
            continue;
        };
        let guard = guard_target(plan, step)?.map(|mark| mark.id.clone());
        summary.push(json!({
            "step": step.number,
            "op": plan.operation_id(step),
            "key": key.key,
            "guard": guard,
            "replaced_click": key.replaced.is_some()
        }));
    }
    Ok(summary)
}

fn step_provenance(plan: &Plan, step: &PlanStep) -> LabResult<Value> {
    let mut entry = Map::new();
    entry.insert("step".into(), json!(step.number));
    entry.insert("record_index".into(), json!(step.step.index));
    entry.insert("page".into(), json!(step.page));
    if let Some(primary) = step.primary() {
        entry.insert("frame_sha256".into(), json!(primary.sha256));
        entry.insert(
            "sample_sha256".into(),
            json!(
                step.live_frames()
                    .iter()
                    .filter(|frame| frame.role == "sample")
                    .map(|frame| frame.sha256.clone())
                    .collect::<Vec<_>>()
            ),
        );
        entry.insert("frame_size".into(), json!([primary.width, primary.height]));
        entry.insert(
            "marks".into(),
            json!(mark_summaries(plan, &step.step.marks, &step.step.reused)?),
        );
    }
    if let Some(click) = &step.step.click {
        let mut provenance = json!({
            "rect": rect_json(click.rect),
            "source": click.source,
            "from": click.from,
            "retry": click.retry.as_ref().map(|retry| json!({
                "max_attempts": retry.max_attempts, "interval_ms": retry.interval_ms
            })),
            "executed": click.execution.as_ref().map(|execution| json!({
                "point": {"x": execution.point.x, "y": execution.point.y},
                "point_rule": execution.point_rule,
                "effect": execution.effect
            })),
            "attempts": click.attempts.len(),
            // #506 T2: a press step inserted before a step needs review: its screens after its
            // presses were never recorded (adoption reads this member).
            "needs_review": click.needs_review || step.is_press()
        });
        // Workflow #396 REC-4: only a click that follows a template records it.
        if let (Some(follow), Some(object)) = (&click.follow, provenance.as_object_mut()) {
            object.insert("follow".into(), json!(follow));
        }
        // Workflow #390 LAB-2: only a drag or a long press (#411 Lab BD: or a brake drag)
        // records its gesture.
        if let (Some(gesture), Some(object)) = (&click.gesture, provenance.as_object_mut()) {
            object.insert("gesture".into(), json!(gesture));
        }
        entry.insert("click".into(), provenance);
    }
    // #463 KR-1: only a key step records its key and whether it replaced a recorded click; fix
    // round 1: and whether that press needs review, which adoption reads as a click's.
    if let Some(key) = &step.step.key {
        entry.insert(
            "key".into(),
            json!({
                "key": key.key,
                "replaced_click": key.replaced.is_some(),
                "needs_review": key.replaced.as_ref().is_some_and(|click| click.needs_review)
            }),
        );
    }
    // #463 R1: only a select step records its select: the declaration, the name its demonstration
    // pressed, its `on_empty` key (#463 S2-9b: `null` for a select that declares none, #482 L1: the
    // one whose empty decision ends the loop it opens among them) and the decisions of its
    // mark-time self-test. #463 PRIV-SCAN fix round 1 (`contracts/lab-recording.md`, "What a public
    // recording records of a select"): a public recording records the self-test of named members
    // only, each decision by its kind without the row it chose ([`public_self_test`]); a local one
    // as before.
    if let Some(select) = &step.step.select {
        let self_test = if plan.destination == RecordDestination::Public {
            public_self_test(&select.self_test)
        } else {
            json!(select.self_test)
        };
        entry.insert(
            "select".into(),
            json!({
                "declaration": select.declaration,
                "pressed": select.declaration.pressed_name(),
                "on_empty_key": empty_end_key(
                    &plan.task_id,
                    &select.declaration,
                    plan.empty_ends_loop(step)
                ),
                "marked_at_unix_ms": select.marked_at_unix_ms,
                "self_test": self_test
            }),
        );
    }
    // Workflow #390 LAB-2: only a page that forbids marks or has an anchor records them.
    if !step.forbidden.is_empty() {
        entry.insert("forbidden".into(), json!(step.forbidden));
    }
    if let Some(anchor) = &step.anchor {
        entry.insert("anchor".into(), json!(anchor));
    }
    if let Some(application) = &step.step.application {
        entry.insert(
            "application".into(),
            json!({
                "action": application.action,
                "cli_verb": application.cli_verb,
                "source": application.source,
                "request_id": application.executed.as_ref().map(|executed| executed.request_id.clone())
            }),
        );
    }
    if let Some(optional) = &step.step.optional {
        entry.insert("optional".into(), optional_provenance(optional));
    }
    // #463 R4: only a step a stopped recording inserted records the recorded step it runs after.
    if let Some(after) = step.step.inserted_after {
        entry.insert("inserted_after".into(), json!(after));
    }
    // #506 T2: only a press step records the recorded step it was inserted before and its presses.
    if let Some(before) = step.step.inserted_before {
        entry.insert("inserted_before".into(), json!(before));
    }
    if let Some(presses) = step.step.presses {
        entry.insert("presses".into(), json!(presses));
    }
    match &step.step.transition {
        None => {}
        Some(StepTransition::Window { min_ms, max_ms }) => {
            entry.insert(
                "transition".into(),
                json!({"kind": "window", "min_ms": min_ms, "max_ms": max_ms}),
            );
        }
        Some(StepTransition::Page {
            marks,
            reused,
            timeout_ms,
            source,
            converted_step,
            ..
        }) => {
            let frames = step.transition_live_frames();
            entry.insert(
                "transition".into(),
                json!({
                    "kind": "page",
                    "page": step.transition_page,
                    "frame_sha256": frames
                        .iter()
                        .rev()
                        .find(|frame| frame.role == "transition")
                        .map(|frame| frame.sha256.clone()),
                    "sample_sha256": frames
                        .iter()
                        .filter(|frame| frame.role == "transition_sample")
                        .map(|frame| frame.sha256.clone())
                        .collect::<Vec<_>>(),
                    "marks": mark_summaries(plan, marks, reused)?,
                    "timeout_ms": timeout_ms,
                    "source": source,
                    "converted_step": converted_step
                }),
            );
        }
    }
    Ok(Value::Object(entry))
}

/// #463 R2: the provenance of an ending: its number, key and page, the sha256 and size of its
/// frames (never a path) and its marks with their mark-time results.
fn ending_provenance(plan: &Plan, ending: &PlanEnding) -> LabResult<Value> {
    let frames = ending.live_frames();
    let primary = frames.iter().find(|frame| frame.role == "primary");
    Ok(json!({
        "ending": ending.number,
        "outcome_key": ending.ending.outcome_key,
        "page": ending.page,
        "frame_sha256": primary.map(|frame| frame.sha256.clone()),
        "sample_sha256": frames
            .iter()
            .filter(|frame| frame.role == "sample")
            .map(|frame| frame.sha256.clone())
            .collect::<Vec<_>>(),
        "frame_size": primary.map(|frame| [frame.width, frame.height]),
        "marks": mark_summaries(plan, &ending.ending.marks, &ending.ending.reused)?,
        "marked_at_unix_ms": ending.ending.marked_at_unix_ms
    }))
}

/// The provenance of an optional step (Workflow #339 section 2.5).
fn optional_provenance(optional: &StepOptional) -> Value {
    json!({"settle_ms": optional.settle_ms, "marked_at_unix_ms": optional.marked_at_unix_ms})
}

/// The `optional_steps` summary of the output (Workflow #339 section 2.5): every optional step
/// with its operation, settle, skip target and the earlier step of the same pop-up (`same_as`,
/// section 4.7c), by step index.
pub(crate) fn optional_steps_summary(
    plan: &Plan,
    same_as: &BTreeMap<usize, usize>,
) -> LabResult<Vec<Value>> {
    let mut summary = Vec::new();
    for run in &plan.runs {
        let skip_to = plan.steps[run.skip].page_id()?;
        for &member in &run.members {
            let step = &plan.steps[member];
            summary.push(json!({
                "step": step.number,
                "op": plan.operation_id(step),
                "settle_ms": step.settle_ms(),
                "skip_to": skip_to,
                "same_as": same_as.get(&member).map(|&other| plan.steps[other].number)
            }));
        }
    }
    Ok(summary)
}

fn mark_provenance(plan: &Plan, mark: &RecordedMark) -> Value {
    let mut provenance = Map::new();
    provenance.insert("source".into(), json!("lab_record"));
    provenance.insert("record_id".into(), json!(plan.record_id));
    // #463 R2: a mark of an ending names the ending by its key, and no step.
    if let Some(ending) = plan
        .endings
        .iter()
        .find(|ending| ending.ending.marks.iter().any(|own| own.id == mark.id))
    {
        provenance.insert("ending".into(), json!(ending.ending.outcome_key));
        provenance.insert("self_test".into(), json!(mark.self_test.status.as_str()));
        return Value::Object(provenance);
    }
    if let Some(step) = plan.steps.iter().find(|step| step.step.index == mark.step) {
        provenance.insert("step".into(), json!(step.number));
    }
    provenance.insert("record_index".into(), json!(mark.step));
    if mark.transition_of.is_some() {
        provenance.insert("transition".into(), json!(true));
    }
    provenance.insert("self_test".into(), json!(mark.self_test.status.as_str()));
    Value::Object(provenance)
}

/// The target families of the task: every emitted mark in its family. Workflow #390 LAB-2: a
/// template that anchors a page is that page's `anchors[]` entry, whose id is the page.
fn target_families(plan: &Plan) -> LabResult<Map<String, Value>> {
    let (mut anchors, mut templates, mut probes, mut ocr, mut checks) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for id in &plan.emitted {
        let mark = plan.mark(id)?;
        match mark.family {
            MarkFamily::Template => {
                let crop = mark.crop.as_ref().ok_or_else(|| {
                    invalid(
                        "validation_failed",
                        format!("template '{}' has no crop", mark.id),
                    )
                })?;
                let anchored = plan.anchor_pages.get(&mark.id);
                let mut target = Map::new();
                target.insert("id".into(), json!(anchored.unwrap_or(&mark.id)));
                target.insert("template".into(), json!(crop.asset));
                target.insert(
                    "region".into(),
                    region_json(mark.search.unwrap_or(mark_region(mark)?)),
                );
                if let Some(threshold) = mark.threshold {
                    target.insert("threshold".into(), json!(threshold));
                }
                // Workflow #396 REC-4: the task 0.9 members of REC-5, REC-7 and REC-2.
                if let Some(scales) = &mark.scales {
                    target.insert("scales".into(), json!(scales));
                }
                if let Some(mask) = &mark.mask {
                    target.insert("mask".into(), json!(mask));
                }
                if let Some(unique) = &mark.unique {
                    target.insert("unique".into(), json!(unique));
                }
                let mut provenance = mark_provenance(plan, mark);
                if anchored.is_some()
                    && let Some(object) = provenance.as_object_mut()
                {
                    object.insert("mark_id".into(), json!(mark.id));
                }
                target.insert("provenance".into(), provenance);
                if anchored.is_some() {
                    anchors.push(Value::Object(target));
                } else {
                    templates.push(Value::Object(target));
                }
            }
            MarkFamily::Color => {
                let mut target = Map::new();
                target.insert("id".into(), json!(mark.id));
                target.insert("region".into(), region_json(mark_region(mark)?));
                target.insert("expected".into(), json!(mark.expected));
                if let Some(distance) = mark.max_distance {
                    target.insert("max_distance".into(), json!(distance));
                }
                target.insert("provenance".into(), mark_provenance(plan, mark));
                probes.push(Value::Object(target));
            }
            MarkFamily::ColorDigest => {
                let mut digest = Map::new();
                digest.insert("algorithm".into(), json!("color_digest.v1"));
                digest.insert("columns".into(), json!(mark.columns));
                digest.insert("rows".into(), json!(mark.rows));
                digest.insert("cells".into(), json!(mark.cells));
                if let Some(exclude) = &mark.exclude_cells {
                    digest.insert("exclude_cells".into(), json!(exclude));
                }
                digest.insert("max_mean_milli".into(), json!(mark.max_mean_milli));
                if let Some(max_cell) = mark.max_cell {
                    digest.insert("max_cell".into(), json!(max_cell));
                }
                let mut target = Map::new();
                target.insert("id".into(), json!(mark.id));
                target.insert("region".into(), region_json(mark_region(mark)?));
                target.insert("digest".into(), Value::Object(digest));
                target.insert("provenance".into(), mark_provenance(plan, mark));
                probes.push(Value::Object(target));
            }
            MarkFamily::Ocr => {
                let spec = mark.ocr.as_ref().ok_or_else(|| {
                    invalid(
                        "validation_failed",
                        format!("ocr '{}' has no OCR fields", mark.id),
                    )
                })?;
                let mut target = json!({
                    "id": mark.id,
                    "region": region_json(mark_region(mark)?),
                    "languages": spec.languages,
                    "timeout_ms": spec.timeout_ms,
                    "match_mode": spec.match_mode,
                    "expected": spec.expected,
                    "case_sensitive": spec.case_sensitive,
                    "minimum_confidence": spec.minimum_confidence,
                    "model_ref": spec.model_ref,
                    "model_sha256": spec.model_sha256
                });
                // #463 L2: a located-text mark is a locate target, with its margin of uniqueness.
                if let Some(locate) = &spec.locate {
                    target["locate"] = json!(locate);
                    if let Some(unique) = &mark.unique {
                        target["unique"] = json!(unique);
                    }
                }
                ocr.push(target);
            }
            MarkFamily::Check => {
                let mut target = Map::new();
                target.insert("id".into(), json!(mark.id));
                // Workflow #390 LAB-2: a member that anchors a page is named by its target.
                let targets = |members: &Vec<String>| {
                    members
                        .iter()
                        .map(|member| plan.target_id(member))
                        .collect::<Vec<_>>()
                };
                match (&mark.all_of, &mark.any_of) {
                    (Some(members), _) => target.insert("all_of".into(), json!(targets(members))),
                    (None, Some(members)) => {
                        target.insert("any_of".into(), json!(targets(members)))
                    }
                    (None, None) => {
                        return Err(invalid(
                            "validation_failed",
                            format!("check '{}' has no members", mark.id),
                        ));
                    }
                };
                checks.push(Value::Object(target));
            }
            // #411 Lab B-9: one OCR target per side (`<id>/left`, `<id>/right`), which no page
            // rule names, and the value test as a `checks[]` entry of task schema 0.9.
            MarkFamily::ValueTest => {
                let test = mark.value_test.as_ref().ok_or_else(|| {
                    invalid(
                        "validation_failed",
                        format!("value_test '{}' has no declaration", mark.id),
                    )
                })?;
                for (target_id, side) in test.sides(&mark.id) {
                    let mut target = value_test_side_ocr(side);
                    target.insert("id".into(), json!(target_id));
                    target.insert("region".into(), region_json(side.region));
                    ocr.push(Value::Object(target));
                }
                checks.push(json!({
                    "id": mark.id,
                    "value_test": value_test_declaration(&mark.id, test)
                }));
            }
        }
    }
    // #463 R1: one OCR target per slot of every select, which no page rule names: the identity
    // feature of the select's layout reads its text.
    for (step, select) in plan.select_steps() {
        ocr.extend(select_slot_targets(plan, step, &select.declaration));
    }
    // #463 S2-9a: a scrolling select's name target, which no page rule names, and its templates:
    // the row's anchor, the start mark and the end mark.
    for (step, select) in plan.select_steps() {
        if let Some(state) = &select.scan {
            ocr.push(super::scan::name_target(plan, step, &select.declaration)?);
            templates.extend(super::scan::template_targets(
                plan,
                step,
                &select.declaration,
                state,
            )?);
        }
    }
    // #482 S1: the targets of every select's checks, which no page rule names: each slot's, or
    // the row's that the layout moves to each row's anchor.
    for (step, select) in plan.select_steps() {
        let checked = super::checks::check_targets(plan, step, select)?;
        templates.extend(checked.templates);
        probes.extend(checked.probes);
        ocr.extend(checked.ocr);
    }
    let mut families = Map::new();
    for (name, targets) in [
        ("anchors", anchors),
        ("verify_templates", templates),
        ("color_probes", probes),
        ("ocr_targets", ocr),
        ("checks", checks),
    ] {
        if !targets.is_empty() {
            families.insert(name.into(), Value::Array(targets));
        }
    }
    Ok(families)
}

/// #463 R1: the most `expected` values an OCR target lists (the recognition pack's limit).
const SELECT_EXPECTED_LIMIT: usize = 64;

/// #463 R1: the feature of a select's layout that reads each slot's name.
pub(crate) const SELECT_FEATURE: &str = "name";

/// #463 R1: the OCR targets of the slots of a select: each slot's name region read with the
/// select's OCR members, `contains`, case-insensitive. Its `expected` values are the names'
/// distinct aliases in declaration order, at most [`SELECT_EXPECTED_LIMIT`]: the target's own
/// verdict is read by no page rule, and the layout's identity feature maps the read text over the
/// whole domain, so a domain with more aliases lists its first ones.
fn select_slot_targets(plan: &Plan, step: &PlanStep, select: &SelectSpec) -> Vec<Value> {
    let mut expected = Vec::new();
    let mut seen = BTreeSet::new();
    for alias in select.names.iter().flat_map(|name| name.aliases.iter()) {
        if expected.len() < SELECT_EXPECTED_LIMIT && seen.insert(alias.as_str()) {
            expected.push(alias.clone());
        }
    }
    let confidence = f64::from(select.read.minimum_confidence_milli) / 1000.0;
    select
        .slots
        .iter()
        .enumerate()
        .map(|(slot, declared)| {
            json!({
                "id": plan.select_slot_target_id(step, slot),
                "region": region_json(declared.name),
                "languages": select.read.languages,
                "timeout_ms": select.read.timeout_ms,
                "match_mode": "contains",
                "expected": expected,
                "case_sensitive": false,
                "minimum_confidence": confidence,
                "model_ref": select.read.model_ref,
                "model_sha256": select.read.model_sha256
            })
        })
        .collect()
}

/// #463 R1: the `fixed_slots` layout of a select on its step's page: the one identity feature
/// `name` over the select's names (`ocr_aliases`), and each slot's rectangle, click box and name
/// target.
fn select_layout_json(plan: &Plan, step: &PlanStep, select: &SelectSpec) -> LabResult<Value> {
    let page = step.page_id()?;
    let entries = select
        .names
        .iter()
        .map(|name| json!({"id": name.id, "aliases": name.aliases}))
        .collect::<Vec<_>>();
    let slots = select
        .slots
        .iter()
        .enumerate()
        .map(|(slot, declared)| {
            let mut targets = Map::new();
            targets.insert(
                SELECT_FEATURE.into(),
                json!(plan.select_slot_target_id(step, slot)),
            );
            // #482 S1: each check's feature read by the slot's own target, after the name's.
            for (feature, target) in super::checks::slot_check_targets(plan, step, select, slot) {
                targets.insert(feature, json!(target));
            }
            json!({
                "rect": rect_json(declared.rect),
                "click": rect_json(declared.click_rect()),
                "targets": targets
            })
        })
        .collect::<Vec<_>>();
    let mut features = vec![json!({
        "name": SELECT_FEATURE,
        "value": "identity",
        "identity": {
            "entries": entries,
            "recognition": {
                "kind": "ocr_aliases",
                "max_distance": select.matching.max_distance,
                "minimum_margin": select.matching.minimum_margin,
                "minimum_confidence_milli": select.read.minimum_confidence_milli
            }
        }
    })];
    // #482 S1: a `passed` feature per check, after the name.
    features.extend(super::checks::slot_features(select));
    let mut layout = json!({
        "id": plan.select_layout_id(step),
        "page_id": page,
        "kind": "fixed_slots",
        "features": features,
        "slots": slots
    });
    // #463 SEL-2L-a: present only when the select's read declares `blocks`.
    let region = || bounding_rect(select.slots.iter().map(|slot| slot.name));
    let names = select_slot_targets(plan, step, select);
    let shared = select_shared_read(step, select, region, &names)?;
    // #482 S1: the OCR evaluations of one projection, as the kernel counts them: one per OCR
    // target the slots read that the shared read does not serve, and one for the shared read.
    let served = |target: &Value| {
        shared.as_ref().is_some_and(|shared| {
            bounding_rect(select.slots.iter().map(|slot| slot.name))
                .is_some_and(|region| shared_read_serves(shared, region, target))
        })
    };
    let count = names
        .iter()
        .chain(&super::checks::ocr_check_targets(plan, step, select))
        .filter(|&target| !served(target))
        .count()
        + usize::from(shared.is_some());
    if let Some(shared) = shared {
        layout["shared_ocr"] = shared;
    }
    // #482 S1: last of all, the evaluations one projection needs where its checks read text and
    // it needs more than 16.
    if let Some(evaluations) =
        super::checks::provider_evaluations(select, u64::try_from(count).unwrap_or(u64::MAX))
    {
        layout["provider_evaluations"] = json!(evaluations);
    }
    Ok(layout)
}

/// #463 SEL-2L-a (`contracts/lab-recording.md`, "Reading names by detecting blocks"): the one
/// shared read (`shared_ocr`) of a select whose `read` declares `blocks` and `line_merge`, `None`
/// for one that declares neither. Its region is `region`'s and its members are the read's
/// (`languages`, `timeout_ms`, `model_ref`, `model_sha256`, `blocks`, `line_merge`; no
/// `preprocess`), the ones the select's name targets `targets` are made of, so the kernel gives
/// each of them its text from the read: the detected blocks whose centre lies in the target's
/// region where it is read, in `(y, x)` order joined by line feeds, at the lowest of their
/// confidences, from one provider call per frame. A target the read would not serve (it would read
/// its name box alone, as a single block) refuses the generation instead of being generated so.
/// Of a select of fixed slots, the region is the bounding rectangle of the slots' name boxes and
/// the targets are the slots' ([`select_slot_targets`]); #463 SEL-2L-rows, of a scrolling select,
/// the region is the list, the layout's readable band, and the target is the row's name
/// (`scan::layout_json`).
pub(crate) fn select_shared_read(
    step: &PlanStep,
    select: &SelectSpec,
    region: impl FnOnce() -> Option<RecordRect>,
    targets: &[Value],
) -> LabResult<Option<Value>> {
    let (blocks, line_merge) = match (select.read.blocks, select.read.line_merge) {
        (None, None) => return Ok(None),
        (Some(blocks), Some(line_merge)) => (blocks, line_merge),
        _ => {
            return Err(invalid(
                "validation_failed",
                format!(
                    "the select of step {} declares one of read.blocks and read.line_merge: give \
                     both or neither",
                    step.step.index
                ),
            ));
        }
    };
    let region = region().ok_or_else(|| {
        invalid(
            "validation_failed",
            format!(
                "the select of step {} has no name box a shared read could hold",
                step.step.index
            ),
        )
    })?;
    let mut shared = json!({
        "region": region_json(region),
        "languages": select.read.languages,
        "timeout_ms": select.read.timeout_ms,
        "model_ref": select.read.model_ref,
        "model_sha256": select.read.model_sha256,
        "blocks": blocks,
        "line_merge": line_merge
    });
    // #463 SEL-GRID G2: the lines of the name boxes, after `line_merge`, as the read declares
    // them; a read without them generates what it generated.
    if let Some(lines) = select.read.lines {
        shared["lines"] = json!(lines);
    }
    for target in targets {
        if !shared_read_serves(&shared, region, target) {
            return Err(invalid(
                "validation_failed",
                format!(
                    "the name target '{}' of the select of step {} would not take its name from \
                     the select's shared read and would read its name box alone; nothing was \
                     written",
                    target["id"].as_str().unwrap_or_default(),
                    step.step.index
                ),
            ));
        }
    }
    Ok(Some(shared))
}

/// The smallest rectangle that holds every one of `rects`; `None` without one, or when it does not
/// fit the coordinates of a rectangle. A check's bounding box ([`bounding_box`]) and #463
/// SEL-2L-a's shared read of a select's name boxes are this one rectangle.
fn bounding_rect(rects: impl IntoIterator<Item = RecordRect>) -> Option<RecordRect> {
    let mut bounds: Option<(i64, i64, i64, i64)> = None;
    for rect in rects {
        let (left, top) = (i64::from(rect.x), i64::from(rect.y));
        let (right, bottom) = (left + i64::from(rect.width), top + i64::from(rect.height));
        bounds = Some(match bounds {
            None => (left, top, right, bottom),
            Some((l, t, r, b)) => (l.min(left), t.min(top), r.max(right), b.max(bottom)),
        });
    }
    let (left, top, right, bottom) = bounds?;
    Some(RecordRect {
        x: i32::try_from(left).ok()?,
        y: i32::try_from(top).ok()?,
        width: i32::try_from(right - left).ok()?,
        height: i32::try_from(bottom - top).ok()?,
    })
}

/// #463 SEL-2L-a: whether the shared read `shared` over `region` gives the OCR target `target` its
/// text, as the kernel decides it (the recognition pack's `CandidateSharedOcr::reads_text_of` and
/// its count of the calls a shared read serves): a target without `locate` whose `languages`,
/// `model_ref`, `model_sha256` and `preprocess` are the read's, whose region is a rectangle that
/// lies inside the read's. #463 SEL-2L-rows: on a `repeated_anchor` layout the kernel's test is the
/// members alone (its read covers the readable band, and only a row inside the band is read, its
/// name region inside the row); a scrolling select's name target, at the name region of the
/// list's first screen, lies inside the list too, so the one test holds for both kinds.
pub(crate) fn shared_read_serves(shared: &Value, region: RecordRect, target: &Value) -> bool {
    let inside = target["region"]["mode"] == "rect"
        && serde_json::from_value::<RecordRect>(target["region"]["rect"].clone())
            .is_ok_and(|rect| super::frames::rect_contains(region, rect));
    inside
        && target.get("locate").is_none()
        && ["languages", "model_ref", "model_sha256", "preprocess"]
            .into_iter()
            .all(|member| target.get(member) == shared.get(member))
}

/// #463 R1: the policy document of a select with `allowed` as its one gate's values: the
/// `enum_string` field `name` over the names, the gate `wanted.<name>` keeping `allowed` and
/// dropping an unknown name, `none_allowed` with one required candidate, the lowest candidate id
/// first, and the `on_empty` key as the `empty` outcome key. #463 S2-6 fix round 1: the package's
/// document is [`choice_policy_document`], which reads the wanted value from the package's
/// variable and is built on this one; this one with the pressed name as `allowed` is what the
/// mark-time self-test and self-check item 8 decide the pressed name with.
pub(crate) fn select_policy_document(
    plan: &Plan,
    step: &PlanStep,
    select: &SelectSpec,
    allowed: &str,
) -> Value {
    let base = format!("{}_step_{}", plan.task_id, plan.numbered(step.number));
    let mut fields = vec![json!({
        "name": SELECT_FEATURE,
        "value_type": {
            "type": "enum_string",
            "allowed": select.names.iter().map(|name| name.id.as_str()).collect::<Vec<_>>()
        }
    })];
    let mut gates = vec![json!({
        "gate_id": format!("wanted.{}", select.wanted.name),
        "predicate": {
            "kind": "string_in",
            "value": {"source": "field", "field": SELECT_FEATURE},
            "allowed": [allowed]
        },
        "on_unknown": {"kind": "drop_candidate"}
    })];
    // #482 S1: a boolean field and a gate per check, after the name's.
    fields.extend(super::checks::check_fields(select));
    gates.extend(super::checks::check_gates(select));
    json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": plan.operation_id(step),
        "applies_to": {
            "candidate_layout_id": plan.select_layout_id(step),
            "outcome_keys": {
                "selected": format!("{base}_selected"),
                "empty": on_empty_key(&plan.task_id, select),
                "insufficient": format!("{base}_insufficient"),
                "ambiguous": format!("{base}_ambiguous"),
                "unknown": format!("{base}_unknown")
            }
        },
        "fields": fields,
        "facts": [],
        "gates": gates,
        "scoring": [],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    })
}

/// #463 S2-6 (`contracts/lab-recording.md`, "Marking a choice first"; fix round 1: of every
/// select step, marked as a choice or not): the policy document of a select step's package: R1's
/// document ([`select_policy_document`]) whose wanted value is the package's variable of its name,
/// as a run is handed it: the record list `session.dispatch.parameter.<name>` of rows
/// `{key, rank}` (rank from 1). The one gate `wanted.<name>` keeps a name the list holds
/// (`keyed_fact` rank at least 1, absent 0; `abort_evaluation`, as a gate that reads a record list
/// declares) and the term `rank.<name>` (weight −1000) puts the first of the order first. With the
/// variable's default `[default]` it keeps what R1's gate kept.
fn choice_policy_document(plan: &Plan, step: &PlanStep, select: &SelectSpec) -> Value {
    let mut document = select_policy_document(plan, step, select, select.wanted.first());
    for (member, value) in variable_policy_members(&select.wanted.name) {
        document[member] = value;
    }
    with_check_gates(document, select)
}

/// #482 S1: `document`, whose `gates` the wanted value's members gave, with the gates of the
/// select's checks after them; a select without checks keeps the document as it is.
fn with_check_gates(mut document: Value, select: &SelectSpec) -> Value {
    if let Some(gates) = document.get_mut("gates").and_then(Value::as_array_mut) {
        gates.extend(super::checks::check_gates(select));
    }
    document
}

/// #463 SEL-F: the three members of a select's policy document that its wanted value decides, in
/// the order the document holds them; the rest of the document is R1's
/// ([`select_policy_document`]) in both forms.
pub(crate) const WANTED_POLICY_MEMBERS: [&str; 3] = ["facts", "gates", "scoring"];

/// #463 S2-6 fix round 1, the members [`choice_policy_document`] writes for the variable `wanted`
/// (#463 SEL-F: one function, which the package route, `select_fix`, compares a package's
/// document with): `facts`, the record list `session.dispatch.parameter.<wanted>` of rows
/// `{key, rank}`; `gates`, `wanted.<wanted>` keeping a name the list holds (`keyed_fact` rank at
/// least 1, absent 0; `abort_evaluation`, as a gate that reads a record list declares); `scoring`,
/// the term `rank.<wanted>` (weight −1000) that puts the first of the order first.
pub(crate) fn variable_policy_members(wanted: &str) -> [(&'static str, Value); 3] {
    let fact_key = format!("{VARIABLE_FACT_KEY_PREFIX}{wanted}");
    let rank = json!({
        "source": "keyed_fact",
        "fact_key": fact_key,
        "key_field": SELECT_FEATURE,
        "value_column": ORDERED_VARIABLE_RANK_COLUMN,
        "absent": {"type": "integer", "value": 0}
    });
    [
        (
            WANTED_POLICY_MEMBERS[0],
            json!([{
                "fact_key": fact_key,
                "max_age_ms": MAX_FACT_TTL_MS,
                "minimum_confidence_milli": 1000,
                "value_type": {
                    "type": "record_list",
                    "key_column": ORDERED_VARIABLE_KEY_COLUMN,
                    "columns": {ORDERED_VARIABLE_RANK_COLUMN: {"type": "integer"}}
                }
            }]),
        ),
        (
            WANTED_POLICY_MEMBERS[1],
            json!([{
                "gate_id": format!("wanted.{wanted}"),
                "predicate": {"kind": "integer_at_least", "value": rank, "threshold": 1},
                "on_unknown": {"kind": "abort_evaluation"}
            }]),
        ),
        (
            WANTED_POLICY_MEMBERS[2],
            json!([{
                "term_id": format!("rank.{wanted}"),
                "value": rank,
                "transform": {"kind": "identity"},
                "weight_milli": -1000,
                "on_unknown": {"kind": "abort_evaluation"}
            }]),
        ),
    ]
}

/// #463 SEL-F, the members [`fixed_policy_document`] writes for the wanted value `wanted` fixed to
/// `fixed` (one function, which the package route, `select_fix`, writes a converted package's
/// document with): no fact; the gate `wanted.<wanted>` keeping the fixed names (`string_in` over
/// the field `name`, the literals; an unknown name dropped, as R1's); the term `rank.<wanted>`
/// (weight −1000) that scores each by its place in the order through a `lookup` of those literals,
/// 1 for the first, so that the first the screen shows is chosen.
pub(crate) fn fixed_policy_members(wanted: &str, fixed: &[&str]) -> [(&'static str, Value); 3] {
    let entries = fixed
        .iter()
        .zip(1_i64..)
        .map(|(name, rank)| json!({"key": {"type": "string", "value": name}, "value_milli": rank}))
        .collect::<Vec<_>>();
    [
        (WANTED_POLICY_MEMBERS[0], json!([])),
        (
            WANTED_POLICY_MEMBERS[1],
            json!([{
                "gate_id": format!("wanted.{wanted}"),
                "predicate": {
                    "kind": "string_in",
                    "value": {"source": "field", "field": SELECT_FEATURE},
                    "allowed": fixed
                },
                "on_unknown": {"kind": "drop_candidate"}
            }]),
        ),
        (
            WANTED_POLICY_MEMBERS[2],
            json!([{
                "term_id": format!("rank.{wanted}"),
                "value": {"source": "field", "field": SELECT_FEATURE},
                "transform": {"kind": "lookup", "entries": entries},
                "weight_milli": -1000,
                "on_unknown": {"kind": "drop_candidate"}
            }]),
        ),
    ]
}

/// #463 S2-6: the package variable of the wanted value of a select step (fix round 1: of every
/// one, marked as a choice or not; `contracts/package-variables.md`, "The declaration"): `ordered`,
/// its name `wanted.name`, its options the names in their order (each its id, titled by its first
/// alias that fits a title, else its id), one to `min(32, names)` of them in an order of
/// preference, its default the one name `wanted.default`; its texts are under the package's locale
/// and made of what the recording holds.
fn choice_variable_json(plan: &Plan, select: &SelectSpec) -> Value {
    // #500 SEEK-REC: a paged choice's variable is one key a rule gives.
    if super::scan::seeks_page(select) {
        return rule_variable_declaration(&plan.locale, &select.names, &select.wanted.name, 1);
    }
    // LAB-SELECT-B: a variable a rule gives as the select's wanted says, its count as a default's.
    if select.wanted.rule_given() {
        return rule_variable_declaration(
            &plan.locale,
            &select.names,
            &select.wanted.name,
            most_names(&select.names),
        );
    }
    variable_declaration(
        &plan.locale,
        &select.names,
        &select.wanted.name,
        select.wanted.first(),
    )
}

/// The most names a value of a select's variable holds: `min(32, names)`.
fn most_names(names: &[SelectNameSpec]) -> u64 {
    u64::try_from(names.len())
        .unwrap_or(MAX_GOAL_ORDERED_COUNT)
        .min(MAX_GOAL_ORDERED_COUNT)
}

/// #500 SEEK-REC (`contracts/lab-recording.md`, "A paged choice: straight to the wanted page"):
/// the variable of a paged choice: `ordered` as [`variable_declaration`] writes one (its name, its
/// title, its options the names), but one key at a time (`min_count` and `max_count` 1, the one key
/// its scan seeks the page of) and given by a rule (`given_by: "rule"`), so with no default.
/// LAB-SELECT-B (`contracts/lab-recording.md`, "A variable a rule gives"): one function, which
/// writes the variable of a select whose wanted says a rule gives it too, `max_count` then the
/// count a variable with a default holds, `min(32, names)`.
fn rule_variable_declaration(
    locale: &str,
    names: &[SelectNameSpec],
    wanted: &str,
    max_count: u64,
) -> Value {
    let text = |value: &str| {
        let mut text = Map::new();
        text.insert(locale.to_owned(), json!(value));
        Value::Object(text)
    };
    let options = names
        .iter()
        .map(|name| {
            let title = name
                .aliases
                .iter()
                .find(|alias| (1..=MAX_PACK_CATALOG_TITLE_BYTES).contains(&alias.len()))
                .map_or(name.id.as_str(), String::as_str);
            json!({"value": name.id, "title": text(title)})
        })
        .collect::<Vec<_>>();
    json!({
        "name": wanted,
        "type": "ordered",
        "title": text(wanted),
        "options": options,
        "min_count": 1,
        "max_count": max_count,
        "given_by": "rule"
    })
}

/// #463 SEL-F: the declaration [`choice_variable_json`] writes, from what it is made of: the
/// package's `locale`, the select's `names` (each its id and aliases), the variable's name
/// `wanted` and its one default name `default`. One function, which the package route
/// (`select_fix`) compares a package's declaration with.
pub(crate) fn variable_declaration(
    locale: &str,
    names: &[SelectNameSpec],
    wanted: &str,
    default: &str,
) -> Value {
    let text = |value: &str| {
        let mut text = Map::new();
        text.insert(locale.to_owned(), json!(value));
        Value::Object(text)
    };
    let options = names
        .iter()
        .map(|name| {
            let title = name
                .aliases
                .iter()
                .find(|alias| (1..=MAX_PACK_CATALOG_TITLE_BYTES).contains(&alias.len()))
                .map_or(name.id.as_str(), String::as_str);
            json!({"value": name.id, "title": text(title)})
        })
        .collect::<Vec<_>>();
    json!({
        "name": wanted,
        "type": "ordered",
        "title": text(wanted),
        "options": options,
        "min_count": 1,
        "max_count": most_names(names),
        "default": [default]
    })
}

/// #463 SEL-F (`contracts/lab-recording.md`, "A select the package fixes"): the policy document of
/// a select step whose wanted item the package fixes (`wanted.fixed`): R1's document
/// ([`select_policy_document`]) with the members [`fixed_policy_members`] writes. It declares no
/// fact: the package declares no variable for the step. With one fixed name it keeps what the
/// variable form keeps with that default and no value handed.
fn fixed_policy_document(plan: &Plan, step: &PlanStep, select: &SelectSpec) -> Value {
    let mut document = select_policy_document(plan, step, select, select.wanted.first());
    for (member, value) in fixed_policy_members(&select.wanted.name, &select.wanted.looked_for()) {
        document[member] = value;
    }
    with_check_gates(document, select)
}

/// #463 SEL-F: the policy document of a select step's package: [`fixed_policy_document`] for a
/// select whose wanted item the package fixes, else the variable form, [`choice_policy_document`]
/// (#463 S2-6 fix round 1).
fn package_policy_document(plan: &Plan, step: &PlanStep, select: &SelectSpec) -> Value {
    if select.wanted.is_fixed() {
        fixed_policy_document(plan, step, select)
    } else {
        choice_policy_document(plan, step, select)
    }
}

/// #463 R1: the `select` of a select step's operation: its layout, its policy document, its
/// `on_empty` key (#463 S2-9b: none for a scrolling select straight to the wanted item without an
/// end mark, beside whose scan the kernel refuses it; #482 L1: none for the select that opens each
/// round of the loop, whose empty decision is the loop's exit; LAB-SELECT-B: but one of a loop that
/// declares `empty_ends_run`, whose empty decision ends the run, the kernel's LOOP-EMPTY, `package`
/// 40) and, when declared, its confirmation.
fn select_json(plan: &Plan, step: &PlanStep, select: &SelectSpec) -> Value {
    let mut declaration = Map::new();
    declaration.insert("layout_id".into(), json!(plan.select_layout_id(step)));
    declaration.insert(
        "policy".into(),
        json!({"path": plan.select_policy_path(step)}),
    );
    if let Some(key) = empty_end_key(&plan.task_id, select, plan.empty_ends_loop(step)) {
        declaration.insert("on_empty".into(), json!({"outcome_key": key}));
    }
    if let Some(confirm) = select.confirm {
        declaration.insert(
            "confirm".into(),
            json!(match confirm {
                SelectConfirmSpec::CandidateSet => "candidate_set",
                SelectConfirmSpec::Decision => "decision",
            }),
        );
    }
    Value::Object(declaration)
}

/// #463 R1: the probe package a select step's mark-time self-test admits: the step alone as
/// `record stop` generates it, its page with every mark the page names (`marks`: the step's own
/// marks, its reused and forbidden marks and their check members), its select operation, and a
/// destination page that never passes (two color marks on one pixel, one black and one white,
/// both within a distance of 1), so that the step's page is the one page that can pass on its
/// frames. The budgets are the largest a package declares: a budget is checked by `record stop`,
/// never when a mark is recorded.
pub(crate) fn select_probe_plan(
    recording: &LabRecording,
    step: &RecordingStep,
    marks: Vec<RecordedMark>,
) -> LabResult<Plan> {
    let size = recording.coordinate_space.ok_or_else(|| {
        blocked(
            "record_step_frame_missing",
            "the recording has no frame, so it has no coordinate space",
        )
    })?;
    let mut probe = step.clone();
    probe.optional = None;
    probe.transition = None;
    let mut by_id = marks
        .into_iter()
        .map(|mark| (mark.id.clone(), mark))
        .collect::<BTreeMap<_, _>>();
    let impossible = [
        (PROBE_DARK_MARK, [0_u8, 0, 0]),
        (PROBE_LIGHT_MARK, [255_u8, 255, 255]),
    ]
    .map(|(id, expected)| RecordedMark {
        id: id.to_string(),
        family: MarkFamily::Color,
        step: u32::MAX,
        transition_of: None,
        region: Some(RecordRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        }),
        search: None,
        threshold: None,
        metric: None,
        crop: None,
        expected: Some(expected),
        max_distance: Some(1.0),
        columns: None,
        rows: None,
        cells: None,
        exclude_cells: None,
        max_mean_milli: None,
        max_cell: None,
        ocr: None,
        all_of: None,
        any_of: None,
        scales: None,
        mask: None,
        unique: None,
        value_test: None,
        reading: None,
        identity_of: None,
        self_test: SelfTest {
            status: SelfTestStatus::NotEvaluated,
            reason: None,
            frames: 0,
            single_sample: false,
            min_score: None,
            margin: None,
            matched_rect: None,
            location_ambiguous: None,
            max_observed_distance: None,
            mean_milli: None,
            max_cell: None,
            members: None,
            matched_scales_milli: None,
        },
        created_at_unix_ms: 0,
        initiator: String::new(),
    });
    // LINEAR-IDENTITY: the mark of the next step that reads the select's choice back, whose target
    // the select's operation names (`expect_identity`) as `record stop` generates it; it is no mark
    // of the step's page. It stands on the probe's destination step, as on the package's next
    // step, where `Plan::identity_mark_of` finds it.
    let reader = if probe.select.is_some() {
        effective_steps(recording)
            .into_iter()
            .flat_map(|other| other.marks.iter())
            .find(|mark| mark.identity_of == Some(probe.index))
            .cloned()
    } else {
        None
    };
    if let Some(reader) = &reader {
        by_id
            .entry(reader.id.clone())
            .or_insert_with(|| reader.clone());
    }
    let mut emitted = probe
        .marks
        .iter()
        .map(|mark| mark.id.clone())
        .collect::<Vec<_>>();
    for id in by_id.keys() {
        if !emitted.contains(id) {
            emitted.push(id.clone());
        }
    }
    for mark in impossible {
        emitted.push(mark.id.clone());
        by_id.insert(mark.id.clone(), mark);
    }
    let width = 2;
    let page = match &probe.page {
        Some(name) => format!("step_01_{name}"),
        None => "step_01".to_string(),
    };
    let required = required_ids(&probe.marks, &probe.reused, &by_id);
    let anchor_pages = probe
        .anchor
        .iter()
        .map(|anchor| (anchor.clone(), page.clone()))
        .collect::<BTreeMap<_, _>>();
    let first = PlanStep {
        number: 1,
        page: Some(page),
        required,
        forbidden: probe.forbidden.clone(),
        anchor: probe.anchor.clone(),
        transition_page: None,
        transition_required: Vec::new(),
        step: probe,
    };
    let end = RecordingStep {
        index: u32::MAX,
        page: None,
        dropped: false,
        converted_to_transition: false,
        frames: Vec::new(),
        marks: reader.into_iter().collect(),
        reused: Vec::new(),
        click: None,
        click_guard: None,
        application: None,
        optional: None,
        forbidden: Vec::new(),
        anchor: None,
        select: None,
        choice: None,
        inserted_after: None,
        inserted_before: None,
        presses: None,
        folded_into: None,
        scan_fold: None,
        key: None,
        transition: None,
        closed: true,
        closed_by: None,
        initiator: String::new(),
    };
    let last = PlanStep {
        number: 2,
        page: Some("step_02".to_string()),
        required: vec![PROBE_DARK_MARK.to_string(), PROBE_LIGHT_MARK.to_string()],
        forbidden: Vec::new(),
        anchor: None,
        transition_page: None,
        transition_required: Vec::new(),
        step: end,
    };
    Ok(Plan {
        record_id: recording.record_id.clone(),
        task_id: recording.task_id.clone(),
        game: PROBE_GAME.to_string(),
        server: PROBE_SERVER.to_string(),
        locale: PROBE_LOCALE.to_string(),
        package_id: format!("{PROBE_GAME}.{PROBE_SERVER}.{}", recording.task_id),
        requires: None,
        size,
        defaults: recording.defaults.clone(),
        generated_at_unix_ms: recording.updated_at_unix_ms,
        steps: vec![first, last],
        runs: Vec::new(),
        marks: by_id,
        emitted,
        anchor_pages,
        width,
        arrival_timeout_ms: MAX_STEP_TIMEOUT_MS,
        application_arrival_timeout_ms: DEFAULT_APPLICATION_ARRIVAL_TIMEOUT_MS,
        step_timeout_ms: MAX_STEP_TIMEOUT_MS,
        timeout_ms: MAX_TIMEOUT_MS,
        warnings: Vec::new(),
        needs_review: Vec::new(),
        endings: Vec::new(),
        // #463 PRIV-3: a probe package is written nowhere and made no case of.
        destination: RecordDestination::Public,
        step_loop: None,
        again: None,
    })
}

/// #463 R1: the probe package's game, server and locale; it names no game.
const PROBE_GAME: &str = "lab_probe";
const PROBE_SERVER: &str = "probe";
const PROBE_LOCALE: &str = "en-US";
/// #463 R1: the two color marks of the probe's destination page, which never pass together; the
/// prefix `select/` is reserved, so no recorded mark takes either id.
const PROBE_DARK_MARK: &str = "select/probe_dark";
const PROBE_LIGHT_MARK: &str = "select/probe_light";

fn operation_json(plan: &Plan, index: usize) -> LabResult<Value> {
    let step = &plan.steps[index];
    let next_page = plan.next_page(index)?;
    let id = plan.operation_id(step);
    let mut operation = Map::new();
    operation.insert("id".into(), json!(id));
    let mut provenance = Map::new();
    provenance.insert("source".into(), json!("lab_record"));
    provenance.insert("record_id".into(), json!(plan.record_id));
    provenance.insert("step".into(), json!(step.number));
    provenance.insert("record_index".into(), json!(step.step.index));
    if let Some(primary) = step.primary() {
        provenance.insert("frame_sha256".into(), json!(primary.sha256));
    }
    if let Some(application) = &step.step.application {
        operation.insert(
            "purpose".into(),
            json!(format!(
                "Lab recording step {} (application {})",
                step.number, application.action
            )),
        );
        operation.insert(
            "from".into(),
            json!(step.page.clone().unwrap_or_else(|| "any".to_string())),
        );
        operation.insert("to".into(), json!(next_page));
        operation.insert("application".into(), json!({"action": application.action}));
        operation.insert(
            "expect_after".into(),
            json!({
                "page_id": next_page,
                "timeout_ms": plan.application_arrival_timeout_ms,
                "interval_ms": ARRIVAL_INTERVAL_MS
            }),
        );
        operation.insert("post_delay_ms".into(), json!(APPLICATION_POST_DELAY_MS));
        provenance.insert(
            "application".into(),
            json!({
                "source": application.source,
                "request_id": application.executed.as_ref().map(|executed| executed.request_id.clone())
            }),
        );
    } else if let Some(key) = &step.step.key {
        key_operation(plan, step, key, next_page, &mut operation, &mut provenance)?;
    } else if let Some(select) = &step.step.select {
        // #463 R1: a select step chooses in its list of fixed slots by the names read there and
        // taps the chosen slot once; it has no click of its own, declares no retry and needs a
        // guard, from its page's required marks as a click step's.
        let page = step.page_id()?.to_string();
        operation.insert(
            "purpose".into(),
            json!(format!("Lab recording step {} (select)", step.number)),
        );
        operation.insert("from".into(), json!(page));
        operation.insert("to".into(), json!(next_page));
        let mut declared = select_json(plan, step, &select.declaration);
        // #463 S2-9a: a scrolling select declares its scan.
        if let Some(scan) = &select.scan {
            super::scan::add_scan_member(&mut declared, plan, step, &select.declaration, scan)?;
        }
        operation.insert("select".into(), declared);
        let guard = guard_json(plan, step, &page)?.ok_or_else(|| {
            select_invalid(
                Some(step.step.index),
                SelectProblem::GuardMissing,
                format!(
                    "step {} selects in a list, and a select step needs a guard: its page has no \
                     template, color, color digest or check mark (a page with only OCR marks \
                     gives none); add a mark that recognizes the screen, for example a template \
                     of its title",
                    step.step.index
                ),
            )
        })?;
        operation.insert("guard".into(), guard);
        let mut expect_after = json!({
            "page_id": next_page,
            "timeout_ms": plan.arrival_timeout_ms,
            "interval_ms": ARRIVAL_INTERVAL_MS
        });
        // LINEAR-IDENTITY (`contracts/linear-steps.md`, "Reading the choice back"): the mark of
        // the next step that reads this select's choice back is read after the arrival, on the
        // destination page, and compared with what this step's own tap chose.
        if let Some(reader) = plan.identity_mark_of(step) {
            expect_after["expect_identity"] = json!({
                "choice_of": id,
                "target_id": plan.target_id(&reader.id)
            });
        }
        operation.insert("expect_after".into(), expect_after);
        operation.insert("post_delay_ms".into(), json!(CLICK_POST_DELAY_MS));
        provenance.insert(
            "select".into(),
            json!({
                "pressed": select.declaration.pressed_name(),
                "wanted": select.declaration.wanted
            }),
        );
    } else {
        let click = step.step.click.as_ref().ok_or_else(|| {
            blocked(
                "record_step_click_missing",
                format!("step {} has no effect", step.step.index),
            )
        })?;
        let page = step.page.clone().ok_or_else(|| {
            blocked(
                "record_step_frame_missing",
                format!("step {} has a click but no page", step.step.index),
            )
        })?;
        // #506 T2: a press step stays on its page (its `next_page` is its page, the step after it
        // being the step it presses before) and says how often it presses.
        let purpose = match step.step.inserted_before {
            Some(before) => format!(
                "Lab recording step {} (press before recorded step {before})",
                step.number
            ),
            None => format!("Lab recording step {}", step.number),
        };
        operation.insert("purpose".into(), json!(purpose));
        operation.insert("from".into(), json!(page));
        operation.insert("to".into(), json!(next_page));
        operation.insert("click".into(), click_json(plan, click)?);
        match guard_json(plan, step, &page)? {
            Some(guard) => {
                operation.insert("guard".into(), guard);
            }
            None => {
                operation.insert("unguarded_trusted_coordinate".into(), json!(true));
            }
        }
        // #463 L2: the guard of a click on located text is evaluated again on one fresh frame of
        // the step's page, and the input is drawn from that frame (`linear-steps.md`, Workflow
        // #411 B12): the name is found again just before it is pressed.
        if follows_located_text(plan, step)? {
            operation.insert("input_recheck".into(), json!({"kind": "fresh_frame"}));
        }
        operation.insert(
            "expect_after".into(),
            json!({
                "page_id": next_page,
                "timeout_ms": plan.arrival_timeout_ms,
                "interval_ms": ARRIVAL_INTERVAL_MS
            }),
        );
        operation.insert("post_delay_ms".into(), json!(CLICK_POST_DELAY_MS));
        if let Some(retry) = &click.retry {
            operation.insert("retryable".into(), json!(true));
            operation.insert("max_attempts".into(), json!(retry.max_attempts));
            operation.insert("retry_interval_ms".into(), json!(retry.interval_ms));
        }
        if let Some(presses) = step.step.presses {
            operation.insert("presses".into(), json!(presses));
        }
    }
    // Workflow #339: the step's page may not appear; the operation is then skipped.
    if let Some(optional) = &step.step.optional {
        operation.insert("optional".into(), json!({"settle_ms": optional.settle_ms}));
        provenance.insert("optional".into(), optional_provenance(optional));
    }
    if let Some(transition) = transition_json(step) {
        operation.insert("transition".into(), transition);
    }
    operation.insert("provenance".into(), Value::Object(provenance));
    Ok(Value::Object(operation))
}

/// #463 KR-1 (`contracts/lab-recording.md`, "Key steps"; `contracts/linear-steps.md`, "Key steps"):
/// the members of the operation of the key step `step`, whose effect is `key`: from its page to
/// `next_page`, the key, its guard (fix round 1: by a click step's rule, [`guard_target`]; a key
/// step without one never comes here, [`key_guards`] lists it, and should one come the refusal is
/// that pre-check's), the arrival at the next page and the post-input wait of a click; no click,
/// no retry, no input recheck. Its provenance says whether the key replaced a recorded click.
fn key_operation(
    plan: &Plan,
    step: &PlanStep,
    key: &RecordedKey,
    next_page: &str,
    operation: &mut Map<String, Value>,
    provenance: &mut Map<String, Value>,
) -> LabResult<()> {
    let page = step.page_id()?.to_string();
    operation.insert(
        "purpose".into(),
        json!(format!(
            "Lab recording step {} (key {})",
            step.number, key.key
        )),
    );
    operation.insert("from".into(), json!(page));
    operation.insert("to".into(), json!(next_page));
    operation.insert("key".into(), json!({"key": key.key}));
    let guard = guard_json(plan, step, &page)?.ok_or_else(|| key_guard_missing(step))?;
    operation.insert("guard".into(), guard);
    operation.insert(
        "expect_after".into(),
        json!({
            "page_id": next_page,
            "timeout_ms": plan.arrival_timeout_ms,
            "interval_ms": ARRIVAL_INTERVAL_MS
        }),
    );
    operation.insert("post_delay_ms".into(), json!(CLICK_POST_DELAY_MS));
    provenance.insert(
        "key".into(),
        json!({"key": key.key, "replaced_click": key.replaced.is_some()}),
    );
    Ok(())
}

/// The click of a click step: the recorded rectangle, or (Workflow #396 REC-4) the box of the
/// template it follows (`target`) or that box's corner plus the recorded offset (`offset`).
/// Never `target_center`, which clicks one fixed point. Workflow #390 LAB-2: a drag is a `drag`
/// click from the recorded rectangle to its destination, a long press (Workflow #390 lpbox) a
/// `long_press` click with the recorded rectangle as its click box, and (#411 Lab BD) a brake
/// drag a `single_touch_drag_with_vertical_brake_v1` click from the recorded rectangle to its
/// corner box.
fn click_json(plan: &Plan, click: &StepClick) -> LabResult<Value> {
    match click.gesture {
        Some(ClickGesture::Drag { to, duration_ms }) => {
            return Ok(json!({
                "kind": "drag",
                "from": rect_json(click.rect),
                "to": rect_json(to),
                "duration_ms": duration_ms
            }));
        }
        Some(ClickGesture::LongPress { duration_ms }) => {
            return Ok(json!({
                "kind": "long_press",
                "x": click.rect.x,
                "y": click.rect.y,
                "width": click.rect.width,
                "height": click.rect.height,
                "duration_ms": duration_ms
            }));
        }
        // #411 Lab BD: a brake drag is the source form of the click, from the recorded
        // rectangle to the corner box, with the Runtime's fixed timings.
        Some(ClickGesture::SingleTouchDragWithVerticalBrakeV1 { corner }) => {
            return Ok(json!({
                "kind": "single_touch_drag_with_vertical_brake_v1",
                "from": rect_json(click.rect),
                "corner": rect_json(corner),
                "horizontal_duration_ms": SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS,
                "corner_hold_ms": SEGMENTED_SWIPE_CORNER_HOLD_MS,
                "brake_distance_px": SEGMENTED_SWIPE_BRAKE_DISTANCE_PX,
                "brake_duration_ms": SEGMENTED_SWIPE_BRAKE_DURATION_MS
            }));
        }
        // Workflow #406 T4: a path drag is the source form of the click, the recorded rectangle
        // as its box (compiled to `box_rect`) with its numbers.
        Some(ClickGesture::SingleTouchPathDragV1 {
            turns,
            min_segment_px,
            duration_ms,
            corner_hold_ms,
        }) => {
            return Ok(json!({
                "kind": "single_touch_path_drag_v1",
                "box": rect_json(click.rect),
                "turns": turns,
                "min_segment_px": min_segment_px,
                "duration_ms": duration_ms,
                "corner_hold_ms": corner_hold_ms
            }));
        }
        None => {}
    }
    let Some(follow) = &click.follow else {
        return Ok(json!({
            "kind": "rect",
            "x": click.rect.x,
            "y": click.rect.y,
            "width": click.rect.width,
            "height": click.rect.height
        }));
    };
    // Workflow #390 LAB-2: a followed template that anchors its page is named by its target.
    let target_id = plan.target_id(&follow.mark_id);
    match (follow.form, follow.offset) {
        (ClickFollowForm::Target, None) => Ok(json!({"kind": "target", "target_id": target_id})),
        (ClickFollowForm::Offset, Some(offset)) => Ok(json!({
            "kind": "offset",
            "target_id": target_id,
            "offset": rect_json(offset)
        })),
        _ => Err(invalid(
            "validation_failed",
            format!(
                "the click following '{}' has a target form with an offset, or an offset form \
                 without one",
                follow.mark_id
            ),
        )),
    }
}

/// #506 T3 (`contracts/linear-steps.md`, "A bounded loop"): the entry task's `loop` of the
/// recording's loop: the operations of its first and last steps, its rounds at most, the time of a
/// round and, where it declares one, `continue` present on the target of its mark. #482 R2: and,
/// where it declares them, its `reads`, the ids of the readings as the recording names them, which
/// are the ids of the task's `resource_readings` entries ([`resource_readings`]).
fn loop_json(plan: &Plan, looped: &PlanLoop) -> Value {
    let mut member = Map::new();
    member.insert(
        "first".into(),
        json!(plan.operation_id(&plan.steps[looped.places.first])),
    );
    member.insert(
        "last".into(),
        json!(plan.operation_id(&plan.steps[looped.places.last])),
    );
    member.insert(
        "rounds".into(),
        json!({"at_most": looped.declared.rounds_at_most}),
    );
    member.insert("round_ms".into(), json!(looped.declared.round_ms));
    if let Some(mark) = &looped.declared.continue_mark {
        member.insert("continue".into(), json!({"present": plan.target_id(mark)}));
    }
    if let Some(reads) = &looped.declared.reads {
        member.insert("reads".into(), json!(reads));
    }
    Value::Object(member)
}

/// LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"): the entry task's `again` of the
/// recording's again: the operations of its first and last steps, its rounds and its settle, the
/// four members the declaration gate requires; the frames it was given are no member of it.
fn again_json(plan: &Plan, again: &PlanAgain) -> Value {
    json!({
        "first": plan.operation_id(&plan.steps[again.places.first]),
        "last": plan.operation_id(&plan.steps[again.places.last]),
        "at_most": again.declared.at_most,
        "settle_ms": again.declared.settle_ms
    })
}

/// #482 R1 (`contracts/lab-recording.md`, "Reading a number"): the entry task's
/// `resource_readings`, one per generated mark that declares a reading, in package order (the
/// steps' own marks, then the endings'): its target the mark's OCR target, its page the one the
/// mark recognizes (its step's, which a press step takes from the step it presses before; its
/// ending's). The step that takes the loop page generates none of its own marks, so none of their
/// readings. A run only passes through a page transition and reads no mark there, so a mark of one
/// declares none (`record mark` refuses it): one that does is `validation_failed`, never left
/// unread. The kernel's admission judges the entries as a task's.
fn resource_readings(plan: &Plan) -> LabResult<Vec<ResourceReadingDeclaration>> {
    let mut readings = Vec::new();
    for step in &plan.steps {
        for mark in &step.step.marks {
            if let Some(reading) = &mark.reading {
                readings.push(reading_declaration(
                    &plan.target_id(&mark.id),
                    step.page_id()?,
                    reading,
                ));
            }
        }
        if let Some(StepTransition::Page { marks, .. }) = &step.step.transition
            && let Some(mark) = marks.iter().find(|mark| mark.reading.is_some())
        {
            return Err(with_details(
                invalid(
                    "validation_failed",
                    format!(
                        "mark '{}' of the page transition of step {} declares a reading, which a \
                         run never reads there",
                        mark.id, step.step.index
                    ),
                ),
                json!({"mark": mark.id, "reason": "on_transition"}),
            ));
        }
    }
    for ending in &plan.endings {
        for mark in &ending.ending.marks {
            if let Some(reading) = &mark.reading {
                readings.push(reading_declaration(
                    &plan.target_id(&mark.id),
                    &ending.page,
                    reading,
                ));
            }
        }
    }
    Ok(readings)
}

/// Each page's rule: its required marks and (Workflow #390 LAB-2) the marks it forbids, named by
/// their targets. A page's own anchor is not listed: the anchor declares the page and the page
/// requires its target `page/<page>` without a rule; a page whose rule would be empty has none.
fn page_rules(plan: &Plan) -> Map<String, Value> {
    let targets = |ids: &[String], anchor: Option<&String>| {
        ids.iter()
            .filter(|id| Some(*id) != anchor)
            .map(|id| plan.target_id(id))
            .collect::<Vec<_>>()
    };
    let mut rules = Map::new();
    // #506 T2: a press step's page is the next step's, whose rule that step writes. #506 T3: the
    // page the step after the loop's last takes is the loop's first step's, whose rule that step
    // writes; its page transition's rule is its own.
    for (index, step) in plan
        .steps
        .iter()
        .enumerate()
        .filter(|(_, step)| !step.is_press())
    {
        if let Some(page) = step.page.as_ref().filter(|_| !plan.takes_loop_page(index)) {
            let required = targets(step.required.as_slice(), step.anchor.as_ref());
            let forbidden = targets(step.forbidden.as_slice(), None);
            let mut rule = Map::new();
            if !required.is_empty() || step.anchor.is_none() {
                rule.insert("required".into(), json!(required));
            }
            if !forbidden.is_empty() {
                rule.insert("forbidden".into(), json!(forbidden));
            }
            if !rule.is_empty() {
                rules.insert(page.clone(), Value::Object(rule));
            }
        }
        if let Some(page) = &step.transition_page {
            rules.insert(
                page.clone(),
                json!({"required": targets(step.transition_required.as_slice(), None)}),
            );
        }
    }
    // #463 R2: an ending's page requires its marks.
    for ending in &plan.endings {
        rules.insert(
            ending.page.clone(),
            json!({"required": targets(ending.required.as_slice(), None)}),
        );
    }
    rules
}

/// The bytes of one package document as `record stop` writes it: pretty JSON and a final line feed
/// (#463 SEL-F: the package route, `select_fix`, writes the documents it changes so too).
pub(crate) fn pretty(value: &Value) -> LabResult<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| {
        invalid(
            "validation_failed",
            format!("failed to encode a package document: {error}"),
        )
    })?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// The content table of the package (section 4.5): control.json, resources.json, task.json
/// and the template crops. `checks` carries the self-check results the provenance records
/// (`warnings`, `arrival_by_time_window`, `cross_check`); the first pass has none.
pub(crate) fn render(
    plan: &Plan,
    checks: Option<&Map<String, Value>>,
    crops: &BTreeMap<String, Vec<u8>>,
) -> LabResult<BTreeMap<String, Vec<u8>>> {
    let first = plan
        .steps
        .first()
        .ok_or_else(|| invalid("validation_failed", "the package has no step"))?;
    let last = plan
        .steps
        .last()
        .ok_or_else(|| invalid("validation_failed", "the package has no step"))?;
    let target = last
        .page
        .clone()
        .ok_or_else(|| blocked("record_step_frame_missing", "the last step has no page"))?;
    let effect_steps = plan.effect_steps();
    let application_steps = plan
        .steps
        .iter()
        .filter(|step| step.step.application.is_some())
        .count();
    // #463 KR-1: a key step is no click step.
    let key_steps = plan
        .steps
        .iter()
        .filter(|step| step.step.key.is_some())
        .count();
    let click_steps = effect_steps - application_steps - key_steps;

    let mut control = Map::new();
    control.insert("schema_version".into(), json!(CONTROL_SCHEMA));
    control.insert("package_id".into(), json!(plan.package_id));
    control.insert("execution_mode".into(), json!("linear_steps"));
    control.insert("game".into(), json!(plan.game));
    control.insert("server".into(), json!(plan.server));
    control.insert(
        "resolution".into(),
        json!({"width": plan.size.width, "height": plan.size.height}),
    );
    control.insert("entry_task_id".into(), json!(plan.task_id));
    if let Some(requires) = &plan.requires {
        control.insert("prerequisite_package_id".into(), json!(requires));
    }
    control.insert("timeout_ms".into(), json!(plan.timeout_ms));
    control.insert("step_timeout_ms".into(), json!(plan.step_timeout_ms));
    control.insert("max_steps".into(), json!(effect_steps));
    // #463 S2-6 fix round 1: one variable per select step, its wanted value, in path order, marked
    // as a choice or not; the member is present only when the package has a select step. #463
    // SEL-F: none for a select whose wanted item the package fixes, so a package whose every
    // select is fixed declares no `variables`.
    let variables = plan
        .select_steps()
        .into_iter()
        .filter(|(_, select)| !select.declaration.wanted.is_fixed())
        .map(|(_, select)| choice_variable_json(plan, &select.declaration))
        .collect::<Vec<_>>();
    if !variables.is_empty() {
        control.insert("variables".into(), Value::Array(variables));
    }

    let resources = json!({"schema_version": "1.0", "resources": [], "resource_count": 0});

    let mut provenance = Map::new();
    provenance.insert("source".into(), json!("lab_record"));
    provenance.insert("record_id".into(), json!(plan.record_id));
    provenance.insert(
        "recording_schema".into(),
        json!(super::model::LAB_RECORDING_SCHEMA),
    );
    provenance.insert("generator".into(), json!("actinglab record stop"));
    provenance.insert(
        "generated_at_unix_ms".into(),
        json!(plan.generated_at_unix_ms),
    );
    provenance.insert(
        "steps".into(),
        Value::Array(
            plan.steps
                .iter()
                .map(|step| step_provenance(plan, step))
                .collect::<LabResult<Vec<_>>>()?,
        ),
    );
    // #463 R2: the endings, present only when the recording has one.
    if !plan.endings.is_empty() {
        provenance.insert(
            "endings".into(),
            Value::Array(
                plan.endings
                    .iter()
                    .map(|ending| ending_provenance(plan, ending))
                    .collect::<LabResult<Vec<_>>>()?,
            ),
        );
    }
    if let Some(checks) = checks {
        for (key, value) in checks {
            provenance.insert(key.clone(), value.clone());
        }
    }
    // #463 PRIV-3 (`contracts/lab-recording.md`, "A recording's destination"): a local recording's
    // package says so; a public one's carries no mark, and no mark means public. Admission asks of
    // `provenance` only that it is an object or null.
    if plan.destination == RecordDestination::Local {
        provenance.insert("destination".into(), json!(RecordDestination::Local.word()));
    }

    let mut task = Map::new();
    task.insert("schema_version".into(), json!(TASK_SCHEMA.as_str()));
    task.insert("task_id".into(), json!(plan.task_id));
    task.insert("game".into(), json!(plan.game));
    task.insert("server_scope".into(), json!([plan.server]));
    task.insert("locale".into(), json!(plan.locale));
    // #463 KR-1: the key steps are named only when the package has one.
    let keys = if key_steps == 0 {
        String::new()
    } else {
        format!(", {key_steps} key step(s)")
    };
    let goal = if application_steps == 0 {
        format!(
            "Lab recording {}: {click_steps} click step(s){keys}",
            plan.record_id
        )
    } else {
        format!(
            "Lab recording {}: {click_steps} click step(s), {application_steps} application \
             step(s){keys}",
            plan.record_id
        )
    };
    task.insert("goal".into(), json!(goal));
    task.insert("provenance".into(), Value::Object(provenance));
    task.insert(
        "coordinate_space".into(),
        json!({"width": plan.size.width, "height": plan.size.height}),
    );
    task.insert(
        "defaults".into(),
        json!({
            "template_threshold": plan.defaults.template_threshold,
            "color_max_distance": plan.defaults.color_max_distance,
            "match_metric": plan.defaults.match_metric
        }),
    );
    task.insert("timeout_ms".into(), json!(plan.timeout_ms));
    task.insert("max_steps".into(), json!(effect_steps));
    task.insert(
        "entry_page".into(),
        json!(first.page.clone().unwrap_or_else(|| "any".to_string())),
    );
    task.insert("target_page".into(), json!(target));
    // #463 R1: after the usual ending, one mapping per select step: its `on_empty` key on its
    // page, where an empty decision ends the run. #463 S2-9b: none for a select that declares no
    // `on_empty`: no run ends normally there, and its page mapped beside no `on_empty` would be a
    // terminal page on the path, which the kernel's admission refuses. #482 L1: so for the select
    // that opens each round of the loop, whose empty decision ends the loop, not the run.
    // LAB-SELECT-B: a loop that declares `empty_ends_run` maps its page, the loop page, to the key.
    let mut mappings = vec![json!({
        "outcome_key": done_key(&plan.task_id),
        "effect": "no_designated_effect",
        "terminal_pages": [target]
    })];
    let mut layouts = Vec::new();
    let mut policies = Vec::new();
    for (step, select) in plan.select_steps() {
        if let Some(key) = empty_end_key(
            &plan.task_id,
            &select.declaration,
            plan.empty_ends_loop(step),
        ) {
            mappings.push(json!({
                "outcome_key": key,
                "effect": "no_designated_effect",
                "terminal_pages": [step.page_id()?]
            }));
        }
        // #463 S2-9a: a scrolling select's layout is the repeated anchor of its rows.
        layouts.push(match &select.scan {
            Some(scan) => super::scan::layout_json(plan, step, &select.declaration, scan)?,
            None => select_layout_json(plan, step, &select.declaration)?,
        });
        // #463 S2-6 fix round 1: every select step reads its wanted value from the package's
        // variable, one policy form whether the step is marked as a choice or not. #463 SEL-F: a
        // select whose wanted item the package fixes compares the name with the fixed literals.
        policies.push((
            plan.select_policy_path(step),
            package_policy_document(plan, step, &select.declaration),
        ));
    }
    // #463 R2: after the select steps' mappings, one per ending: its key on its page.
    for ending in &plan.endings {
        mappings.push(json!({
            "outcome_key": ending.ending.outcome_key,
            "effect": "no_designated_effect",
            "terminal_pages": [ending.page]
        }));
    }
    task.insert("scheduling_outcome".into(), json!({"mappings": mappings}));
    for (name, targets) in target_families(plan)? {
        task.insert(name, targets);
    }
    // #463 R1: the layouts of the select steps, present only when the package has one.
    if !layouts.is_empty() {
        task.insert("candidate_layouts".into(), Value::Array(layouts));
    }
    task.insert("page_rules".into(), Value::Object(page_rules(plan)));
    let mut operations = Vec::new();
    for (index, step) in plan.steps.iter().enumerate() {
        if step.has_effect() {
            operations.push(operation_json(plan, index)?);
        }
    }
    task.insert("operations".into(), Value::Array(operations));
    // #506 T3: the recording's loop, from its first step's operation to its last's.
    if let Some(looped) = &plan.step_loop {
        task.insert("loop".into(), loop_json(plan, looped));
    }
    // LINEAR-AGAIN: the recording's again, from its first step's operation to its last's.
    if let Some(again) = &plan.again {
        task.insert("again".into(), again_json(plan, again));
    }
    // #482 R1: the readings of the package's marks, present only when a mark declares one.
    let readings = resource_readings(plan)?;
    if !readings.is_empty() {
        let readings = serde_json::to_value(&readings).map_err(|error| {
            invalid(
                "validation_failed",
                format!("failed to encode the package's readings: {error}"),
            )
        })?;
        task.insert("resource_readings".into(), readings);
    }

    let task_dir = plan.task_dir();
    let mut entries = BTreeMap::new();
    entries.insert("control.json".to_string(), pretty(&Value::Object(control))?);
    entries.insert(
        "resources/operations/resources.json".to_string(),
        pretty(&resources)?,
    );
    entries.insert(
        format!("{task_dir}/task.json"),
        pretty(&Value::Object(task))?,
    );
    // #463 R1: the policy document of each select step, beside its task.
    for (path, document) in policies {
        entries.insert(format!("{task_dir}/{path}"), pretty(&document)?);
    }
    for (id, asset) in plan.template_assets() {
        let bytes = crops.get(&id).ok_or_else(|| {
            invalid(
                "validation_failed",
                format!("the crop of template '{id}' was not loaded"),
            )
        })?;
        entries.insert(format!("{task_dir}/{asset}"), bytes.clone());
    }
    // #463 S2-9a: the templates of every scrolling select, cut from its screens by the caller.
    for (id, asset) in super::scan::template_assets(plan) {
        let bytes = crops.get(&id).ok_or_else(|| {
            invalid(
                "validation_failed",
                format!("the crop of the scrolling select's template '{id}' was not cut"),
            )
        })?;
        entries.insert(format!("{task_dir}/{asset}"), bytes.clone());
    }
    // #482 S1: the picture of every template check, cut from its step's own frame by the caller.
    for (key, asset) in super::checks::template_assets(plan) {
        let bytes = crops.get(&key).ok_or_else(|| {
            invalid(
                "validation_failed",
                format!("the picture of the template check '{key}' was not cut"),
            )
        })?;
        entries.insert(format!("{task_dir}/{asset}"), bytes.clone());
    }
    Ok(entries)
}
