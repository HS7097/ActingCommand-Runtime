// SPDX-License-Identifier: AGPL-3.0-only

//! The `linear_steps` execution mode (Workflow #336; `contracts/linear-steps.md`).
//!
//! A linear task is its recorded path: operation `k` leaves the page of step `k` and must
//! reach the page of step `k + 1`. Every wait evaluates only the page or pages it waits for,
//! as the detector page ids admission resolved; no page is recognized globally and no run
//! state machine is built. An operation may declare an intermediate state after its input: a
//! recognizable page that must be seen before the next step is trusted, or a time window in
//! which nothing is evaluated before its lower bound. A declared retry only repeats an input
//! the screen shows was swallowed. An operation's effect may instead be the application
//! lifecycle action on the instance's assigned application (R24); the first operation may then
//! start from any screen, with no recognition before it. An operation may be optional
//! (Workflow #339): its page may not appear, and the run then skips it. The input before a run
//! of optional operations awaits their pages together with the page after the run, and the
//! page that passes decides which operation runs next.
//!
//! Workflow #407 LOAD-4 (register §1.262; design `rd-1031/check-speed/model-loading.md` §5): under
//! `execution.loading.mode` `on` each frame of a wait is judged by LOAD-3's one judgement
//! (`loading.rs`): the loading pages are evaluated on the frame its candidates are, and one that
//! holds makes it a transition frame whatever candidate passed. A transition frame is never a
//! candidate, the intermediate page or the step's own page; it pauses the wait (its arrival
//! budget, a skip target's settle and first sighting, an extra round's end) within the attempt's
//! allowance, which the attempt's waits and its retry decision's share, and one after the
//! allowance is spent ends the wait with the loading values. The entry wait has an allowance of
//! its own. Under `off` and `shadow` every decision is the one before LOAD-4.
//!
//! Workflow #463 U1 (`contracts/linear-steps.md`, "A screen the package never recorded"; fix
//! round 2, the coordinator's rulings on board #463): where a step's failed wait ends the run with
//! `page_confirmation_failed` (the last attempt's arrival, the next page after a seen
//! intermediate page or skip target, the continued wait after a late gate, a retry decision that
//! saw neither page), a task's own run outside a restart segment first makes one closing
//! decision: it observes for the step timeout, never inputs and never hands a frame to the shared
//! interrupt pages. Only a screen that stayed one the package never recorded for the whole
//! decision changes the end, to `contained_task_linear_unrecorded_screen` with the same detail
//! and timing; every other end, an error of the decision included, is the one it had. Workflow
//! #463 U1b: the runtime tells the run at its start which code that verdict ends with
//! ([`super::UnrecordedScreenEnd`]); past its package's break-in a scheduled run ends with
//! `page_confirmation_failed` as that end gives it, with the word `unrecorded_screen` (Workflow
//! #469 K1, below). The decision is made and judged the same way. Workflow #463 INT-1 (fix round
//! 1): where the runtime answers a frame of the decision with the end of the run, its one shared
//! interrupt page ending the run by its recognition alone ([`super::SharedInterruptShown::Ended`]),
//! the decision and the run end there with that end as it is, as an offer of the frame in a wait
//! ends them; every error of that check is still `check_failed`.
//!
//! Workflow #463 K1 (`contracts/linear-steps.md`, "Select steps"): an operation's effect may be a
//! select step. Its attempt is the page graph's ([`PreparedContainedTask::select_attempt`]): it
//! decides on the step's frame by the step's policy, confirms the choice on a fresh frame and taps
//! the chosen candidate once, bound to that frame; the step then goes on as a click step does. An
//! empty decision of a step that declares `on_empty` taps nothing and ends the run Completed on
//! the step's page with its key, as the page graph's keyed end finishes a run
//! ([`LinearStepEnd::Empty`]). A select step declares no retry, is not optional and its page is
//! mapped to its `on_empty` key; a task without a select step is admitted and run as before.
//!
//! LINEAR-IDENTITY (`contracts/linear-steps.md`, "Select steps"; `package` revision 43): a select
//! step may declare its own `expect_after.expect_identity`, whose `choice_of` names the step
//! itself; one on any other step, or one that names another select step, stays refused
//! (`expect_identity`). Its arrival must be its one destination page: not before a run of optional
//! operations (`expect_identity_optional`) and not beside an ending page
//! (`expect_identity_ending`). Once its arrival passed, and before the step finishes, the page
//! graph's reading reads that page for the business ID the step's own tap chose in this attempt
//! ([`PreparedContainedTask::linear_expect_identity`]); a mismatch ends the run before any later
//! input. A task without such a declaration is admitted, run and recorded as before.
//!
//! Workflow #463 SELECT-STAY (`contracts/linear-steps.md`, "Select steps", "Reading the choice
//! back"; `package` revision 50): a select step's `to` may be its `from`, so that several steps
//! choose one item each on one page and a later step confirms them. Such a step declares its own
//! `expect_identity` (`select_stay_identity` otherwise), stands in no loop's body (`loop_member`)
//! and in no again block (`again_member`), and is held to every other rule of a select step. Its
//! tap goes on as any select step's does: the post-input wait, then the arrival of its own page on
//! a frame captured after that wait, which is the first frame its own `expect_identity` reads;
//! nothing captured before the tap is read again. Like a press step it ends no segment of a path on
//! the entry page. A task without such a step is admitted, run and recorded as before.
//!
//! Workflow #463 K2 (`contracts/linear-steps.md`, "Endings"; the coordinator's rulings 4 and 5 on
//! board #463): a `scheduling_outcome` mapping whose terminal page is neither the target page nor a
//! select step's `on_empty` page names an ending page, a page no operation leaves or reaches.
//! Wherever the target page is a candidate at the path's end, the ending pages are candidates
//! before it, in mapping order; one that passes passes at once, and the run finishes Completed on
//! it, keyed by the host from its mapping. A task without an ending has the candidate lists, the
//! details and the records it had.
//!
//! Workflow #469 K1 (`contracts/linear-steps.md`, "What the program saw"; the owner's option A on
//! board #469): every end that U1's closing decision classifies carries the word of what the
//! program saw there, `confirmation_problem`, in its outcome's values and never in its detail: the
//! decision's verdict, or, where it is not made, the word of the condition that kept it from being
//! made. The code, the detail, the timing and every other value of each end are the ones it had.
//!
//! Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"; the owner's ruling on board #463
//! that the back key is added to a recorded package afterwards): an operation's effect may be a
//! key step, `"key": {"key": "back"}`, a closed vocabulary of one word ([`StepKey`]). It is guarded
//! as a click step is, declares no retry, and its key goes out through the input channel, bound to
//! the frame its guard passed on; the post-input wait and the arrival are a click step's. A run of
//! a package with a key step first asks the runtime whether the instance's input sends that key
//! ([`ContainedTaskRuntime::key_input_support`]) and, where it does not, is refused before any
//! capture, input or effect intent (`contained_task_linear_key_unsupported`). A task without a key
//! step is admitted and run as before.
//!
//! Workflow #428 S168-LK (`contracts/linear-steps.md`, "List reading steps"; register §1.500; the
//! coordinator's rulings): an operation's effect may be a list reading, `read_list`, declared as on
//! the page graph (`contracts/resource-readings.md`, "List readings"): its `to` is its `from`, the
//! one step whose page does not change. Admission runs the reading's member checks first
//! (`TaskProgram::validate_list_reading_members`) and refuses a reading before a run of optional
//! steps (`read_list_before_optional`) and as the plan's last step (`read_list_last`); a plan of a
//! task that declares `field_lists` is refused (`field_lists`). The step reads its list from the
//! frame on which its page passed, the first viewport, with the page graph's own scan
//! ([`PreparedContainedTask::read_list_step`]): it has no input of its own, no arrival, no retry
//! and no closing decision. It finishes on its page as recognized on its last viewport, which the
//! next step decides on; a miss is the reading's warning and the run goes on; a failure of the scan
//! ends the run with its code at the stage `read_list`. A plan with a reading counts no arrival for
//! it in its sampling budget and never leaves out, for a requested key set, the segment that holds
//! it. A task without a reading is admitted and run as before.
//!
//! Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page"; the coordinator's
//! rulings in the work order): a click step whose `to` is its `from` may declare `presses`, how
//! often it presses on its page: a constant, or the value of a fact key a page graph's fact cap
//! takes (fix round 1: the scheduler's `session.dispatch.schedule.run_cap`, a variable's
//! `session.dispatch.parameter.<name>`) less its `minus`, never below 0. The declaration gate holds
//! the member's form and the step it stands on (fix round 1: after a step that leads into its page
//! from another page, never first); admission takes the step into the plan, the one click step
//! exempt from `to_equals_from`. The counts are read once, before the run's first
//! capture, as a page graph reads its designated effects' fact caps
//! ([`super::designated_effects`]); a count that cannot be read ends the run there with
//! `contained_task_designated_effect_cap_unresolved`. The step presses that many times, each press
//! a click step's input followed by its post-input wait and the arrival of the step's own page
//! ([`PreparedContainedTask::run_linear_presses`]); a press whose page does not come ends the run
//! as a click step's last attempt does. A count of 0 presses nothing. Nothing reads the count the
//! screen shows. A task without the member is admitted and run as before. The step starts once and
//! asks the runtime for its action seed once, by its first press's first draw, as a click step's
//! attempt does; a draw made again after a sampling timeout before that press takes the same draw,
//! and each later press draws from that seed with its own number mixed in ([`PressDraw`]), so a
//! runtime that hands the seed of each step start out once is never asked for it again.
//!
//! Workflow #506 S4 (`contracts/linear-steps.md`, "The maximum"; register §1.572; the
//! coordinator's rulings in the work order of board #506): a third form of `presses`,
//! `{"maximum": true}`, one press of the control that sets a dialog's quantity to its maximum,
//! every rule of a press step holding for it; `false` is refused (the declaration gate first,
//! admission `reason=presses_maximum` behind it). It is pressed only where nothing bounds the run's
//! spending: the run's rounds' source, by the loop's one judgement
//! ([`super::linear_loop`], `RunTold::rounds_source`), is `unbounded` or `requested`; every other
//! run ends before its first capture with `contained_task_spend_unbounded_refused`
//! ([`PreparedContainedTask::refuse_maximum_press`]). A task without the form is admitted and
//! run as before.
//!
//! LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"; [`super::linear_again`]): a task may
//! declare `again`, a block of its plan from `first` to `last` whose round did not take when the
//! screen is back on the block's page P, `first`'s page. A step of the block that leaves another
//! page awaits P after its own candidates ([`LinearCandidates`], `AgainWatch::Arrival`); one that
//! leaves P makes one again decision after a missed arrival, its gate first and P after it, in the
//! place of the retry decision it does not declare (`AgainWatch::Decision`). A round that did not
//! take ends its step on P ([`LinearStepEnd::Again`]), and the run goes through the block again
//! from `first` on the frame P passes on once `settle_ms` has passed, awaited as the entry is, at
//! most `at_most` rounds ([`PreparedContainedTask::linear_go_again`]).
//! A task without `again` is admitted, run and recorded as before.
//!
//! Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"; [`super::external_step`]): an
//! operation's effect may be an external step, `"external": {"runner", "args", "max_ms"}`. A run of
//! a package with one first asks the runtime whether its configuration names each runner
//! ([`PreparedContainedTask::refuse_unknown_runner`]). The step goes as an application step goes:
//! its page passed on its frame, it starts, and the runtime runs the runner's one process
//! ([`ContainedTaskRuntime::run_external`]), no guard, no effect intent and no input of the
//! kernel's. A process that exited by itself is followed by the effect completion; then an exit
//! with 0 goes on to the post-input wait and the arrival of its destination, which may be its own
//! page, an arrival that does not come ending the run with
//! `contained_task_linear_external_unconfirmed`, and another exit code ends the step and the run
//! (`external_run_exit_nonzero`). Every end without such an exit ends them with its own code and no
//! effect completion. It is never retried and has no retry decision. A task without an external
//! step is admitted, run and recorded as before.

use super::designated_effects::CapFacts;
use super::external_step::LinearExternal;
use super::loading::{Charge, FrameRow, LoadingAllowance, LoadingFrame, LoadingLimit};
use super::observation_window::StillScreen;
use super::{
    ApplicationEffectSupport, CaptureBackoff, ColorDigest, ContainedTaskBoundaryTiming,
    ContainedTaskError, ContainedTaskGuardOutcome, ContainedTaskOutcome, ContainedTaskRunError,
    ContainedTaskRuntime, ContainedTaskTimingContext, ContainedTaskTrace, DEFAULT_TASK_TIMEOUT_MS,
    ExternalRunnerSupport, ExternalStepAnswer, ExtraRounds, InputRecheck, KeyInputSupport,
    MAX_DECLARED_INTERVAL_MS, MAX_STEP_TIMEOUT_MS, MAX_STEPS, MAX_TASK_TIMEOUT_MS,
    ObservationFailure, PaceClock, PageCandidates, PageObservation, PointDraw,
    PostAdmissionOcrCollector, PreparedContainedTask, RecheckedInput, SampleRetries,
    SharedInterruptShown, StepDraw, StepKey, StepPacing, TaskControl, TaskOperation, TaskProgram,
    UnrecordedScreenEnd, budget_elapsed_since, budget_now, budget_observation_now,
    invariant_broken, is_geometry_change, is_turned_frame, is_uncalibrated_capture, pace_pause,
    paced_step, resolve_page_reference, runtime_touch_choice, sample_budget_invalid, selection,
};
use crate::codes::{ConfirmationProblem, ExecutionKernelCode, ExecutionKernelLocation};
use crate::{InputFrameContext, RunOperationPolicy};
use actingcommand_contract::TaskSchema;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    ApplicationLifecycleAction, InputAction, InputSamplingEvidence, PHASED_CONTROL_SCHEMA,
    SchedulingEffectCondition, TaskTimingBoundary, TaskTimingCheckPosition, TaskTimingFailure,
    TaskTimingScope, TaskTimingStage, keyed_terminal_holds,
};
use actingcommand_page_detector::PageDetector;
use actingcommand_recognition::Scene;
use actingcommand_recognition_pack::{RecognitionEvaluator, RememberedOcrObservations};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

// Workflow #469 K1: the word on what a linear step's closing decision found, or why none was made.
#[cfg(test)]
mod gate_469_k1;
// Workflow #506 S1: a bounded loop of the step plan, each round decided on its own frame.
// Workflow #506 S2: and the selects of its body by the round's own readings.
use super::linear_loop::{LinearLoop, RoundGate, RoundReadings, RoundReads, RoundStep, loop_end};
// LINEAR-AGAIN: a block of the step plan gone through again when its round did not take.
use super::linear_again::{LinearAgain, again_values, rounds_exhausted};

/// The control `execution_mode` of a linear task.
pub(super) const LINEAR_STEPS: &str = "linear_steps";
const LINEAR_INVALID: Code = ExecutionKernelCode::ContainedTaskLinearInvalid.code();
const ENTRY_UNMATCHED: Code = ExecutionKernelCode::ContainedTaskLinearEntryUnmatched.code();
const INTERMEDIATE_UNOBSERVED: Code =
    ExecutionKernelCode::ContainedTaskLinearIntermediateUnobserved.code();
const APPLICATION_UNCONFIRMED: Code =
    ExecutionKernelCode::ContainedTaskLinearApplicationUnconfirmed.code();
const PAGE_CONFIRMATION_FAILED: Code = ExecutionKernelCode::PageConfirmationFailed.code();
const UNRECORDED_SCREEN: Code = ExecutionKernelCode::ContainedTaskLinearUnrecordedScreen.code();
const KEY_UNSUPPORTED: Code = ExecutionKernelCode::ContainedTaskLinearKeyUnsupported.code();
const EXTERNAL_UNCONFIRMED: Code =
    ExecutionKernelCode::ContainedTaskLinearExternalUnconfirmed.code();
const UNRECOGNIZED_PAGE: &str = "<unrecognized>";
/// The `from` / `entry_page` of an application entry: any screen, never a detector page.
pub(super) const ANY_PAGE: &str = "any";

/// An operation's declared intermediate state, as the package writes it (Workflow #336 R13).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum TaskTransition {
    /// A recognizable page that must be seen after the input, before the next step's page.
    Page {
        page_id: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
        #[serde(default)]
        interval_ms: Option<u64>,
    },
    /// Nothing is evaluated before `min_ms`; the next step's page may take `max_ms` plus its
    /// own arrival budget.
    Window { min_ms: u64, max_ms: u64 },
}

/// An operation whose page may not appear, as the package writes it (Workflow #339): the whole
/// operation is then skipped. After the run of optional operations it belongs to, the next
/// page is watched for `settle_ms` for a late optional page.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TaskOptional {
    settle_ms: u64,
}

/// Workflow #477 LR-1: the operation member that declares how often a press step presses on its
/// page.
pub(super) const PRESSES_MEMBER: &str = "presses";

/// Workflow #506 S4, fix round 1 (`contracts/linear-steps.md`, "The maximum"): the incompatibility
/// word of a package whose step plan holds a press of a dialog's maximum, as `linear_loop` is the
/// word of one with a loop.
pub(super) const PRESSES_MAXIMUM: &str = "presses_maximum";

/// Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page"): how often a press
/// step that stays on its page presses, as the package writes it: a whole number, or the value of a
/// fact key a page graph's fact cap takes less `minus`. The declaration gate holds its form and its
/// ranges; admission takes it into the plan ([`LinearPresses`]). Workflow #506 S4: or the third
/// form, `{"maximum": true}` ([`TaskPressesMaximum`]).
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(super) enum TaskPresses {
    Constant(u32),
    Parameter(TaskPressesParameter),
    Maximum(TaskPressesMaximum),
}

/// Workflow #506 S4 (`contracts/linear-steps.md`, "The maximum"): `{"maximum": true}`, one press of
/// the control that sets the dialog's quantity to its maximum; the member is written only to ask
/// for it, so `false` is refused (the declaration gate first, admission behind it).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TaskPressesMaximum {
    maximum: bool,
}

/// `{"fact_key": "session.dispatch.schedule.run_cap", "minus"?: <whole number>}`, or another key a
/// fact cap takes (`session.dispatch.parameter.<name>`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TaskPressesParameter {
    fact_key: String,
    #[serde(default)]
    minus: Option<u32>,
}

impl TaskPresses {
    /// The fact key the count is read from, when it is no constant (Workflow #506 S4: and no
    /// maximum, which reads no count).
    pub(super) fn fact_key(&self) -> Option<&str> {
        match self {
            Self::Constant(_) | Self::Maximum(_) => None,
            Self::Parameter(parameter) => Some(parameter.fact_key.as_str()),
        }
    }

    /// Workflow #506 S4: whether the step presses the dialog's maximum, `{"maximum": true}`.
    pub(super) fn asks_maximum(&self) -> bool {
        matches!(self, Self::Maximum(maximum) if maximum.maximum)
    }
}

/// The admitted path; every page is the detector page id admission resolved.
pub(super) struct LinearPlan {
    target: String,
    steps: Vec<LinearStep>,
    /// The runs of optional operations (Workflow #339), in path order.
    runs: Vec<OptionalRun>,
    /// Workflow #463 K2: the ending pages, in the order of the mappings that name them; empty for
    /// a task without an ending.
    endings: Vec<String>,
    /// Workflow #506 S1: the plan's admitted loop; `None` for a task without one.
    linear_loop: Option<LinearLoop>,
    /// LINEAR-AGAIN: the plan's admitted `again`; `None` for a task without one.
    again: Option<LinearAgain>,
}

/// One operation of the path: its own page, the next step's page, its effect and its
/// intermediate state. Workflow #506 S1: the loop's admission (`super::linear_loop`) reads its
/// pages, its effect, whether it is optional and its presses.
pub(super) struct LinearStep {
    pub(super) from: LinearFrom,
    pub(super) to: String,
    pub(super) effect: LinearEffect,
    transition: Option<LinearTransition>,
    /// Workflow #339: the settle of an optional operation; `None` for a required one.
    pub(super) optional: Option<Duration>,
    /// Workflow #339: the run of optional operations that this step's input may reach, for the
    /// operation before a run and for its members; `None` when the input reaches `to` only.
    run: Option<usize>,
    /// Workflow #407 LOAD-4: the pages the step's confirmation adds as loading pages
    /// (`loading.add`, then its wait page), as the detector names them.
    loading_added: Vec<String>,
    /// Workflow #477 LR-1: how often a press step presses on its page; `None` for every other
    /// step.
    pub(super) presses: Option<LinearPresses>,
    /// Workflow #501 S3: an external step's runner, arguments and limit; `None` for every other
    /// step.
    external: Option<LinearExternal>,
}

impl LinearStep {
    /// LINEAR-AGAIN: whether the step declares an intermediate page (a `page` transition), which
    /// `again`'s admission reads.
    pub(super) fn declares_page_transition(&self) -> bool {
        matches!(self.transition, Some(LinearTransition::Page { .. }))
    }

    /// LINEAR-AGAIN: whether the step's confirmation adds `page` as a loading page.
    pub(super) fn adds_loading_page(&self, page: &str) -> bool {
        self.loading_added.iter().any(|added| added == page)
    }

    /// Workflow #463 SELECT-STAY (`contracts/linear-steps.md`, "Select steps"): whether the step is
    /// a select step whose resolved destination is its own page.
    pub(super) fn select_stays(&self) -> bool {
        matches!(self.effect, LinearEffect::Select)
            && matches!(&self.from, LinearFrom::Page(page) if *page == self.to)
    }
}

/// Workflow #477 LR-1: an admitted press step's count: a constant, or the value read under
/// `fact_key` before the run's first capture less `minus` (0 when the package declares none),
/// never below 0. Workflow #506 S4: or one press of the dialog's maximum, which a run makes only
/// where nothing bounds its spending ([`PreparedContainedTask::refuse_maximum_press`]).
pub(super) enum LinearPresses {
    Constant(u32),
    Parameter { fact_key: String, minus: u32 },
    Maximum,
}

/// The space a press step's later presses mix their numbers into ([`press_seed`]), apart from the
/// one a scan's drags mix theirs into.
const PRESS_SEED_SPACE: u64 = 0x7072_6573_7365_7321;

/// The action seed of the `press`-th press (from 2) of a press step whose seed is `seed`: the seed
/// mixed with the press's number (SplitMix64), so each press draws its own points and a replay
/// draws the same ones.
fn press_seed(seed: u64, press: u32) -> u64 {
    let mut value = seed ^ PRESS_SEED_SPACE ^ u64::from(press).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// How a press step draws the points of its presses (`contracts/linear-steps.md`, "Pressing on one
/// page", "One seed per step"): the step starts once, so its first draw asks the runtime for the
/// step's action seed and touch keys ([`StepDraw`]), as a click step's attempt does; the first
/// press draws with them, and a draw made again after a sampling timeout before any press takes
/// that draw again. Each later press draws with the same touch keys from the step's seed with its
/// own number mixed in ([`press_seed`]), asking the runtime for nothing. A step whose count is 1
/// (the maximum's one press among them) draws as before.
#[derive(Default)]
struct PressDraw {
    /// The step's draw, asked for by the first draw of its one start.
    step: StepDraw,
    /// The press being made, from 1.
    press: u32,
}

impl PressDraw {
    /// The draw of the press being made.
    fn draw<R: ContainedTaskRuntime>(
        &mut self,
        runtime: &mut R,
        step_index: u32,
        operation_label: &str,
    ) -> Result<PointDraw, ContainedTaskRunError<R::Error>> {
        let step = self.step.draw(runtime, step_index, operation_label)?;
        if self.press > 1 {
            let press = self.press;
            return Ok(step.with_seed(step.action_seed.map(|seed| press_seed(seed, press))));
        }
        Ok(step)
    }
}

/// A maximal run of consecutive optional operations (Workflow #339 §3.1). The operation before
/// it is required, since the first operation is.
pub(super) struct OptionalRun {
    /// The run's operation indexes, in path order.
    pub(super) members: Vec<usize>,
    /// The skip target: the destination of the run's last operation.
    skip_page: String,
    /// The operation after the run; `None` when the run ends the path.
    next: Option<usize>,
}

/// The pages an input may reach (Workflow #339 §3.1), in evaluation order: the next step's
/// page; or, for the operation before a run and its members, the run's optional pages not run
/// yet in path order, then the run's skip target. An optional page that passes on the same frame
/// as the skip target wins. Workflow #463 K2: where the target page ends the path (the last
/// operation's destination, or the skip target of a run that ends the path), the ending pages
/// come right before it, in mapping order, so an ending that passes on the same frame wins too.
struct LinearCandidates<'p> {
    pages: Vec<&'p str>,
    /// The largest settle of the optional pages among `pages`; zero without one.
    settle: Duration,
    /// Workflow #463 K2: the candidates of a run of optional operations (Workflow #339) that hold
    /// more than one page, its skip target last, which `linear_wait_set` awaits. Every other list,
    /// one page, or the endings and the target page of a last operation outside a run, is awaited
    /// by one `linear_wait`, its first passing page winning.
    run_set: bool,
    /// LINEAR-AGAIN: how a step of the block of the plan's `again` watches for the block's page.
    again: AgainWatch<'p>,
}

/// LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"; ruling A2): how a step's arrival
/// watches for the page of the block of the plan's `again`, P.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AgainWatch<'p> {
    /// The step is no step of the block (or a press step on P, or one that arrives on P itself):
    /// nothing is watched.
    None,
    /// A step of the block that leaves another page: P is its last candidate, after its own, and
    /// passing it ends the round.
    Arrival(&'p str),
    /// A step of the block that leaves P: where its own candidates do not pass, one again
    /// decision awaits its gate first and P after it.
    Decision,
}

impl LinearCandidates<'_> {
    /// LINEAR-AGAIN: whether `page`, a candidate that passed, is the block's page watched after
    /// the step's own candidates, so that the round did not take.
    fn again_arrived(&self, page: &str) -> bool {
        matches!(self.again, AgainWatch::Arrival(watched) if watched == page)
    }

    /// LINEAR-AGAIN: whether a missed arrival of the step is followed by the again decision.
    fn again_decision(&self) -> bool {
        self.again == AgainWatch::Decision
    }

    /// LINEAR-AGAIN: how many of the candidates are the step's own, the block's page left out.
    fn own_count(&self) -> usize {
        self.pages.len() - usize::from(matches!(self.again, AgainWatch::Arrival(_)))
    }

    /// Whether `page` is the skip target of candidates that still watch for an optional page.
    fn settles_on(&self, page: &str) -> bool {
        self.pages.len() > 1 && !self.settle.is_zero() && self.pages.last() == Some(&page)
    }

    /// The detail an arrival failure appends (§3.6): the awaited pages, and whether the skip
    /// target was seen. Nothing for one page, so the detail of a path without optional
    /// operations is unchanged.
    fn awaited(&self, skip_target_seen: bool) -> String {
        if self.pages.len() < 2 {
            return String::new();
        }
        format!(
            " awaited={}{}",
            self.pages.join(","),
            if skip_target_seen {
                " skip_target_seen=true"
            } else {
                ""
            }
        )
    }
}

impl LinearPlan {
    /// Account for every page in each observation's largest legal candidate set. Guards
    /// have the separate StepStarted budget checked by the shared preparation owner.
    pub(super) fn validate_sampling_budget(
        &self,
        program: &TaskProgram,
        control: &TaskControl,
        evaluator: &RecognitionEvaluator,
        detector: &PageDetector,
    ) -> Result<(), ContainedTaskError> {
        if evaluator.pack().target_consensus.is_empty() {
            return Ok(());
        }
        // Workflow #386 SR-1 (scheduling model §2.4 item 1): a wait whose sampling cannot fit
        // its budget is `recognition_sample_budget_invalid`, naming the operation whose wait it
        // is (none for the entry).
        let check = |pages: &[&str], limit_ms: u64, phase: &str, operation: Option<&str>| {
            let required_ms =
                selection::page_recognition_budget_ms(evaluator, detector, Some(pages))?;
            let limit_ms = limit_ms.min(control.task_timeout().milliseconds);
            if required_ms > limit_ms {
                return Err(sample_budget_invalid(
                    ContainedTaskError::with_detail(
                        ExecutionKernelCode::RecognitionSampleBudgetInvalid.code(),
                        format!(
                            "phase={phase} pages={} requires {required_ms}ms across page calls and waits; limit={limit_ms}ms",
                            pages.join(",")
                        ),
                    ),
                    required_ms,
                    limit_ms,
                    operation,
                ));
            }
            Ok(())
        };
        let handled = BTreeSet::new();
        for (index, (step, operation)) in self.steps.iter().zip(&program.operations).enumerate() {
            if index == 0
                && let LinearFrom::Page(page) = &step.from
            {
                check(
                    &[page.as_str()],
                    control.step_timeout().milliseconds,
                    "entry",
                    None,
                )?;
            }
            // Workflow #428 S168-LK: a list reading waits for no arrival; its scan's captures are
            // compared with its `max_ms` in the preparation (SBUD-1), as on the page graph.
            if matches!(step.effect, LinearEffect::ReadList) {
                continue;
            }
            let candidates = self.candidates(index, &handled);
            let arrival_ms = operation.effective_timing(control).timeout.milliseconds;
            let arrival_ms = match &step.transition {
                Some(LinearTransition::Window { min, max }) => {
                    let delay =
                        Duration::from_millis(operation.post_delay_ms.unwrap_or(0)).max(*min);
                    (max.saturating_sub(delay) + Duration::from_millis(arrival_ms)).as_millis()
                        as u64
                }
                _ => arrival_ms,
            };
            let operation_id = Some(operation.id.as_str());
            check(&candidates.pages, arrival_ms, "arrival", operation_id)?;
            if let Some(LinearTransition::Page { page, timeout, .. }) = &step.transition {
                check(
                    &[page.as_str()],
                    timeout.as_millis() as u64,
                    "transition",
                    operation_id,
                )?;
            }
            // LINEAR-AGAIN: the again decision of a step of the block that leaves the block's
            // page awaits, within the step timeout, its gate (its candidates, or its intermediate
            // page) and that page, as a retry decision awaits its gate and its own page.
            if let (LinearFrom::Page(own), true) = (&step.from, candidates.again_decision()) {
                let mut again_pages = candidates.pages.clone();
                if let Some(LinearTransition::Page { page: passed, .. }) = &step.transition {
                    again_pages.push(passed.as_str());
                }
                again_pages.push(own.as_str());
                check(
                    &again_pages,
                    control.step_timeout().milliseconds,
                    "again",
                    operation_id,
                )?;
            }
            if let LinearFrom::Page(page) = &step.from
                && matches!(step.effect, LinearEffect::Click)
                && operation
                    .retry_policy(
                        program.defaults,
                        control.timeout_ms.unwrap_or(DEFAULT_TASK_TIMEOUT_MS),
                    )?
                    .is_some_and(|policy| policy.max_attempts() > 1)
            {
                // Workflow #463 K2: the continued wait after a late gate watches a run's skip
                // target; the endings and the target page of a last operation outside a run need
                // no such wait.
                if candidates.run_set
                    && matches!(step.transition, Some(LinearTransition::Window { .. }))
                {
                    check(
                        &candidates.pages,
                        operation.effective_timing(control).timeout.milliseconds,
                        "retry_arrival",
                        operation_id,
                    )?;
                }
                let mut retry_pages = match &step.transition {
                    Some(LinearTransition::Page { page, .. }) => vec![page.as_str()],
                    _ => candidates.pages,
                };
                retry_pages.push(page.as_str());
                check(
                    &retry_pages,
                    control.step_timeout().milliseconds,
                    "retry",
                    operation_id,
                )?;
            }
        }
        Ok(())
    }

    /// Workflow #384 D2-S2 (model §3.2 qualification 4, §3.4): the segments of the path, as the
    /// operation index ranges a requested key set may leave out. A path without optional
    /// operations whose first step leaves a page, which ends on that page and returns to it on
    /// the way has one segment per return: each leaves the entry page, reaches its pages and
    /// comes back. Every operation of such a path is in one segment. Any other path is not
    /// segmented and always runs whole. Workflow #477 LR-1: a press step on the entry page does not
    /// leave it, so it ends no segment: its presses belong to the segment of the steps after it, and
    /// after the path's last return it is in none and always runs. Workflow #463 SELECT-STAY: nor
    /// does a select step that stays on the entry page; its choice belongs to the segment of the
    /// steps after it, as a press step's presses do. Workflow #506 S1: a path with a
    /// loop is not segmented either; its cursor goes back to the loop's first operation; nor
    /// (LINEAR-AGAIN) one with `again`, whose cursor goes back to its block's first operation.
    fn reading_segments(&self) -> Vec<std::ops::Range<usize>> {
        let Some(LinearFrom::Page(entry)) = self.steps.first().map(|step| &step.from) else {
            return Vec::new();
        };
        if !self.runs.is_empty()
            || self.target != *entry
            || self.linear_loop.is_some()
            || self.again.is_some()
        {
            return Vec::new();
        }
        let mut segments = Vec::new();
        let mut start = 0;
        for (index, step) in self.steps.iter().enumerate() {
            if step.to == *entry && step.presses.is_none() && !step.select_stays() {
                segments.push(start..index + 1);
                start = index + 1;
            }
        }
        segments
    }

    /// Workflow #384 D2-S2: the segments that reach no page `reads_on` accepts, as the first
    /// operation of each mapped to the operation after it. The entry page, where every segment
    /// starts and ends, is no segment's own page. Workflow #428 S168-LK: nor is a segment that
    /// holds a list reading ever one of them, wherever its page is (on the entry page the reading
    /// is a segment of its own): a requested key set never leaves a list reading out, as a
    /// page-graph package runs whole.
    pub(super) fn segments_without_reads(
        &self,
        reads_on: impl Fn(&str) -> bool,
    ) -> std::collections::BTreeMap<usize, usize> {
        let Some(LinearFrom::Page(entry)) = self.steps.first().map(|step| &step.from) else {
            return std::collections::BTreeMap::new();
        };
        self.reading_segments()
            .into_iter()
            .filter(|segment| {
                !self.steps[segment.clone()].iter().any(|step| {
                    matches!(step.effect, LinearEffect::ReadList)
                        || (step.to != *entry && reads_on(step.to.as_str()))
                })
            })
            .map(|segment| (segment.start, segment.end))
            .collect()
    }

    /// The candidates of operation `index` once the members `handled` of its run have run.
    /// Workflow #463 K2: where the target page ends the path, the ending pages before it.
    /// LINEAR-AGAIN: a step of the block of `again` that leaves another page awaits the block's
    /// page last ([`Self::again_watch`]); `again`'s admission keeps every run of optional
    /// operations out of the block and away from `last`, so no step of a run watches it.
    fn candidates(&self, index: usize, handled: &BTreeSet<usize>) -> LinearCandidates<'_> {
        let step = &self.steps[index];
        let endings = self.endings.iter().map(String::as_str);
        let Some(run) = step.run.map(|run| &self.runs[run]) else {
            let mut pages = Vec::with_capacity(self.endings.len() + 1);
            if index + 1 == self.steps.len() {
                pages.extend(endings);
            }
            pages.push(step.to.as_str());
            let again = self.again_watch(index);
            if let AgainWatch::Arrival(page) = again {
                pages.push(page);
            }
            return LinearCandidates {
                pages,
                settle: Duration::ZERO,
                run_set: false,
                again,
            };
        };
        let mut pages = Vec::with_capacity(run.members.len() + self.endings.len() + 1);
        let mut settle = Duration::ZERO;
        for member in run
            .members
            .iter()
            .filter(|member| **member != index && !handled.contains(*member))
        {
            let member = &self.steps[*member];
            pages.push(member.from.label());
            settle = settle.max(member.optional.unwrap_or_default());
        }
        // The run ends the path: its skip target is the target page.
        if run.next.is_none() {
            pages.extend(endings);
        }
        pages.push(run.skip_page.as_str());
        let run_set = pages.len() > 1;
        LinearCandidates {
            pages,
            settle,
            run_set,
            again: AgainWatch::None,
        }
    }

    /// Workflow #463 K2: whether `page`, a candidate that passed, is an ending page.
    fn is_ending(&self, page: &str) -> bool {
        self.endings.iter().any(|ending| ending == page)
    }

    /// LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"; ruling A2): how operation
    /// `index` watches for the page of the block of `again`: not at all outside the block; a step
    /// of it that leaves that page makes the again decision after a missed arrival (a press step,
    /// whose own page is that page, none); any other step of it awaits that page after its own
    /// candidates, unless it arrives there itself.
    fn again_watch(&self, index: usize) -> AgainWatch<'_> {
        let Some(again) = self.again.as_ref().filter(|again| again.holds(index)) else {
            return AgainWatch::None;
        };
        let step = &self.steps[index];
        match &step.from {
            LinearFrom::Page(from) if *from == again.page => {
                if step.presses.is_none() {
                    AgainWatch::Decision
                } else {
                    AgainWatch::None
                }
            }
            _ if step.to == again.page => AgainWatch::None,
            _ => AgainWatch::Arrival(again.page.as_str()),
        }
    }
}

/// The page a step leaves: a detector page id, or the application entry (`from:"any"`), which
/// recognizes nothing before its effect.
#[derive(PartialEq, Eq)]
pub(super) enum LinearFrom {
    Any,
    Page(String),
}

impl LinearFrom {
    /// `StepStarted.from_page`: the detector page id, or `<unrecognized>` for the application
    /// entry, the literal the page-graph path writes for an unrecognized initial frame.
    fn label(&self) -> &str {
        match self {
            Self::Any => UNRECOGNIZED_PAGE,
            Self::Page(page) => page,
        }
    }
}

/// A step's one effect: a click, an application lifecycle action (Workflow #336 R24),
/// (Workflow #463 K1) a select step's one tap on the candidate its attempt chose, (Workflow
/// #463 KP-1) the key a key step presses, (Workflow #428 S168-LK) a list reading, whose scan's
/// moves are its only inputs, or (Workflow #501 S3) an external step, whose runner's process the
/// runtime runs (the step's `external` holds what it runs).
#[derive(Clone, Copy)]
pub(super) enum LinearEffect {
    Click,
    Application(ApplicationLifecycleAction),
    Select,
    Key(StepKey),
    ReadList,
    External,
}

/// How one operation ended without a failure.
enum LinearStepEnd {
    /// A candidate passed on this frame: the next step's page, or a page of a run of optional
    /// operations. Boxed: it holds the frame, and inline it would be the one large variant (clippy
    /// `large_enum_variant`).
    Reached(Box<PageObservation>),
    /// Workflow #463 K1: a select step that declares `on_empty` ended empty.
    Empty(LinearEmptyEnd),
    /// Workflow #506 S1: the step opened a round of the loop, and the round's condition was read
    /// on this frame and does not hold: no input was made, the step finished on its page, and the
    /// loop ends here.
    NotMet(Box<PageObservation>),
    /// LINEAR-AGAIN: a step of the block of `again` finished on the block's page, which passed on
    /// this frame: the round did not take.
    Again(Box<PageObservation>),
}

/// How the decision of a step's input ended (Workflow #506 S1).
enum LinearDecided {
    /// The input was sent.
    Sent,
    /// The step opened a round of the loop, and the round's condition was read on the step's
    /// decision frame and does not hold; nothing was sent. The frame is the one decided on where
    /// the step took a fresh one (ACT-2's gap), `None` where it is the frame the step was handed.
    NotMet(Option<Box<PageObservation>>),
}

/// How a select step's attempt ended without a failure (Workflow #506 S1).
enum LinearSelected {
    /// The chosen candidate was tapped. LINEAR-IDENTITY: with the business ID of the step's
    /// identity feature that the candidate read (`None` where it read none), which the step's own
    /// `expect_identity` compares with its destination page.
    Tapped(Option<String>),
    /// Workflow #463 K1: the step declares `on_empty` and decided `empty` with nothing unknown.
    Empty(LinearEmptyEnd),
    /// The step opened a round of the loop, whose condition, `continue` or the step's own empty
    /// decision with nothing unknown, does not hold on the frame decided on (`None`: the frame
    /// the step was handed). Nothing was tapped.
    NotMet(Option<Box<PageObservation>>),
}

/// Workflow #463 K1 (`contracts/linear-steps.md`, "Select steps"): a select step that declares
/// `on_empty` decided `empty` with nothing unknown. No input was made; the step finished on
/// `page_label`, its page as recognized on its last frame, and the run ends there, Completed, with
/// `outcome_key`.
struct LinearEmptyEnd {
    page_label: String,
    outcome_key: String,
}

/// The one input of a step whose decision held: its action and sampling, the guard outcome it
/// was decided with and the input context of the frame that binds it.
struct LinearInput {
    action: InputAction,
    sampling: Option<InputSamplingEvidence>,
    guard: ContainedTaskGuardOutcome,
    input_context: Option<InputFrameContext>,
}

const fn application_action_name(action: ApplicationLifecycleAction) -> &'static str {
    match action {
        ApplicationLifecycleAction::Launch => "launch",
        ApplicationLifecycleAction::Restart => "restart",
        ApplicationLifecycleAction::Stop => "stop",
    }
}

enum LinearTransition {
    Page {
        page: String,
        timeout: Duration,
        interval: Duration,
    },
    Window {
        min: Duration,
        max: Duration,
    },
}

impl LinearStep {
    fn transition_detail(&self) -> String {
        match &self.transition {
            None => "transition=none".to_owned(),
            Some(LinearTransition::Page { .. }) => "transition=page".to_owned(),
            Some(LinearTransition::Window { min, max }) => format!(
                "transition=window min_ms={} max_ms={}",
                min.as_millis(),
                max.as_millis()
            ),
        }
    }
}

/// The run budgets a linear run reads.
#[derive(Clone, Copy)]
pub(super) struct LinearRun {
    pub(super) step_timeout: Duration,
    pub(super) capture_interval: Duration,
    /// The run's timing context; #385 P-k: it carries the run's budget clock, from the run's
    /// entry and then from the step in progress.
    pub(super) timing: ContainedTaskTimingContext,
    /// Workflow #386 SR-1: the pacing of the run's entry, then of the step in progress.
    pub(super) pacing: StepPacing,
    /// STORE-FG-1 (design §2.3, §2.7): whether the run's declared store steps tap in the store:
    /// the package's own run, not a layer or a declared operation's run.
    pub(super) store_routing: bool,
    /// Workflow #463 U1: the run is a task's own run (a scheduled or a direct run of the
    /// package, or a Lab run of it), not a layer's, a recovery entry's or a run the host starts
    /// itself (a startup package, a ladder rung: fix round 2,
    /// [`ContainedTaskRuntime::host_started_run`]); only such a run ends on a screen its package
    /// never recorded with `contained_task_linear_unrecorded_screen`.
    pub(super) own_task_run: bool,
    /// Workflow #463 U1b: the code a closing decision that found a screen the package never
    /// recorded ends the run with, as the runtime told it at the run's start
    /// ([`ContainedTaskRuntime::unrecorded_screen_end`]).
    pub(super) unrecorded_end: UnrecordedScreenEnd,
    /// Workflow #463 U1 (R25-1, `contracts/policy-suspension.md`, "Which failures accumulate"):
    /// the run made a `launch` or `restart` effect and no step after it arrived on the main
    /// interface yet; false at the run's start.
    pub(super) restart_segment: bool,
    /// Workflow #479 IOS-ENTRY (0.12.119): the step in progress starts the application (a
    /// `launch` or a `restart`), so its waits after the effect (`LinearWaitPurpose::AfterInput`)
    /// take a frame of the other orientation as one on which no awaited page passed; false for
    /// every other step and at the run's start.
    pub(super) after_application: bool,
}

/// What a wait is for: its sleep boundary and the stage of a task timeout inside it.
#[derive(Clone, Copy)]
enum LinearWaitPurpose {
    /// The first step's page, before any input.
    Entry,
    /// The intermediate page or the next step's page, after an input.
    AfterInput,
    /// The retry decision between the gate and this step's own page.
    RetryDecision,
}

impl LinearWaitPurpose {
    const fn boundary(self) -> TaskTimingBoundary {
        match self {
            Self::Entry | Self::RetryDecision => TaskTimingBoundary::PageRecognitionWait,
            Self::AfterInput => TaskTimingBoundary::PostconditionWait,
        }
    }

    /// Workflow #386 SR-1: the observation a sampling timeout of this wait names (`stage`).
    const fn observation(self) -> ExecutionKernelLocation {
        match self {
            Self::Entry => ExecutionKernelLocation::ObservationEntry,
            Self::AfterInput | Self::RetryDecision => {
                ExecutionKernelLocation::ObservationAfterInput
            }
        }
    }

    const fn timeout_stage(self) -> TaskTimingStage {
        match self {
            Self::Entry => TaskTimingStage::EntryRecognition,
            Self::AfterInput => TaskTimingStage::Postcondition,
            Self::RetryDecision => TaskTimingStage::PageRecognition,
        }
    }
}

/// Workflow #469 K1: what the closing decision of a step whose failed wait ends the run with
/// `page_confirmation_failed` found (`problem`, its verdict) on the pages it observed (`pages`), or,
/// where it was not made, the word of the condition that kept it from being made (`pages` empty).
struct LinearClosing<'p> {
    problem: ConfirmationProblem,
    pages: Vec<&'p str>,
}

impl LinearClosing<'_> {
    /// Workflow #469 K1 fix round 2 (`contracts/linear-steps.md`, "What the program saw"): the
    /// step's own page the decision saw is `returned_to_own_page` where the program had already
    /// seen another page since the input (`seen_since_input`: the intermediate page, a skip
    /// target, or the late gate a retry decision passed), and stays `input_not_taken` where it had
    /// seen nothing else. Every other verdict stands; nothing is observed or compared for it.
    fn with_page_seen_since_input(mut self, seen_since_input: bool) -> Self {
        if seen_since_input && self.problem == ConfirmationProblem::InputNotTaken {
            self.problem = ConfirmationProblem::ReturnedToOwnPage;
        }
        self
    }
}

/// Workflow #463 INT-1, fix round 1: how the observation of a closing decision ended: with its
/// verdict, or on a frame whose one shared interrupt page ends the run by its recognition alone,
/// with the runtime's end of the run ([`SharedInterruptShown::Ended`]), which the decision carries
/// out as it is.
enum ClosingObserved<E> {
    Verdict(ConfirmationProblem),
    RunEnded(ContainedTaskRunError<E>),
}

/// Why one attempt did not reach the next step's page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LinearMissKind {
    /// The declared intermediate page was not seen.
    Intermediate,
    /// The next step's page did not pass, and no intermediate page was seen.
    Arrival,
    /// The intermediate page was seen, then the next step's page did not pass.
    AfterIntermediate,
}

struct LinearMiss {
    kind: LinearMissKind,
    elapsed: Duration,
    limit: Duration,
    /// Workflow #339: the skip target of a run passed during the wait; the input took effect,
    /// so the attempt has no retry decision.
    skip_target_seen: bool,
    /// Workflow #407 LOAD-4: the wait ended on a transition frame after the attempt's loading
    /// allowance was spent.
    loading_limit: Option<LoadingLimit>,
}

/// The budgets of the wait for the next step's page.
#[derive(Clone, Copy)]
struct LinearArrival {
    budget: Duration,
    interval: Duration,
    post_input_delay: Duration,
}

type LinearAttemptResult<E> = Result<Result<PageObservation, LinearMiss>, ContainedTaskRunError<E>>;

/// One wait's end: the frame on which a candidate passed, or none once its budget is spent, with
/// the loading values when it ended on its allowance (Workflow #407 LOAD-4).
type LinearWaitResult<E> =
    Result<Result<PageObservation, Option<LoadingLimit>>, ContainedTaskRunError<E>>;

fn postcondition_timing(elapsed: Duration, limit: Duration) -> Option<TaskTimingFailure> {
    Some(TaskTimingFailure {
        scope: TaskTimingScope::Postcondition,
        stage: TaskTimingStage::Postcondition,
        elapsed_ms: elapsed.as_millis() as u64,
        limit_ms: limit.as_millis() as u64,
        required_delay_ms: None,
    })
}

/// The detail of a step whose next page did not pass: `page_confirmation_failed`'s, which
/// `contained_task_linear_unrecorded_screen` keeps (Workflow #463 U1). `awaited` is the suffix of
/// `LinearCandidates::awaited` (Workflow #339), empty for one page.
fn confirmation_detail(
    operation: &TaskOperation,
    step: &LinearStep,
    attempt: u32,
    intermediate_seen: bool,
    awaited: &str,
) -> String {
    format!(
        "operation={} attempts={attempt} after_page={UNRECOGNIZED_PAGE} hit_error_page=false {}{}{awaited}",
        operation.id,
        step.transition_detail(),
        if intermediate_seen {
            " intermediate_seen=true"
        } else {
            ""
        }
    )
}

fn page_confirmation_failed(
    operation: &TaskOperation,
    step: &LinearStep,
    attempt: u32,
    intermediate_seen: bool,
    awaited: &str,
    elapsed: Duration,
    limit: Duration,
) -> ContainedTaskError {
    ContainedTaskError::with_detail(
        PAGE_CONFIRMATION_FAILED,
        confirmation_detail(operation, step, attempt, intermediate_seen, awaited),
    )
    .with_timing(postcondition_timing(elapsed, limit))
}

/// Workflow #463 U1: the closing decision after attempt `attempt` found a screen the package never
/// recorded on `pages` (the pages the failed wait awaited, then the step's own page). The detail
/// and the timing are those `page_confirmation_failed` gives the same end; the values name the
/// operation, the pages and the attempts, and the host adds the frame of the run's `Failure` pin
/// (`artifact_id`). Workflow #469 K1: the values also carry `confirmation_problem`
/// `unrecorded_screen`, always. Workflow #463 U1b: the failure carries the verdict
/// ([`ContainedTaskError::closing_found_unrecorded`]).
fn unrecorded_screen(
    operation: &TaskOperation,
    step: &LinearStep,
    (attempt, intermediate_seen): (u32, bool),
    awaited: &str,
    pages: &[&str],
    elapsed: Duration,
    limit: Duration,
) -> ContainedTaskError {
    let values = Outcome::new(UNRECORDED_SCREEN)
        .pack_operation_id(operation.id.as_str())
        .page_ids(pages.iter().copied())
        .attempts(attempt)
        .confirmation_problem(ConfirmationProblem::UnrecordedScreen);
    ContainedTaskError::with_detail(
        UNRECORDED_SCREEN,
        confirmation_detail(operation, step, attempt, intermediate_seen, awaited),
    )
    .with_values(values)
    .with_timing(postcondition_timing(elapsed, limit))
    .with_closing_unrecorded()
}

/// Workflow #469 K1 (`contracts/linear-steps.md`, "What the program saw"): the end of a step whose
/// failed wait ends the run with `page_confirmation_failed`, after its closing decision
/// (`closing`). This is where the decision's verdict becomes a code: a screen the package never
/// recorded ends the run with `contained_task_linear_unrecorded_screen` (Workflow #463 U1), every
/// other verdict, and a decision not made, with `page_confirmation_failed`, the loading values
/// added when the wait ended on its allowance (`loading_limit`). Both carry the word in their
/// values; the detail and the timing are the ones that end had (`elapsed` of `limit`).
///
/// Workflow #463 U1b (`contracts/linear-steps.md`, "A screen the package never recorded"): the
/// dedicated code needs the runtime's answer at the run's start (`end`) to be
/// [`UnrecordedScreenEnd::Dedicated`]; with [`UnrecordedScreenEnd::PageConfirmation`] (a scheduled
/// run past its package's break-in) the same verdict ends the run with `page_confirmation_failed`,
/// its word `unrecorded_screen` as every other verdict's word is. Either failure of that verdict
/// carries it ([`ContainedTaskError::closing_found_unrecorded`]), which names the frame.
fn closing_end(
    operation: &TaskOperation,
    step: &LinearStep,
    (attempt, intermediate_seen): (u32, bool),
    (awaited, end): (&str, UnrecordedScreenEnd),
    closing: LinearClosing<'_>,
    (elapsed, limit): (Duration, Duration),
    loading_limit: Option<LoadingLimit>,
) -> ContainedTaskError {
    match (closing.problem, end) {
        (ConfirmationProblem::UnrecordedScreen, UnrecordedScreenEnd::Dedicated) => {
            unrecorded_screen(
                operation,
                step,
                (attempt, intermediate_seen),
                awaited,
                &closing.pages,
                elapsed,
                limit,
            )
        }
        (problem, _) => {
            let failed = page_confirmation_failed(
                operation,
                step,
                attempt,
                intermediate_seen,
                awaited,
                elapsed,
                limit,
            );
            let values = failed.outcome().confirmation_problem(problem);
            let ended = failed.with_values(values).with_loading_limit(loading_limit);
            if problem == ConfirmationProblem::UnrecordedScreen {
                ended.with_closing_unrecorded()
            } else {
                ended
            }
        }
    }
}

/// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): an external step whose
/// process exited with 0 and whose destination did not pass: never retried, as an application
/// step (§5.3 h), its detail an application step's with the runner in place of the action, its
/// values naming the step and the runner. A wait that ended on the attempt's loading allowance adds
/// its loading values.
fn external_unconfirmed(
    operation: &TaskOperation,
    step: &LinearStep,
    external: &LinearExternal,
    miss: LinearMiss,
    awaited: &str,
) -> ContainedTaskError {
    ContainedTaskError::with_detail(
        EXTERNAL_UNCONFIRMED,
        format!(
            "{} attempts=1 {} intermediate_seen={}{awaited}",
            external.detail(&operation.id),
            step.transition_detail(),
            miss.kind == LinearMissKind::AfterIntermediate
        ),
    )
    .with_values(external.values(EXTERNAL_UNCONFIRMED, &operation.id))
    .with_timing(postcondition_timing(miss.elapsed, miss.limit))
    .with_loading_limit(miss.loading_limit)
}

/// An application step whose next page did not pass (§5.3 h): never retried. Workflow #407
/// LOAD-4: a wait that ended on the attempt's loading allowance adds its loading values.
fn application_unconfirmed(
    operation: &TaskOperation,
    step: &LinearStep,
    action: ApplicationLifecycleAction,
    miss: LinearMiss,
    awaited: &str,
) -> ContainedTaskError {
    ContainedTaskError::with_detail(
        APPLICATION_UNCONFIRMED,
        format!(
            "operation={} application={} attempts=1 {} intermediate_seen={}{awaited}",
            operation.id,
            application_action_name(action),
            step.transition_detail(),
            miss.kind == LinearMissKind::AfterIntermediate
        ),
    )
    .with_timing(postcondition_timing(miss.elapsed, miss.limit))
    .with_loading_limit(miss.loading_limit)
}

/// Workflow #336 R25 (ruling 5961093808): whether `page` is the main interface of a linear
/// package. Its canonical anchor is `home`, or `step_<digits>_home`, the page Lab records for
/// `--page home`. Only linear packages use this predicate; the page-graph home entry stays the
/// literal `home`.
pub fn linear_main_interface(game: &str, page: &str) -> bool {
    let anchor = crate::canonical_page_anchor(game, page);
    anchor == "home"
        || anchor
            .strip_prefix("step_")
            .and_then(|rest| rest.strip_suffix("_home"))
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

impl TaskProgram {
    /// Admission of a `linear_steps` task (§5.2): its operations form one chain from the entry
    /// page to the target page, and every page it names resolves to one detector page.
    pub(super) fn validate_linear(
        &self,
        control: &TaskControl,
        detector: &PageDetector,
    ) -> Result<LinearPlan, ContainedTaskError> {
        let invalid = |reason: &str, operation: Option<&TaskOperation>| {
            ContainedTaskError::with_detail(
                LINEAR_INVALID,
                match operation {
                    Some(operation) => format!("reason={reason} operation={}", operation.id),
                    None => format!("reason={reason}"),
                },
            )
        };
        if !self.schema_at_least(TaskSchema::V0_9)
            || control.schema_version != PHASED_CONTROL_SCHEMA
        {
            return Err(invalid("schema_version", None));
        }
        if self.phases.is_some() || control.phases.is_some() {
            return Err(invalid("phases", None));
        }
        let count = u32::try_from(self.operations.len())
            .ok()
            .filter(|count| (1..=MAX_STEPS).contains(count))
            .ok_or_else(|| invalid("operation_count", None))?;
        if self.max_steps != Some(count) || control.max_steps != Some(count) {
            return Err(invalid("max_steps", None));
        }
        for (reason, declared) in [
            ("error_pages", !self.error_pages.is_empty()),
            ("recovery", self.recovery.is_some()),
            (
                "stability_termination",
                self.stability_termination.is_some() || control.stability_termination.is_some(),
            ),
            ("post_admission_ocr", self.post_admission_ocr.is_some()),
            (
                "stop_on_confirmation",
                control.stop_on_confirmation == Some(false),
            ),
            // Workflow #428 S168-LK (the coordinator's ruling 4): a field list groups OCR fields,
            // which a step plan does not read.
            (
                super::field_list::FIELD_LISTS_MEMBER,
                self.declares_field_lists(),
            ),
        ] {
            if declared {
                return Err(invalid(reason, None));
            }
        }
        // Workflow #428 S168-LK: the members of every `read_list` step, as the page graph checks
        // them before its operation checks (`contained_task_resource_reading_invalid`,
        // `<operation id>:<member>`): at most 16 of them, a scheduling outcome, none of the members
        // a reading refuses (another effect, a key included, a retry, `transition`, `optional`, …),
        // a guard and `to` its `from` page.
        self.validate_list_reading_members()?;
        let resolve = |page: &str| resolve_page_reference(&control.game, page, detector);
        // Workflow #336 R24: the application entry `any` is never resolved to a detector page.
        // Workflow #373 NAV-3b: a linear task keeps one entry page; a set is refused.
        let entry = match self
            .single_entry_page()
            .ok_or_else(|| invalid("entry_page", None))?
        {
            ANY_PAGE => LinearFrom::Any,
            page => LinearFrom::Page(resolve(page)?),
        };
        let target = match self.target_pages()?.as_slice() {
            [page] => resolve(page.as_str())?,
            _ => return Err(invalid("target_page", None)),
        };
        let mut operation_ids = BTreeSet::new();
        let mut steps = Vec::with_capacity(self.operations.len());
        // LINEAR-IDENTITY: the select steps whose own `expect_identity` names themselves, whose
        // arrival is held to one page once the plan is known (below).
        let mut own_identities = Vec::new();
        for (index, operation) in self.operations.iter().enumerate() {
            // #411 B36/B19 (A35-S3): a wait step is a page-graph declaration. Workflow #407 LOAD-2:
            // a confirmation's wait page and loading are admitted (`validate_loading`).
            if operation.declares_wait() {
                return Err(invalid("wait", Some(operation)));
            }
            // ACT-4: final-state targets are judged by the page-graph confirmation.
            if operation.declares_expected_targets() {
                return Err(invalid("expect_targets", Some(operation)));
            }
            // Workflow #463 K1: so is an `expect_identity`, which reads a select step's choice
            // back on the page-graph destination wait; a linear arrival does not run it.
            // LINEAR-IDENTITY (`contracts/linear-steps.md`, "Select steps"): but a select step's
            // own, whose `choice_of` names the step itself, is read after the step's arrival
            // ([`PreparedContainedTask::linear_expect_identity`]); one on any other step, or one
            // that names another select step, stays refused.
            if let Some(identity) = operation
                .expect_after
                .as_ref()
                .and_then(|expectation| expectation.expect_identity.as_ref())
                .filter(|identity| {
                    self.operations
                        .iter()
                        .any(|chooser| chooser.id == identity.choice_of && chooser.select.is_some())
                })
            {
                if identity.choice_of != operation.id || operation.select.is_none() {
                    return Err(invalid("expect_identity", Some(operation)));
                }
                own_identities.push(index);
            }
            operation.validate(control, self.defaults, &self.schema_version)?;
            if !operation_ids.insert(operation.id.as_str()) {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskProgramInvalid.code(),
                ));
            }
            // Workflow #463 K1: a select step is admitted; `on_error` is a page-graph declaration.
            if operation.on_error.is_some() {
                return Err(invalid("operation_effect", Some(operation)));
            }
            // Workflow #390 EXEC-2: the observation window is a page-graph declaration. Workflow
            // #411 B12 (Q9): an input recheck of any kind is admitted under `linear_steps` too.
            if operation.observation_window.is_some() {
                return Err(invalid("observation_window", Some(operation)));
            }
            // Workflow #390 EXEC-1: candidate operations are page-graph declarations.
            if operation.when.is_some() {
                return Err(invalid("when", Some(operation)));
            }
            if operation.on_guard_refused.is_some() {
                return Err(invalid("on_guard_refused", Some(operation)));
            }
            // #411 B16 part 1: a per-run cap is a page-graph declaration; a step plan runs each
            // operation once.
            if operation.max_runs.is_some() || operation.on_max_runs.is_some() {
                return Err(invalid("max_runs", Some(operation)));
            }
            // Workflow #463 KP-1: or a key step, whose word is one of the vocabulary's; a key beside
            // another effect is `operation_effect`. Workflow #428 S168-LK: or a list reading, whose
            // members were checked above (another effect beside it is refused there). Workflow #501
            // S3: or an external step, alone too.
            let external = operation.external.is_some();
            let effect = match (
                &operation.click,
                &operation.application,
                &operation.select,
                &operation.key,
                operation.declares_read_list(),
            ) {
                (Some(_), None, None, None, false) if !external => LinearEffect::Click,
                (None, Some(application), None, None, false) if !external => {
                    LinearEffect::Application(application.action)
                }
                (None, None, Some(_), None, false) if !external => LinearEffect::Select,
                (None, None, None, Some(key), false) if !external => LinearEffect::Key(
                    StepKey::from_word(&key.key)
                        .ok_or_else(|| invalid("key_unknown", Some(operation)))?,
                ),
                (None, None, None, None, true) if !external => LinearEffect::ReadList,
                (None, None, None, None, false) if external => LinearEffect::External,
                _ => return Err(invalid("operation_effect", Some(operation))),
            };
            // Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): the external step's
            // own rules, once it is the operation's one effect.
            let external = match &operation.external {
                Some(declared) => Some(declared.admit(operation, control, invalid)?),
                None => None,
            };
            if matches!(effect, LinearEffect::Application(_))
                && (operation.retryable.is_some()
                    || operation.max_attempts.is_some()
                    || operation.retry_interval_ms.is_some())
            {
                return Err(invalid("application_retry", Some(operation)));
            }
            // Workflow #463 K1 (the coordinator's ruling 1 on board #463): nor a select step. A
            // retry after a scan would scan again after its moves; a swallowed tap ends as a click
            // step without a retry ends.
            if matches!(effect, LinearEffect::Select)
                && (operation.retryable.is_some()
                    || operation.max_attempts.is_some()
                    || operation.retry_interval_ms.is_some())
            {
                return Err(invalid("select_retry", Some(operation)));
            }
            // Workflow #463 KP-1 (the coordinator's ruling on the study of board #463): nor a key
            // step. Its key is a click step's press without a retry: one input, whose page that
            // does not come ends the run as a click step's last attempt does.
            if matches!(effect, LinearEffect::Key(_))
                && (operation.retryable.is_some()
                    || operation.max_attempts.is_some()
                    || operation.retry_interval_ms.is_some())
            {
                return Err(invalid("key_retry", Some(operation)));
            }
            // Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page"): a press
            // count is a click step's; the declaration gate refuses it beside any other effect, and
            // its form, first.
            let presses = match &operation.presses {
                None => None,
                Some(_) if !matches!(effect, LinearEffect::Click) => {
                    return Err(invalid("operation_effect", Some(operation)));
                }
                Some(TaskPresses::Constant(count)) => Some(LinearPresses::Constant(*count)),
                Some(TaskPresses::Parameter(parameter)) => Some(LinearPresses::Parameter {
                    fact_key: parameter.fact_key.clone(),
                    minus: parameter.minus.unwrap_or(0),
                }),
                // Workflow #506 S4 (`contracts/linear-steps.md`, "The maximum"): the member is
                // written only to ask for it; the declaration gate refuses `false` first.
                Some(maximum @ TaskPresses::Maximum(_)) => {
                    if !maximum.asks_maximum() {
                        return Err(invalid("presses_maximum", Some(operation)));
                    }
                    Some(LinearPresses::Maximum)
                }
            };
            let from = if operation.from == ANY_PAGE {
                if index != 0 {
                    return Err(invalid("any_from", Some(operation)));
                }
                // Workflow #463 K1: a select step chooses on a page, so it never starts from any
                // screen either; Workflow #463 KP-1: nor does a key step, whose guard is on a page;
                // Workflow #428 S168-LK: nor does a list reading, whose list is on its page;
                // Workflow #501 S3 (E5): nor does an external step, whose page is recognised before
                // the instance is lent.
                if matches!(
                    effect,
                    LinearEffect::Click
                        | LinearEffect::Select
                        | LinearEffect::Key(_)
                        | LinearEffect::ReadList
                        | LinearEffect::External
                ) {
                    return Err(invalid("any_requires_application", Some(operation)));
                }
                LinearFrom::Any
            } else {
                LinearFrom::Page(resolve(operation.from.as_str())?)
            };
            let to = match operation.destination_pages()?.as_slice() {
                [page] => resolve(page.as_str())?,
                _ => return Err(invalid("destination", Some(operation))),
            };
            // Workflow #428 S168-LK: a list reading alone stays on its page (its `to` is its
            // `from`, checked with its members above). Workflow #477 LR-1: and a press step, which
            // must; the declaration gate refuses one whose destination is written as another page
            // first. Workflow #501 S3 (K3): and an external step may, as a list reading.
            let stays = matches!(&from, LinearFrom::Page(page) if *page == to);
            // Workflow #463 SELECT-STAY (`contracts/linear-steps.md`, "Select steps"): and a select
            // step may, where it declares its own `expect_identity` (taken above), the one evidence
            // of its choice on a page that does not change.
            if stays
                && matches!(effect, LinearEffect::Select)
                && own_identities.last() != Some(&index)
            {
                return Err(invalid("select_stay_identity", Some(operation)));
            }
            if (stays
                && !matches!(
                    effect,
                    LinearEffect::ReadList | LinearEffect::External | LinearEffect::Select
                )
                && presses.is_none())
                || (presses.is_some() && !stays)
            {
                return Err(invalid("to_equals_from", Some(operation)));
            }
            let transition = match &operation.transition {
                None => None,
                Some(TaskTransition::Page {
                    page_id,
                    timeout_ms,
                    interval_ms,
                }) => {
                    let page = resolve(page_id.as_str())?;
                    if page == to || matches!(&from, LinearFrom::Page(from) if *from == page) {
                        return Err(invalid("transition_page", Some(operation)));
                    }
                    if timeout_ms.is_some_and(|value| value == 0 || value > MAX_TASK_TIMEOUT_MS) {
                        return Err(invalid("transition_timeout", Some(operation)));
                    }
                    // PERF-B1 (R2): bounded as the control's interval is; the run checks the
                    // ceiling in effect.
                    if interval_ms
                        .is_some_and(|value| value == 0 || value > MAX_DECLARED_INTERVAL_MS)
                    {
                        return Err(invalid("transition_interval", Some(operation)));
                    }
                    let arrival = operation.effective_timing(control);
                    Some(LinearTransition::Page {
                        page,
                        timeout: Duration::from_millis(
                            timeout_ms.unwrap_or(arrival.timeout.milliseconds),
                        ),
                        interval: Duration::from_millis(
                            interval_ms.unwrap_or(control.capture_interval().milliseconds),
                        ),
                    })
                }
                Some(TaskTransition::Window { min_ms, max_ms }) => {
                    if min_ms > max_ms
                        || *max_ms == 0
                        || *max_ms > MAX_TASK_TIMEOUT_MS
                        || *min_ms >= control.task_timeout().milliseconds
                    {
                        return Err(invalid("transition_window", Some(operation)));
                    }
                    Some(LinearTransition::Window {
                        min: Duration::from_millis(*min_ms),
                        max: Duration::from_millis(*max_ms),
                    })
                }
            };
            // Workflow #339: the first step is the only page the entry gate checks, and an
            // optional application step would be a conditional restart.
            let optional = match &operation.optional {
                None => None,
                Some(_) if index == 0 => {
                    return Err(invalid("optional_first_step", Some(operation)));
                }
                Some(_) if matches!(effect, LinearEffect::Application(_)) => {
                    return Err(invalid("optional_application", Some(operation)));
                }
                // Workflow #463 K1: a select step's page is its list, which it reads whatever it
                // shows; skipping it when absent would be no choice.
                Some(_) if matches!(effect, LinearEffect::Select) => {
                    return Err(invalid("select_optional", Some(operation)));
                }
                Some(optional) if optional.settle_ms > MAX_STEP_TIMEOUT_MS => {
                    return Err(invalid("optional_settle", Some(operation)));
                }
                Some(optional) => Some(Duration::from_millis(optional.settle_ms)),
            };
            // Workflow #407 LOAD-2 (design `model-loading.md` §5): a page the step's loading adds,
            // or its wait page, is none of its own pages: a frame of it never proves the input.
            // LOAD-4: the step's waits evaluate them by these ids. LOAD-4b: nor a page of its run,
            // checked once the runs are known.
            let mut loading_added = Vec::new();
            for page in operation.loading_added_pages() {
                let page = resolve(page)?;
                let transition_page = matches!(
                    &transition,
                    Some(LinearTransition::Page { page: passed, .. }) if *passed == page
                );
                if page == to
                    || transition_page
                    || matches!(&from, LinearFrom::Page(from) if *from == page)
                {
                    return Err(invalid("loading_page", Some(operation)));
                }
                loading_added.push(page);
            }
            steps.push(LinearStep {
                from,
                to,
                effect,
                transition,
                optional,
                run: None,
                loading_added,
                presses,
                external,
            });
        }
        // Workflow #477 LR-1 fix round 1 (the coordinator's ruling on the review): a press step's
        // presses add to what its page shows when it begins, so an earlier step of the plan leads
        // into its page from another page (never the first step); the declaration gate refuses one
        // as written first, and admission compares the pages it resolved.
        for (index, step) in steps.iter().enumerate() {
            if step.presses.is_some()
                && !steps[..index]
                    .iter()
                    .any(|earlier| earlier.to == step.to && earlier.from != step.from)
            {
                return Err(invalid(
                    "presses_not_entered",
                    Some(&self.operations[index]),
                ));
            }
        }
        if steps[0].from != entry {
            return Err(invalid("entry_page", Some(&self.operations[0])));
        }
        // Workflow #336 L2b (R24): an application entry recognizes nothing before its effect, so
        // there is no first step a prerequisite package could lead to.
        if entry == LinearFrom::Any && control.prerequisite_package_id.is_some() {
            return Err(invalid(
                "prerequisite_with_application_entry",
                Some(&self.operations[0]),
            ));
        }
        for (index, pair) in steps.windows(2).enumerate() {
            if !matches!(&pair[1].from, LinearFrom::Page(from) if *from == pair[0].to) {
                return Err(invalid("chain", Some(&self.operations[index + 1])));
            }
            // Workflow #428 S168-LK: the operation before a run of optional steps chooses the next
            // operation by the page its input reaches; a list reading has no such input.
            if matches!(pair[0].effect, LinearEffect::ReadList) && pair[1].optional.is_some() {
                return Err(invalid(
                    "read_list_before_optional",
                    Some(&self.operations[index]),
                ));
            }
            // After a stop the assigned application is not in the foreground, where the
            // foreground gate refuses every pointer input: only a launch or restart may follow.
            if matches!(
                pair[0].effect,
                LinearEffect::Application(ApplicationLifecycleAction::Stop)
            ) && !matches!(
                pair[1].effect,
                LinearEffect::Application(
                    ApplicationLifecycleAction::Launch | ApplicationLifecycleAction::Restart
                )
            ) {
                return Err(invalid(
                    "input_after_application_stop",
                    Some(&self.operations[index + 1]),
                ));
            }
        }
        let last = steps.len() - 1;
        // Workflow #428 S168-LK: a list reading ends on its own page and leaves its last viewport
        // to the next step; as the last step, no input and no wait would end the run on its target.
        if matches!(steps[last].effect, LinearEffect::ReadList) {
            return Err(invalid("read_list_last", Some(&self.operations[last])));
        }
        if steps[last].to != target {
            return Err(invalid("target_page", Some(&self.operations[last])));
        }
        // Workflow #336 R25: a launch or restart is complete only on the main interface
        // (`linear_main_interface`); one such page must follow the last of them.
        let last_start = steps.iter().rposition(|step| {
            matches!(
                step.effect,
                LinearEffect::Application(
                    ApplicationLifecycleAction::Launch | ApplicationLifecycleAction::Restart
                )
            )
        });
        if let Some(start) = last_start
            && !steps[start..]
                .iter()
                .any(|step| linear_main_interface(&control.game, &step.to))
        {
            return Err(invalid(
                "application_without_home",
                Some(&self.operations[start]),
            ));
        }
        // Workflow #339: the first main interface after the last launch or restart is the page
        // of a required operation, so every path through the runs reaches it.
        if let Some(home) = last_start.and_then(|start| {
            steps[start..]
                .iter()
                .position(|step| linear_main_interface(&control.game, &step.to))
                .map(|offset| start + offset + 1)
        }) && steps.get(home).is_some_and(|step| step.optional.is_some())
        {
            return Err(invalid(
                "optional_restart_segment_end",
                Some(&self.operations[home]),
            ));
        }
        let runs = optional_runs(&mut steps)
            .map_err(|(reason, index)| invalid(reason, Some(&self.operations[index])))?;
        // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): the loop, once every
        // step and its runs of optional operations are admitted.
        // Fix round 1: its refusals are this admission's own, built by `invalid`. Workflow #506 S2:
        // its `reads` names reading marks of the task.
        let linear_loop = match &self.linear_loop {
            None => None,
            Some(declared) => Some(declared.admit(
                &self.operations,
                (steps.as_slice(), runs.as_slice()),
                (
                    self.resource_readings.as_deref().unwrap_or_default(),
                    control.game.as_str(),
                ),
                control.task_timeout().milliseconds,
                invalid,
            )?),
        };
        // LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"; ruling A5): `again`, once every
        // step and its runs of optional operations are admitted and after the loop, before the
        // rules that read the whole plan; its refusals are this admission's own, built by
        // `invalid`.
        let again = match &self.again {
            None => None,
            Some(declared) => Some(declared.admit(
                &self.operations,
                (steps.as_slice(), runs.as_slice()),
                (
                    self.resource_adjustments.as_deref().unwrap_or_default(),
                    self.linear_loop.is_some(),
                ),
                (target.as_str(), control.task_timeout().milliseconds),
                invalid,
            )?),
        };
        // Workflow #463 K2: the endings are added once the scheduling outcome is checked below, so
        // the loading pages are held to the candidates they held before.
        let mut plan = LinearPlan {
            target,
            steps,
            runs,
            endings: Vec::new(),
            linear_loop,
            again,
        };
        // Workflow #407 LOAD-4b (register §1.265): nor any other page the step's waits await, an
        // optional page of its run (Workflow #339) or the run's skip target, in the largest
        // candidate set of each step. Under `execution.loading.mode` `on` such a page is a
        // transition frame on every frame it shows, never a candidate, so the wait could only
        // spend its allowance and fail.
        let none_handled = BTreeSet::new();
        for (index, step) in plan.steps.iter().enumerate() {
            let awaited = plan.candidates(index, &none_handled).pages;
            if step
                .loading_added
                .iter()
                .any(|page| awaited.contains(&page.as_str()))
            {
                return Err(invalid("loading_page", Some(&self.operations[index])));
            }
        }
        if let Some(declaration) = &self.scheduling_outcome {
            declaration.validate().map_err(|_| {
                ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskOutcomeDeclarationInvalid.code(),
                )
            })?;
            // Workflow #390 OUT-2: nor a designated effect set.
            if declaration.has_designated_effect() {
                return Err(invalid("designated_operation", None));
            }
            // Workflow #463 K1: the page of each select step that declares `on_empty`, on which
            // its empty decision ends the run. Workflow #482 K1-S2: with its `passed_over_key`,
            // when it declares one, which ends it there too, an uncertain end.
            let empty_ends = plan
                .steps
                .iter()
                .zip(&self.operations)
                .filter_map(
                    |(step, operation)| match (&step.from, operation.on_empty_key()) {
                        (LinearFrom::Page(page), Some(key)) => Some((
                            page.as_str(),
                            (key, operation.on_empty_passed_over_key()),
                            operation,
                        )),
                        _ => None,
                    },
                )
                .collect::<Vec<_>>();
            // Workflow #463 K2 (`contracts/linear-steps.md`, "Endings"): every other terminal page
            // is an ending page, a page no operation leaves or reaches (a page of the path is
            // `terminal_page`, as before), and no operation's intermediate page or a page its
            // confirmation's loading adds, which its waits evaluate apart from its candidates
            // (`ending_page`). The host keys a run by the one mapping that lists the page it
            // finished on: one detector page that two mappings list, in two spellings the
            // declaration's own check (`mapping_overlap`, which compares them as written) does
            // not see, is `terminal_page_duplicate`. Workflow #482 K1-S2: the host keys an
            // uncertain end among the `uncertain` mappings and every other end among the others,
            // so only two mappings of one kind that list one page are.
            let on_path = |page: &str| {
                plan.steps.iter().any(|step| {
                    step.to == page
                        || matches!(&step.from, LinearFrom::Page(from) if from.as_str() == page)
                })
            };
            let in_waits = |page: &str| {
                plan.steps.iter().any(|step| {
                    let intermediate = match &step.transition {
                        Some(LinearTransition::Page { page: passed, .. }) => {
                            passed.as_str() == page
                        }
                        _ => false,
                    };
                    intermediate
                        || step
                            .loading_added
                            .iter()
                            .any(|added| added.as_str() == page)
                })
            };
            let mut listed = std::collections::BTreeMap::new();
            let mut endings = Vec::new();
            for (index, mapping) in declaration.mappings().iter().enumerate() {
                for page in mapping.terminal_pages() {
                    let page = resolve(page.as_str())?;
                    if listed
                        .insert((page.clone(), mapping.uncertain()), index)
                        .is_some_and(|other| other != index)
                    {
                        return Err(invalid("terminal_page_duplicate", None));
                    }
                    if page == plan.target || empty_ends.iter().any(|(empty, ..)| *empty == page) {
                        continue;
                    }
                    if on_path(&page) {
                        return Err(invalid("terminal_page", None));
                    }
                    if in_waits(&page) {
                        return Err(invalid("ending_page", None));
                    }
                    if !endings.contains(&page) {
                        endings.push(page);
                    }
                }
            }
            // Workflow #463 K2 fix round 1: any success of a package that declares `store_update`
            // clears the instance's update requirement (UPD-1), and a run that finished on an
            // ending page is a success, so such a package declares no ending page.
            if control.store_update.is_some() && !endings.is_empty() {
                return Err(invalid("store_update_endings", None));
            }
            // Workflow #463 K1: the host derives a run's key from the page it finished on, and
            // the page-graph coverage check that gives an `on_empty` page its key is not run
            // here: by the one keyed-terminal rule, exactly one mapping lists the step's page,
            // and its key is the step's `on_empty` key. The task has no designated effect.
            // Workflow #482 K1-S2: and for its `passed_over_key`, exactly one `uncertain` mapping
            // lists the page, and its key is that key (the same refusal).
            for (page, (key, passed_over_key), operation) in empty_ends {
                // K1 fix round 1: nor is that page the target page. Its one mapping would be the
                // `on_empty` key's, and the host, which keys a run by the page it finished on,
                // would record a run that reached the target as one that found nothing.
                if page == plan.target {
                    return Err(invalid("select_on_empty_target", Some(operation)));
                }
                let ends = std::iter::once((key, false))
                    .chain(passed_over_key.map(|passed_over_key| (passed_over_key, true)));
                for (key, uncertain) in ends {
                    if !keyed_terminal_holds(
                        declaration,
                        SchedulingEffectCondition::NoDesignatedEffect,
                        key,
                        uncertain,
                        &|mapped: &str| crate::page_anchor_matches(&control.game, page, mapped),
                    ) {
                        return Err(invalid("select_on_empty_terminal", Some(operation)));
                    }
                }
            }
            plan.endings = endings;
        }
        // LINEAR-IDENTITY (`contracts/linear-steps.md`, "Select steps"): a select step's own
        // `expect_identity` reads the one page its tap reaches, its destination. A step before a
        // run of optional operations may reach the run's pages and its skip target
        // (`expect_identity_optional`); a last step outside a run may reach an ending page beside
        // its destination (`expect_identity_ending`).
        for index in own_identities {
            if plan.steps[index].run.is_some() {
                return Err(invalid(
                    "expect_identity_optional",
                    Some(&self.operations[index]),
                ));
            }
            // LINEAR-AGAIN: a step of `again`'s block may await the block's page beside its
            // destination; passing there, it reads no identity (`run_linear_step`).
            if plan.candidates(index, &none_handled).own_count() != 1 {
                return Err(invalid(
                    "expect_identity_ending",
                    Some(&self.operations[index]),
                ));
            }
        }
        Ok(plan)
    }
}

impl PreparedContainedTask {
    /// Workflow #463 K2 (`contracts/linear-steps.md`, "Endings", "Prerequisite packages"): whether
    /// this admitted `linear_steps` package declares an ending page, a terminal page of its
    /// `scheduling_outcome` that names neither its target page nor the page of a select step that
    /// declares `on_empty`. Pages are compared by their canonical anchors, which name one detector
    /// page each once admission resolved them, so these are the plan's endings. Such a package may
    /// end its run on its ending page, short of a dependent package's entry page.
    pub(super) fn declares_linear_endings(&self) -> bool {
        if self.control.execution_mode != LINEAR_STEPS {
            return false;
        }
        let Some(declaration) = &self.scheduling_outcome else {
            return false;
        };
        let game = self.control.game.as_str();
        let mut usual = self.terminal_page_anchors();
        usual.extend(
            self.program
                .operations
                .iter()
                .filter(|operation| operation.on_empty_key().is_some())
                .map(|operation| crate::canonical_page_anchor(game, &operation.from)),
        );
        declaration
            .mappings()
            .iter()
            .flat_map(|mapping| mapping.terminal_pages())
            .any(|page| !usual.contains(&crate::canonical_page_anchor(game, page)))
    }

    /// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"; the coordinator's ruling on the
    /// study of board #463: refused by the capability table before any capture, with a code of its
    /// own): the run of an admitted plan with a key step asks the runtime once whether the
    /// instance's input sends the key of its first key step, after `RunStarted` and before any
    /// capture, input or effect intent. Where it does not, the run ends here with
    /// `contained_task_linear_key_unsupported`, naming that step (`pack_operation_id`): nothing
    /// was sent and no effect was intended, so no record of the run can call an effect
    /// indeterminate. A plan without a key step asks nothing.
    pub(super) fn refuse_unsendable_key<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        plan: &LinearPlan,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let Some((operation, key)) = plan.steps.iter().zip(&self.program.operations).find_map(
            |(step, operation)| match step.effect {
                LinearEffect::Key(key) => Some((operation, key)),
                _ => None,
            },
        ) else {
            return Ok(());
        };
        match runtime
            .key_input_support(key)
            .map_err(ContainedTaskRunError::operation::<R>)?
        {
            KeyInputSupport::Supported => Ok(()),
            KeyInputSupport::Unsupported => Err(ContainedTaskError::with_detail(
                KEY_UNSUPPORTED,
                format!("operation={}", operation.id),
            )
            .with_values(Outcome::new(KEY_UNSUPPORTED).pack_operation_id(operation.id.as_str()))
            .into()),
        }
    }

    /// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps", K4): the run of an admitted
    /// plan with external steps asks the runtime once for each runner they name, in path order,
    /// whether its configuration names it, after `RunStarted` and before any capture, input or
    /// effect intent, as an instance without an assigned application refuses an application step
    /// there. The first it does not name ends the run here with `external_runner_unknown`, naming
    /// the first step of that runner (`pack_operation_id`, `external_runner`): nothing was sent
    /// and nothing was lent. A plan without an external step asks nothing. Workflow #501 S4 and
    /// P2 fix round 1: a runner whose file does not pass its check, and a `proxy` runner on a
    /// handset, end it there the same way with their own codes.
    pub(super) fn refuse_unknown_runner<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        plan: &LinearPlan,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let mut asked = BTreeSet::new();
        for (step, operation) in plan.steps.iter().zip(&self.program.operations) {
            let Some(external) = &step.external else {
                continue;
            };
            if !asked.insert(external.runner()) {
                continue;
            }
            match runtime
                .external_runner_support(external.runner())
                .map_err(ContainedTaskRunError::operation::<R>)?
            {
                ExternalRunnerSupport::Configured => {}
                ExternalRunnerSupport::Unknown => {
                    return Err(external.unknown_runner(&operation.id).into());
                }
                // Workflow #501 S4: a file of the runner that does not pass its check now refuses
                // the run here as well, with `external_runner_hash_mismatch`.
                ExternalRunnerSupport::HashMismatch { file, state } => {
                    return Err(external.hash_mismatch(&operation.id, file, state).into());
                }
                // Workflow #501 P2 fix round 1: a `proxy` runner on a handset, with
                // `external_proxy_backend_unsupported`.
                ExternalRunnerSupport::ProxyBackendUnsupported => {
                    return Err(external.proxy_backend_unsupported(&operation.id).into());
                }
            }
        }
        Ok(())
    }

    /// Workflow #501 S4 (`contracts/linear-steps.md`, "External steps"; the coordinator's ruling,
    /// item 1 of what S3 left to S4): the same question as [`Self::refuse_unknown_runner`], asked
    /// by the host once the run's start is recorded and before anything of it touches the device:
    /// the store's foreground, a handset's start gate, an entry gate's first capture, a
    /// prerequisite, navigation or return-home layer, the package's own first capture. A package
    /// that is no `linear_steps` package, or holds no external step, asks nothing. The kernel's own
    /// run asks the same again after `RunStarted`, with the same answer.
    pub fn refuse_unready_runners<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        if self.control.execution_mode != LINEAR_STEPS
            || !self
                .program
                .operations
                .iter()
                .any(|operation| operation.external.is_some())
        {
            return Ok(());
        }
        let plan = self
            .program
            .validate_linear(&self.control, &self.detector)?;
        self.refuse_unknown_runner(runtime, &plan)
    }

    /// Workflow #501 S4: the package's external steps, each its operation id and its runner's
    /// identifier, in the order the package writes them; empty for a package that is no
    /// `linear_steps` package or holds none. The host tags the start of such a step of the run's
    /// own package with its runner (ledger revision 14, `external`).
    pub fn external_steps(&self) -> Vec<(String, String)> {
        if self.control.execution_mode != LINEAR_STEPS {
            return Vec::new();
        }
        self.program
            .operations
            .iter()
            .filter_map(|operation| {
                operation
                    .external
                    .as_ref()
                    .map(|external| (operation.id.clone(), external.runner().to_owned()))
            })
            .collect()
    }

    /// Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page"; the coordinator's
    /// rulings 1 and 3): how often each step of `plan` presses, in path order, `None` for a step
    /// that declares no count. A constant is its count. A dispatch parameter's value is read once,
    /// for every such step, from the instance's fact snapshot the runtime gives the run, as a page
    /// graph reads its designated effects' fact caps (an unexpired integer from 0 to 1000,
    /// [`CapFacts::read`]), and the step's `minus` is taken off it, never below 0. A value that
    /// cannot be read ends the run here, after `RunStarted` and before any capture, input or effect
    /// intent, with `contained_task_designated_effect_cap_unresolved`, naming the step
    /// (`pack_operation_id`) and the key (`fact_key`) with why (`unknown_reason`, or `count` and
    /// `limit_count`). A plan without such a step reads nothing.
    fn linear_press_counts<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        plan: &LinearPlan,
    ) -> Result<Vec<Option<u32>>, ContainedTaskRunError<R::Error>> {
        let mut facts: Option<CapFacts> = None;
        let mut counts = Vec::with_capacity(plan.steps.len());
        for (step, operation) in plan.steps.iter().zip(&self.program.operations) {
            counts.push(match &step.presses {
                None => None,
                Some(LinearPresses::Constant(count)) => Some(*count),
                // Workflow #506 S4: one press of the maximum; the run that reaches it was not
                // refused before its first capture ([`Self::refuse_maximum_press`]).
                Some(LinearPresses::Maximum) => Some(1),
                Some(LinearPresses::Parameter { fact_key, minus }) => {
                    let read = match facts.take() {
                        Some(read) => read,
                        None => self.cap_facts(runtime, &operation.id, fact_key)?,
                    };
                    let value = read.read(&operation.id, fact_key);
                    facts = Some(read);
                    Some(value?.saturating_sub(*minus))
                }
            });
        }
        Ok(counts)
    }
}

/// Workflow #339 §3.2: the maximal runs of optional operations, the operation before each run
/// and its members linked to it. A refusal is a `contained_task_linear_invalid` reason and the
/// index of the operation at fault.
fn optional_runs(steps: &mut [LinearStep]) -> Result<Vec<OptionalRun>, (&'static str, usize)> {
    let mut runs = Vec::new();
    let mut index = 0;
    while index < steps.len() {
        if steps[index].optional.is_none() {
            index += 1;
            continue;
        }
        // The first operation is never optional: `start - 1` is the required one before the run.
        let start = index;
        while steps.get(index).is_some_and(|step| step.optional.is_some()) {
            index += 1;
        }
        let members = (start..index).collect::<Vec<_>>();
        let skip_page = steps[index - 1].to.clone();
        {
            // The pages the run's inputs may reach, and the page of the operation before it,
            // which its retry decision adds, are distinct: no candidate list repeats a page.
            let mut reachable = BTreeSet::new();
            for &member in &members {
                if !reachable.insert(steps[member].from.label()) {
                    return Err(("optional_candidates", member));
                }
            }
            if !reachable.insert(skip_page.as_str()) {
                return Err(("optional_candidates", index - 1));
            }
            if reachable.contains(steps[start - 1].from.label()) {
                return Err(("optional_candidates", start - 1));
            }
            // An intermediate page differs from every page its operation's input may reach.
            for (offset, step) in steps[start - 1..index].iter().enumerate() {
                if let Some(LinearTransition::Page { page, .. }) = &step.transition
                    && reachable.contains(page.as_str())
                {
                    return Err(("transition_page", start - 1 + offset));
                }
            }
        }
        for step in &mut steps[start - 1..index] {
            step.run = Some(runs.len());
        }
        runs.push(OptionalRun {
            members,
            skip_page,
            next: (index < steps.len()).then_some(index),
        });
    }
    Ok(runs)
}

impl PreparedContainedTask {
    /// Runs an admitted linear task after `PackageAdmitted` and `RunStarted` (§5.3).
    pub(super) fn run_linear_steps<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        plan: &LinearPlan,
        mut run: LinearRun,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        // Workflow #477 LR-1: every press step's count, read before the run's first capture; a
        // count that cannot be read ends the run here, before any input.
        let press_counts = self.linear_press_counts(runtime, plan)?;
        // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): the rounds in effect of
        // the plan's loop, read once, before the run's first capture; a plan without a loop reads
        // nothing.
        let rounds_of_loop = self.loop_rounds(runtime, plan.linear_loop.as_ref())?;
        // Workflow #428 DIAG-SI: an admitted plan always has a first step.
        let first = plan
            .steps
            .first()
            .ok_or_else(|| invariant_broken(|outcome| outcome))?;
        // An application entry captures nothing before its effect (R24): no frame, no wait.
        let mut observation = match &first.from {
            LinearFrom::Any => None,
            LinearFrom::Page(page) => {
                let entry_started = budget_now(runtime, run.timing.pace());
                // Workflow #407 LOAD-4 (§5): the entry wait has an allowance of its own, the
                // package's, as a page wait has.
                let mut loading = LoadingAllowance::for_page_wait(self, run.pacing);
                let entered = self.linear_wait(
                    runtime,
                    &[page.as_str()],
                    run.step_timeout,
                    run.capture_interval,
                    LinearWaitPurpose::Entry,
                    (run, &mut loading),
                )?;
                match entered {
                    Ok(observed) => Some(observed),
                    Err(loading_limit) => {
                        return Err(ContainedTaskError::with_detail(
                            ENTRY_UNMATCHED,
                            format!("page={page}"),
                        )
                        .with_timing(Some(TaskTimingFailure {
                            scope: TaskTimingScope::PageRecognition,
                            stage: TaskTimingStage::EntryRecognition,
                            elapsed_ms: budget_elapsed_since(
                                runtime,
                                run.timing.pace(),
                                entry_started,
                            )
                            .as_millis() as u64,
                            limit_ms: run.step_timeout.as_millis() as u64,
                            required_delay_ms: None,
                        }))
                        .with_loading_limit(loading_limit)
                        .into());
                    }
                }
            }
        };
        // Workflow #384 D2-S2 (model §3.5): the entry frame goes to recognition when the entry
        // page carries marks the run reads. A linear frame is captured without the run's
        // collector, so its page gate keeps no observation for the marks (Workflow #396 REC-6).
        if let Some(observed) = &observation {
            self.hand_off_reading_frame(
                runtime,
                ocr_collector,
                &observed.page_label,
                &observed.scene,
                observed.captured_at,
                RememberedOcrObservations::default(),
                run.timing.pace(),
            )?;
        }
        // Workflow #384 D2-S2 (model §3.4): with a requested key set, a segment that reaches no
        // page marking one of its keys is not run; the run stays on the entry page it starts
        // and ends on.
        let unread_segments = match ocr_collector
            .reading_relay
            .as_ref()
            .filter(|relay| relay.requested().is_some())
        {
            Some(relay) => {
                plan.segments_without_reads(|page| relay.marks_wanted_on(&self.control.game, page))
            }
            None => std::collections::BTreeMap::new(),
        };
        // Workflow #339 §3.3: a cursor over the operations. `dispatched` counts the operations
        // run, as the page-graph path counts its steps, and is the next `step_index`; a skipped
        // optional operation writes nothing. The next operation follows from the page that
        // passed, never from a comparison with the target page. Without an optional operation
        // every operation runs in order and `dispatched` is the operation index.
        // Workflow #428 DIAG-SI: the cursor's own bookkeeping, a Runtime-internal invariant.
        let state_invalid = || invariant_broken(|outcome| outcome);
        let mut current = 0;
        let mut dispatched = 0_u32;
        let mut handled = BTreeSet::new();
        // Workflow #506 S1: the rounds the loop made so far, in the run's memory only.
        let mut rounds_made = 0_u32;
        // Workflow #506 S2: the round's readings of a loop that declares `reads`, in the run's
        // memory only: none when a round starts, judged by the select that opens it.
        let mut round_readings: Option<RoundReadings> = None;
        // LINEAR-AGAIN: the rounds of `again`'s block that did not take so far, in the run's memory
        // only.
        let mut rounds_not_taken = 0_u32;
        loop {
            if let Some(after) = unread_segments.get(&current) {
                if *after >= plan.steps.len() {
                    break;
                }
                current = *after;
                continue;
            }
            let (operation, step) = self
                .program
                .operations
                .get(current)
                .zip(plan.steps.get(current))
                .ok_or_else(state_invalid)?;
            // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): where the cursor
            // reaches the loop's first operation a round may start. The rounds made, then the time
            // left, decide first; an end goes to the operation after the loop's last, which decides
            // on the frame the cursor holds, the loop page's. A round that starts hands its first
            // operation the round's condition.
            let round = match (plan.linear_loop.as_ref(), rounds_of_loop) {
                (Some(body), Some(rounds)) if current == body.first => {
                    if let Some(end) = self.round_end(
                        runtime,
                        run.timing,
                        (body, rounds),
                        (operation, step.from.label(), rounds_made),
                    ) {
                        runtime
                            .record_loop_exit(end)
                            .map_err(ContainedTaskRunError::Boundary)?;
                        current = body.last + 1;
                        continue;
                    }
                    // Workflow #506 S2: no reading of an earlier round stands in this one.
                    round_readings = None;
                    Some(RoundGate {
                        condition: body.condition.as_ref(),
                        made: rounds_made,
                        rounds,
                    })
                }
                _ => None,
            };
            // Workflow #506 S2 (`contracts/linear-steps.md`, "What a round reads"): a step of the
            // body of a loop that declares `reads` takes the round's readings, which the select that
            // opens the round judges and every select of the body decides with.
            let reads = match plan.linear_loop.as_ref() {
                Some(body)
                    if !body.reads.is_empty() && (body.first..=body.last).contains(&current) =>
                {
                    Some(RoundReads::new(&body.reads, &mut round_readings))
                }
                _ => None,
            };
            // Workflow #463 U1 (R25-1): a `launch` or a `restart` opens the restart segment.
            // Workflow #479 IOS-ENTRY: and its arrival waits through frames of the other
            // orientation; every other step's waits do not.
            run.after_application = matches!(
                step.effect,
                LinearEffect::Application(
                    ApplicationLifecycleAction::Launch | ApplicationLifecycleAction::Restart
                )
            );
            if run.after_application {
                run.restart_segment = true;
            }
            let candidates = plan.candidates(current, &handled);
            let ended = match press_counts.get(current).copied().flatten() {
                // Workflow #477 LR-1: a press step presses its count on its page.
                Some(count) => self.run_linear_presses(
                    runtime,
                    &mut run,
                    (dispatched, count),
                    (operation, step),
                    &candidates,
                    (observation, round),
                )?,
                None => self.run_linear_step(
                    runtime,
                    &mut run,
                    dispatched,
                    operation,
                    step,
                    &candidates,
                    observation,
                    RoundStep { gate: round, reads },
                )?,
            };
            // LINEAR-AGAIN (ruling A2): a step of `again`'s block that leaves another page arrived
            // on the block's page, which it awaits after its own candidates: the round did not take.
            let ended = match ended {
                LinearStepEnd::Reached(reached)
                    if candidates.again_arrived(&reached.page_label) =>
                {
                    LinearStepEnd::Again(reached)
                }
                ended => ended,
            };
            let reached = match ended {
                LinearStepEnd::Reached(reached) => *reached,
                // Workflow #463 K1 (`contracts/linear-steps.md`, "Select steps"): the run ends
                // Completed on the select step's page with its `on_empty` key, the step counted,
                // as the page graph finishes a keyed end; no run state machine is needed.
                LinearStepEnd::Empty(empty) => {
                    let executed_steps = dispatched.checked_add(1).ok_or_else(state_invalid)?;
                    return self.finish_success_with_key(
                        runtime,
                        ocr_collector,
                        Some(empty.page_label),
                        (executed_steps, &[]),
                        Some(empty.outcome_key),
                        run.timing.pace(),
                    );
                }
                // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): the round's
                // condition was read on its frame and does not hold. The loop ends there, the step
                // counted, and the operation after its last decides on that frame.
                LinearStepEnd::NotMet(frame) => {
                    let (Some(body), Some(rounds)) = (plan.linear_loop.as_ref(), rounds_of_loop)
                    else {
                        return Err(state_invalid().into());
                    };
                    dispatched = dispatched.checked_add(1).ok_or_else(state_invalid)?;
                    let end = loop_end(
                        ExecutionKernelCode::ContainedTaskLoopConditionNotMet.code(),
                        operation,
                        &frame.page_label,
                        rounds_made,
                        rounds,
                    );
                    runtime
                        .record_loop_exit(end)
                        .map_err(ContainedTaskRunError::Boundary)?;
                    observation = Some(*frame);
                    current = body.last + 1;
                    continue;
                }
                // LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"; rulings A3 and A4): the
                // round did not take. The step is counted and finished on the block's page; the
                // frame that page passed on goes to recognition as an arrival's does, and confirms
                // no adjustment. With rounds left the run goes through the block again from its
                // first operation on the frame the block's page passes on after the settle; with
                // none it ends there.
                LinearStepEnd::Again(frame) => {
                    let again = plan.again.as_ref().ok_or_else(state_invalid)?;
                    dispatched = dispatched.checked_add(1).ok_or_else(state_invalid)?;
                    rounds_not_taken = rounds_not_taken.checked_add(1).ok_or_else(state_invalid)?;
                    self.hand_off_reading_frame(
                        runtime,
                        ocr_collector,
                        &frame.page_label,
                        &frame.scene,
                        frame.captured_at,
                        RememberedOcrObservations::default(),
                        run.timing.pace(),
                    )?;
                    observation = Some(self.linear_go_again(
                        runtime,
                        run,
                        (again, rounds_not_taken),
                        (operation, &*frame),
                    )?);
                    current = again.first;
                    continue;
                }
            };
            // Workflow #463 U1 (R25-1): a step that arrived on the main interface closes it.
            if linear_main_interface(&self.control.game, &reached.page_label) {
                run.restart_segment = false;
            }
            // Workflow #428 S168-LK: a list reading arrives nowhere: its last viewport, a frame of
            // the page the step before it arrived on, is neither handed to recognition again nor
            // confirms an adjustment, as on the page graph; it is the next step's decision frame.
            let read_list = matches!(step.effect, LinearEffect::ReadList);
            // Workflow #384 D2-S2 (model §3.5): the frame the step arrived on goes to
            // recognition when its page carries marks the run reads.
            if !read_list {
                self.hand_off_reading_frame(
                    runtime,
                    ocr_collector,
                    &reached.page_label,
                    &reached.scene,
                    reached.captured_at,
                    RememberedOcrObservations::default(),
                    run.timing.pace(),
                )?;
            }
            // Workflow #463 K2 (`contracts/linear-steps.md`, "Endings"): an ending page passed, a
            // candidate only where the target page ends the path.
            let ending = plan.is_ending(&reached.page_label);
            // Workflow #384 D2-S3 (model §3.6): the step's operation is confirmed on the frame
            // it arrived on. Workflow #463 K2 fix round 1 (the coordinator's ruling): an operation
            // that arrives on an ending page confirms no adjustment, so the key's earlier record
            // stands; the frame's own readings were handed off above.
            if !ending && !read_list {
                self.confirm_resource_adjustments(runtime, ocr_collector, &operation.id, &reached)?;
            }
            dispatched = dispatched.checked_add(1).ok_or_else(state_invalid)?;
            // Workflow #463 K2: the run finishes Completed on the ending page, every operation
            // dispatched counted; the kernel gives no key of its own, and the host keys the run by
            // the one mapping of that page, as it keys the target page.
            if ending {
                return self.finish_success(
                    runtime,
                    ocr_collector,
                    Some(reached.page_label),
                    (dispatched, &[]),
                    run.timing.pace(),
                );
            }
            let next = match step.run.map(|run| &plan.runs[run]) {
                None => Some(current + 1).filter(|next| *next < plan.steps.len()),
                Some(optional_run) => {
                    if step.optional.is_some() {
                        handled.insert(current);
                    }
                    // An optional page passed: its operation runs next. The skip target passed:
                    // the operations of the run not run are skipped.
                    match optional_run.members.iter().copied().find(|member| {
                        !handled.contains(member)
                            && plan.steps[*member].from.label() == reached.page_label
                    }) {
                        Some(member) => Some(member),
                        None if reached.page_label == optional_run.skip_page => {
                            handled.clear();
                            optional_run.next
                        }
                        None => {
                            return Err(invariant_broken(|outcome| {
                                outcome
                                    .pack_operation_id(operation.id.as_str())
                                    .page_id(reached.page_label.as_str())
                            })
                            .into());
                        }
                    }
                }
            };
            // Workflow #506 S1: the loop's last operation arrived on the loop page. The round is
            // made, and the cursor goes back to the loop's first operation, where the next round's
            // start decides what follows.
            let next = match plan.linear_loop.as_ref() {
                Some(body) if current == body.last => {
                    rounds_made = rounds_made.checked_add(1).ok_or_else(state_invalid)?;
                    Some(body.first)
                }
                _ => next,
            };
            observation = Some(reached);
            match next {
                Some(next) => current = next,
                None => break,
            }
        }
        self.finish_success(
            runtime,
            ocr_collector,
            Some(plan.target.clone()),
            (dispatched, &[]),
            run.timing.pace(),
        )
    }

    /// One operation (§5.3 a–h, §5.5), from the frame on which its own page passed (none for the
    /// application entry) to the frame on which one of its `candidates` passed (Workflow #339:
    /// the next step's page, or a page of a run of optional operations). #385 P-k: `run` takes
    /// the step's pacing and budget clock, for this step and for the run after it. Workflow #463
    /// K1: or, for a select step that declares `on_empty`, to its empty end on its own page.
    /// Workflow #506 S1: or, for the step that opens a round of the loop (`round`'s gate), to the
    /// end of the loop on its own page where the round's condition does not hold on the frame its
    /// first attempt decides on. Workflow #506 S2: a select step of the body of a loop that declares
    /// `reads` decides with the round's readings (`round`'s reads).
    #[allow(clippy::too_many_arguments)]
    fn run_linear_step<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: &mut LinearRun,
        step_index: u32,
        operation: &TaskOperation,
        step: &LinearStep,
        candidates: &LinearCandidates<'_>,
        mut observation: Option<PageObservation>,
        mut round: RoundStep<'_, '_>,
    ) -> Result<LinearStepEnd, ContainedTaskRunError<R::Error>> {
        let deadline = run.timing.deadline();
        // Workflow #386 SR-1 (scheduling model §2.1 item 4): the step's pacing, taken once at
        // its start; its observation window opens on the observation clock. #385 P-k (§5.6 item
        // 2): its factor holds until the next step's answer.
        run.pacing = runtime
            .step_pacing()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        // SCAN-MEASURED: the step's scan margin holds with its factor.
        run.timing = run
            .timing
            .with_pace(paced_step(runtime, run.timing.pace(), run.pacing)?)
            .with_scan_margin(run.pacing.scan_margin_milli);
        let run = *run;
        let pace = run.timing.pace();
        // Workflow #463 K1: a select over a scan observes within its `max_ms`, capped by the
        // task's, in place of the step timeout, as on the page-graph path (Workflow #308 SEL-L4b);
        // every other step within the step timeout.
        let step_window = operation
            .scan_max_ms()
            .map_or(run.step_timeout, Duration::from_millis);
        let step_timing = run
            .timing
            .with_deadline(budget_observation_now(runtime, pace) + step_window);
        // The dispatched logical step, as the page-graph path counts it; a retry adds none.
        runtime.update_run_progress(step_index.saturating_add(1));
        let policy = operation.retry_policy(
            self.program.defaults,
            self.control.timeout_ms.unwrap_or(DEFAULT_TASK_TIMEOUT_MS),
        )?;
        let max_attempts = policy.as_ref().map_or(1, RunOperationPolicy::max_attempts);
        let retry_interval = Duration::from_millis(
            policy
                .as_ref()
                .map_or(1, RunOperationPolicy::retry_interval_ms),
        );
        let timing = operation.effective_timing(&self.control);
        let window_min = match &step.transition {
            Some(LinearTransition::Window { min, .. }) => *min,
            _ => Duration::ZERO,
        };
        let arrival = LinearArrival {
            budget: Duration::from_millis(timing.timeout.milliseconds),
            interval: Duration::from_millis(timing.interval.milliseconds),
            post_input_delay: Duration::from_millis(operation.post_delay_ms.unwrap_or(0))
                .max(window_min),
        };
        let mut attempt = 1;
        // LINEAR-IDENTITY: the business ID a select step's tap chose in this attempt, which its own
        // `expect_identity` reads back after its arrival; a select step has one attempt, so in a
        // loop each round's step holds its own round's choice alone.
        let mut chosen: Option<String> = None;
        loop {
            if budget_now(runtime, pace) >= deadline {
                return Err(self
                    .task_timeout_error(runtime, TaskTimingStage::Dispatch, deadline, None, pace)
                    .into());
            }
            runtime
                .record(ContainedTaskTrace::StepStarted {
                    step_index,
                    operation_label: operation.id.clone(),
                    from_page: step.from.label().to_owned(),
                    phase: None,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            // Workflow #506 S1: the round's condition is judged by the step's first attempt alone;
            // a retry follows an input the round already made. Fix round 1 (ruling 3): admission
            // refuses a `first` that declares a retry (`loop_first_retry`), so there is none.
            let gate = round.gate.filter(|_| attempt == 1);
            match step.effect {
                LinearEffect::Click => {
                    let frame = observation.as_ref().ok_or_else(|| {
                        ContainedTaskError::new(SharedCode::ContainedTaskPageUnknown.code())
                    })?;
                    if let LinearDecided::NotMet(fresh) = self.linear_input(
                        runtime,
                        run,
                        (step_index, attempt),
                        operation,
                        frame,
                        step_timing,
                        None,
                        gate,
                        None,
                    )? {
                        return Self::linear_not_met(
                            runtime,
                            step_index,
                            operation,
                            fresh.map(|fresh| *fresh).or(observation),
                        );
                    }
                }
                // Workflow #463 KP-1: a key step is guarded and sent as a click step is, its key in
                // place of the click's draw. It declares no retry, so this is its one attempt.
                LinearEffect::Key(key) => {
                    let frame = observation.as_ref().ok_or_else(|| {
                        ContainedTaskError::new(SharedCode::ContainedTaskPageUnknown.code())
                    })?;
                    if let LinearDecided::NotMet(fresh) = self.linear_input(
                        runtime,
                        run,
                        (step_index, attempt),
                        operation,
                        frame,
                        step_timing,
                        Some(key),
                        gate,
                        None,
                    )? {
                        return Self::linear_not_met(
                            runtime,
                            step_index,
                            operation,
                            fresh.map(|fresh| *fresh).or(observation),
                        );
                    }
                }
                // Workflow #463 K1: a select step's attempt replaces the guard and the click; its
                // tap goes on as a click's does. A select step declares no retry, so this is its
                // one attempt.
                LinearEffect::Select => {
                    let frame = observation.as_ref().ok_or_else(|| {
                        ContainedTaskError::new(SharedCode::ContainedTaskPageUnknown.code())
                    })?;
                    match self.linear_select_input(
                        runtime,
                        run,
                        step_index,
                        operation,
                        frame,
                        (step_timing, gate, round.reads.as_mut()),
                    )? {
                        LinearSelected::Tapped(identity) => chosen = identity,
                        LinearSelected::Empty(empty) => {
                            // No input was made: the step finishes on its page and the run ends.
                            Self::linear_step_finished(
                                runtime,
                                step_index,
                                operation,
                                &empty.page_label,
                            )?;
                            return Ok(LinearStepEnd::Empty(empty));
                        }
                        // Workflow #506 S1: no input was made; the loop ends on the frame the
                        // step decided on.
                        LinearSelected::NotMet(fresh) => {
                            return Self::linear_not_met(
                                runtime,
                                step_index,
                                operation,
                                fresh.map(|fresh| *fresh).or(observation),
                            );
                        }
                    }
                }
                LinearEffect::Application(action) => {
                    self.linear_application(runtime, run, step_index, operation, action)?;
                }
                // Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"; E5): the step's
                // page passed on the frame it was handed, as a click step's must; then the runtime
                // runs the runner's one process, as an application step's effect goes (§5.3 b–d).
                // It declares no retry, so this is its one attempt.
                LinearEffect::External => {
                    observation.as_ref().ok_or_else(|| {
                        ContainedTaskError::new(SharedCode::ContainedTaskPageUnknown.code())
                    })?;
                    let external = step.external.as_ref().ok_or_else(|| {
                        invariant_broken(|outcome| outcome.pack_operation_id(operation.id.as_str()))
                    })?;
                    self.linear_external(runtime, run, step_index, operation, external)?;
                }
                // Workflow #428 S168-LK (`contracts/linear-steps.md`, "List reading steps"): the
                // list is read from the frame on which the step's page passed, its first viewport,
                // within its scan's `max_ms` (the step's window), as on the page graph: its moves
                // are its only inputs, and it has no arrival, no retry and no closing decision. Its
                // list, or its miss, is recorded at once; a failure of the scan ends the run with
                // its code at the stage `read_list`. The step finishes on its page as recognized on
                // its last viewport, on which the next step decides.
                LinearEffect::ReadList => {
                    let frame = observation.as_ref().ok_or_else(|| {
                        ContainedTaskError::new(SharedCode::ContainedTaskPageUnknown.code())
                    })?;
                    let prepared = operation.prepared_list.as_deref().ok_or_else(|| {
                        invariant_broken(|outcome| outcome.pack_operation_id(operation.id.as_str()))
                    })?;
                    let last = self.read_list_step(
                        runtime,
                        operation,
                        prepared,
                        frame,
                        (step_index, step_timing),
                    )?;
                    Self::linear_step_finished(runtime, step_index, operation, &last.page_label)?;
                    return Ok(LinearStepEnd::Reached(Box::new(last)));
                }
            }
            // Workflow #407 LOAD-4 (§5): the attempt's one allowance for its loading pages, shared
            // by its waits and its retry decision's; the next input takes a new one.
            let mut loading = LoadingAllowance::for_linear_input(
                self,
                operation,
                run.pacing,
                &step.loading_added,
            );
            self.linear_post_input_delay(runtime, run, arrival.post_input_delay)?;
            let miss = match self.linear_after_input(
                runtime,
                run,
                step,
                candidates,
                arrival,
                &mut loading,
            )? {
                Ok(reached) => {
                    // LINEAR-IDENTITY (`contracts/linear-steps.md`, "Select steps"): a select
                    // step's own `expect_identity` reads its destination page once its arrival
                    // passed and before the step finishes; a mismatch ends the run there.
                    // LINEAR-AGAIN: not where the block's page passed, the round not taken.
                    // Workflow #463 SELECT-STAY: its first frame is the arrival's, captured by the
                    // wait above after the post-input wait, so a step that stays on its page never
                    // reads a frame taken before its tap (the name of an earlier choice it showed).
                    let reached = match step.effect {
                        LinearEffect::Select if !candidates.again_arrived(&reached.page_label) => {
                            self.linear_expect_identity(
                                runtime,
                                run,
                                (step_index, operation, step),
                                reached,
                                chosen.take(),
                            )?
                        }
                        _ => reached,
                    };
                    Self::linear_step_finished(
                        runtime,
                        step_index,
                        operation,
                        &reached.page_label,
                    )?;
                    return Ok(LinearStepEnd::Reached(Box::new(reached)));
                }
                Err(miss) => miss,
            };
            let awaited = candidates.awaited(miss.skip_target_seen);
            if let LinearEffect::Application(action) = step.effect {
                // §5.3 h: an application step is never retried and has no retry decision.
                Self::linear_step_finished(runtime, step_index, operation, UNRECOGNIZED_PAGE)?;
                return Err(
                    application_unconfirmed(operation, step, action, miss, &awaited).into(),
                );
            }
            // Workflow #501 S3 (E4): nor is an external step, whose process exited with 0 and whose
            // destination did not come; the step's own code, not the closing decision's.
            if let Some(external) = &step.external {
                Self::linear_step_finished(runtime, step_index, operation, UNRECOGNIZED_PAGE)?;
                return Err(external_unconfirmed(operation, step, external, miss, &awaited).into());
            }
            // LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"; ruling A2): a step of
            // `again`'s block that leaves the block's page declares no retry (admission holds it),
            // and its missed arrival, whatever its kind, is followed by the again decision below in
            // the place of the closing decision: the decision's gate first, then the block's page,
            // which is the step's own page; that page passing ends the round. The closing decision
            // is made only where the again decision saw neither.
            let again = candidates.again_decision();
            // Workflow #339 §3.5: a seen skip target shows the input took effect; another input
            // would not help, as after a seen intermediate page.
            if !again
                && (miss.kind == LinearMissKind::AfterIntermediate
                    || miss.skip_target_seen
                    || attempt >= max_attempts)
            {
                // Workflow #463 U1 (fix round 2, rule 4): the closing decision classifies the end
                // first ([`Self::linear_attempt_failed`]).
                return Err(self
                    .linear_attempt_failed(
                        runtime,
                        (run, &mut loading),
                        (step_index, attempt),
                        (operation, step),
                        candidates,
                        miss,
                    )?
                    .into());
            }
            // The retry decision (§5.5): the gate first, then this step's own page. The gate is
            // the intermediate page, or every candidate (Workflow #339 §3.5).
            // Workflow #428 DIAG-SI: admission gives an application entry no retry.
            let LinearFrom::Page(own_page) = &step.from else {
                return Err(invariant_broken(|outcome| {
                    outcome.pack_operation_id(operation.id.as_str())
                })
                .into());
            };
            // LINEAR-AGAIN: the again decision observes at once, as the closing decision does; it
            // has no declared interval to wait.
            if !again {
                self.linear_retry_delay(runtime, run, retry_interval)?;
            }
            let decision_started = budget_now(runtime, pace);
            // A retry decision follows a missed intermediate page alone where the step declares
            // one (a seen one ends the attempt above); LINEAR-AGAIN: the again decision after a
            // seen one awaits the step's candidates.
            let mut decision_pages = match (&step.transition, miss.kind) {
                (Some(LinearTransition::Page { page, .. }), LinearMissKind::Intermediate) => {
                    vec![page.as_str()]
                }
                _ => candidates.pages.clone(),
            };
            decision_pages.push(own_page.as_str());
            // Workflow #407 LOAD-4 (§5): the decision's waits share the attempt's allowance, and a
            // transition frame is never the gate or the step's own page, so no input follows a
            // loading screen.
            let decided = self.linear_wait(
                runtime,
                &decision_pages,
                run.step_timeout,
                run.capture_interval,
                LinearWaitPurpose::RetryDecision,
                (run, &mut loading),
            )?;
            match decided {
                Ok(frame) if frame.page_label != *own_page => {
                    // The input took effect late: this attempt goes on, without another input.
                    // LINEAR-AGAIN: an again decision's gate may be a candidate after a seen
                    // intermediate page, which is the arrival itself.
                    let continued = match &step.transition {
                        Some(LinearTransition::Page { page, .. }) if frame.page_label == *page => {
                            self.linear_arrival(
                                runtime,
                                (run, &mut loading),
                                candidates,
                                arrival.budget,
                                arrival.interval,
                                LinearMissKind::AfterIntermediate,
                            )?
                        }
                        // Workflow #339: the skip target is watched from this frame on.
                        _ if candidates.settles_on(&frame.page_label) => {
                            let seen = if frame.sampling.is_some() {
                                pace.budget(frame.frame_started)
                            } else {
                                budget_now(runtime, pace)
                            };
                            self.linear_wait_set(
                                runtime,
                                (run, &mut loading),
                                candidates,
                                arrival.budget,
                                arrival.interval,
                                LinearMissKind::Arrival,
                                Some(seen),
                            )?
                        }
                        _ => {
                            Self::linear_step_finished(
                                runtime,
                                step_index,
                                operation,
                                &frame.page_label,
                            )?;
                            return Ok(LinearStepEnd::Reached(Box::new(frame)));
                        }
                    };
                    match continued {
                        Ok(reached) => {
                            Self::linear_step_finished(
                                runtime,
                                step_index,
                                operation,
                                &reached.page_label,
                            )?;
                            return Ok(LinearStepEnd::Reached(Box::new(reached)));
                        }
                        Err(miss) => {
                            // Workflow #463 U1 (fix round 2, rule 4): the continued wait after a
                            // late gate ends with `page_confirmation_failed`; the closing decision
                            // classifies that end first. Workflow #469 K1 fix round 2: the gate
                            // the retry decision passed is another page seen since the input.
                            let closing = self
                                .linear_closing(
                                    runtime,
                                    (run, &mut loading),
                                    step,
                                    candidates,
                                    (miss.kind, miss.loading_limit.is_some()),
                                )?
                                .with_page_seen_since_input(true);
                            Self::linear_step_finished(
                                runtime,
                                step_index,
                                operation,
                                UNRECOGNIZED_PAGE,
                            )?;
                            let awaited = candidates.awaited(miss.skip_target_seen);
                            let intermediate_seen = miss.kind == LinearMissKind::AfterIntermediate;
                            return Err(closing_end(
                                operation,
                                step,
                                (attempt, intermediate_seen),
                                (awaited.as_str(), run.unrecorded_end),
                                closing,
                                (miss.elapsed, miss.limit),
                                miss.loading_limit,
                            )
                            .into());
                        }
                    }
                }
                Ok(frame) => {
                    // This step's own page: the input was swallowed; input again on this frame.
                    Self::linear_step_finished(runtime, step_index, operation, &frame.page_label)?;
                    // LINEAR-AGAIN: for a step of `again`'s block, the block's page: the round
                    // did not take, and the run goes through the block again.
                    if again {
                        return Ok(LinearStepEnd::Again(Box::new(frame)));
                    }
                    attempt += 1;
                    observation = Some(frame);
                }
                Err(loading_limit) => {
                    // Workflow #463 U1 (fix round 2, rules 1 and 2): a retry decision that saw
                    // neither page raises nothing itself. Unless the failed wait missed the
                    // intermediate page (rule 1 (a)) or this decision ended on the attempt's
                    // loading allowance, the closing decision classifies the end first; the
                    // decision's time is read before it, so the end keeps its timing.
                    let closing_pages = self.linear_closing_pages(
                        runtime,
                        run,
                        step,
                        candidates,
                        (miss.kind, loading_limit.is_some()),
                    );
                    let (elapsed, closing) = match closing_pages {
                        Ok(pages) => {
                            let elapsed = budget_elapsed_since(runtime, pace, decision_started);
                            let problem =
                                self.linear_closing_decision(runtime, (run, &mut loading), &pages)?;
                            Self::linear_step_finished(
                                runtime,
                                step_index,
                                operation,
                                UNRECOGNIZED_PAGE,
                            )?;
                            // LINEAR-AGAIN: an again decision after a seen intermediate page saw
                            // another page since the input (Workflow #469 K1 fix round 2); a
                            // retry decision never comes after one.
                            let seen = miss.kind == LinearMissKind::AfterIntermediate;
                            (
                                elapsed,
                                LinearClosing { problem, pages }.with_page_seen_since_input(seen),
                            )
                        }
                        // Workflow #469 K1: with no closing decision, what the program knows of
                        // the screen here is that this decision saw neither page, whichever
                        // condition kept the closing decision from being made; a decision that
                        // ended on the attempt's loading allowance has the loading values, and
                        // the word that names them.
                        Err(_) => {
                            Self::linear_step_finished(
                                runtime,
                                step_index,
                                operation,
                                UNRECOGNIZED_PAGE,
                            )?;
                            let problem = if loading_limit.is_some() {
                                ConfirmationProblem::LoadingLimit
                            } else {
                                ConfirmationProblem::NeitherPage
                            };
                            (
                                budget_elapsed_since(runtime, pace, decision_started),
                                LinearClosing {
                                    problem,
                                    pages: Vec::new(),
                                },
                            )
                        }
                    };
                    return Err(closing_end(
                        operation,
                        step,
                        (attempt, miss.kind == LinearMissKind::AfterIntermediate),
                        (candidates.awaited(false).as_str(), run.unrecorded_end),
                        closing,
                        (elapsed, run.step_timeout),
                        loading_limit,
                    )
                    .into());
                }
            }
        }
    }

    /// LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"; rulings A3 and A4): round `round`
    /// (from 1) of `again`'s block did not take: after `operation`, the block's page passed on
    /// `frame`. Where `round` is `at_most`, every round did, and the run ends with
    /// `contained_task_again_rounds_exhausted`. Otherwise the run writes the round's row of its
    /// diagnostics (`contained_task_again_round_not_taken`, [`again_values`]), waits `settle_ms`
    /// as a retry's interval is waited (none for 0), and then awaits the block's page within the
    /// step timeout by the entry's wait (fix round 1): its own loading allowance, the shared
    /// interrupt pages handled and its loading frames judged as the entry's are. The frame that
    /// page passes on is the one the block's first operation decides on, its guard judged on it;
    /// a wait that ends without it is `contained_task_page_unknown` (detail `page=<P>`, the loading
    /// values when it ended on its allowance).
    fn linear_go_again<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        (again, round): (&LinearAgain, u32),
        (operation, frame): (&TaskOperation, &PageObservation),
    ) -> Result<PageObservation, ContainedTaskRunError<R::Error>> {
        if round >= again.at_most {
            return Err(rounds_exhausted(operation, &frame.page_label, again.at_most).into());
        }
        runtime
            .record_again_round(again_values(
                ExecutionKernelCode::ContainedTaskAgainRoundNotTaken.code(),
                operation,
                &frame.page_label,
                round,
                again.at_most,
            ))
            .map_err(ContainedTaskRunError::Boundary)?;
        if !again.settle.is_zero() {
            self.linear_retry_delay(runtime, run, again.settle)?;
        }
        let mut loading = LoadingAllowance::for_page_wait(self, run.pacing);
        self.linear_wait(
            runtime,
            &[again.page.as_str()],
            run.step_timeout,
            run.capture_interval,
            LinearWaitPurpose::Entry,
            (run, &mut loading),
        )?
        .map_err(|loading_limit| {
            ContainedTaskRunError::Task(
                ContainedTaskError::with_detail(
                    SharedCode::ContainedTaskPageUnknown.code(),
                    format!("page={}", again.page),
                )
                .with_loading_limit(loading_limit),
            )
        })
    }

    /// Workflow #477 LR-1 (`contracts/linear-steps.md`, "Pressing on one page"; the coordinator's
    /// rulings 2 to 4): a press step, whose page after its press is its page before it, pressed
    /// `count` times from the frame on which its page passed (none for a count of 0). Its
    /// `StepStarted` is written once. Each press is a click step's one attempt: its input
    /// ([`Self::linear_input`]: a step gap's fresh frame, the guard and a declared recheck on the
    /// frame the step's page passed on last, the effect intent, the input and the effect
    /// completion), its post-input wait and its arrival over the step's candidates (its own page;
    /// at the path's end the ending pages before it, Workflow #463 K2), whose frame the next press
    /// decides on. The step finishes on the frame its last arrival passed on, or, with a count of
    /// 0, on the one it started on, and that frame is the next step's decision frame. An ending
    /// page that passes ends the step on it, the presses left not made. A press whose page does not
    /// come ends the run as a click step's last attempt ends it ([`Self::linear_attempt_failed`]),
    /// the presses made before it recorded and (fix round 1) its `attempts` the number of presses
    /// made; a press step declares no retry (the declaration gate). With a step gap, a fresh frame
    /// before a press on which the step's page does not pass ends the run with
    /// `contained_task_page_unknown`, as for a click step. Nothing reads the count the screen shows:
    /// the presses are never more than the count resolved, and they add to the number the screen
    /// shows when the step begins, which an earlier step of the plan opens (fix round 1). Workflow
    /// #506 S1: a press step that opens a round of the loop (`round`) judges the round's condition
    /// before its first press, on the frame that press decides on; where it does not hold no press
    /// is made, the step finishes on its page and the loop ends there. The step's action seed is
    /// asked for once, by its first press's first draw, which a draw made again takes; each later
    /// press draws from it with its own number mixed in ([`PressDraw`]).
    fn run_linear_presses<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: &mut LinearRun,
        (step_index, count): (u32, u32),
        (operation, step): (&TaskOperation, &LinearStep),
        candidates: &LinearCandidates<'_>,
        (observation, round): (Option<PageObservation>, Option<RoundGate<'_>>),
    ) -> Result<LinearStepEnd, ContainedTaskRunError<R::Error>> {
        let deadline = run.timing.deadline();
        // The step's pacing and budget clock, taken once at its start, as a click step's are.
        run.pacing = runtime
            .step_pacing()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        run.timing = run
            .timing
            .with_pace(paced_step(runtime, run.timing.pace(), run.pacing)?)
            .with_scan_margin(run.pacing.scan_margin_milli);
        let run = *run;
        let pace = run.timing.pace();
        runtime.update_run_progress(step_index.saturating_add(1));
        if budget_now(runtime, pace) >= deadline {
            return Err(self
                .task_timeout_error(runtime, TaskTimingStage::Dispatch, deadline, None, pace)
                .into());
        }
        runtime
            .record(ContainedTaskTrace::StepStarted {
                step_index,
                operation_label: operation.id.clone(),
                from_page: step.from.label().to_owned(),
                phase: None,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        let mut frame = observation
            .ok_or_else(|| ContainedTaskError::new(SharedCode::ContainedTaskPageUnknown.code()))?;
        let timing = operation.effective_timing(&self.control);
        let window_min = match &step.transition {
            Some(LinearTransition::Window { min, .. }) => *min,
            _ => Duration::ZERO,
        };
        let arrival = LinearArrival {
            budget: Duration::from_millis(timing.timeout.milliseconds),
            interval: Duration::from_millis(timing.interval.milliseconds),
            post_input_delay: Duration::from_millis(operation.post_delay_ms.unwrap_or(0))
                .max(window_min),
        };
        // One seed per step: the first press asks for it, each later one draws from it.
        let mut draw = PressDraw::default();
        for press in 1..=count {
            // The guard's deadline is fixed at each press, as at a click step's start.
            let step_timing = run
                .timing
                .with_deadline(budget_observation_now(runtime, pace) + run.step_timeout);
            draw.press = press;
            if let LinearDecided::NotMet(fresh) = self.linear_input(
                runtime,
                run,
                (step_index, 1),
                operation,
                &frame,
                step_timing,
                None,
                round.filter(|_| press == 1),
                Some(&mut draw),
            )? {
                return Self::linear_not_met(
                    runtime,
                    step_index,
                    operation,
                    Some(fresh.map_or(frame, |fresh| *fresh)),
                );
            }
            // Workflow #407 LOAD-4: each press's own allowance for its loading pages.
            let mut loading = LoadingAllowance::for_linear_input(
                self,
                operation,
                run.pacing,
                &step.loading_added,
            );
            self.linear_post_input_delay(runtime, run, arrival.post_input_delay)?;
            match self.linear_after_input(runtime, run, step, candidates, arrival, &mut loading)? {
                Ok(reached) if reached.page_label == step.to => frame = reached,
                // Workflow #463 K2: at the path's end an ending page passed; the step ends on it.
                Ok(reached) => {
                    Self::linear_step_finished(
                        runtime,
                        step_index,
                        operation,
                        &reached.page_label,
                    )?;
                    return Ok(LinearStepEnd::Reached(Box::new(reached)));
                }
                // Fix round 1: the failure's `attempts` is the press whose page did not come, the
                // number of presses made.
                Err(miss) => {
                    return Err(self
                        .linear_attempt_failed(
                            runtime,
                            (run, &mut loading),
                            (step_index, press),
                            (operation, step),
                            candidates,
                            miss,
                        )?
                        .into());
                }
            }
        }
        Self::linear_step_finished(runtime, step_index, operation, &frame.page_label)?;
        Ok(LinearStepEnd::Reached(Box::new(frame)))
    }

    /// The end of an attempt whose wait missed with no retry decision after it: the last attempt,
    /// or one that saw its intermediate page or a run's skip target (Workflow #339 §3.5: the input
    /// took effect, and another input would not help). Workflow #463 U1 (fix round 2, rule 4):
    /// where the end is `page_confirmation_failed` (the arrival, or the next page after a seen
    /// intermediate page or skip target), the closing decision classifies it first; a missed
    /// intermediate page makes none, so its own end never meets a screen the package never
    /// recorded. Workflow #469 K1 fix round 2: a seen intermediate page or skip target is another
    /// page seen since the input. The step then finishes on no page, and the failure is returned
    /// for the run to end with. Workflow #477 LR-1: a press of a press step whose page does not
    /// come ends here, as a click step's last attempt does.
    fn linear_attempt_failed<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        (run, loading): (LinearRun, &mut LoadingAllowance),
        (step_index, attempt): (u32, u32),
        (operation, step): (&TaskOperation, &LinearStep),
        candidates: &LinearCandidates<'_>,
        miss: LinearMiss,
    ) -> Result<ContainedTaskError, ContainedTaskRunError<R::Error>> {
        let awaited = candidates.awaited(miss.skip_target_seen);
        let closing = self
            .linear_closing(
                runtime,
                (run, loading),
                step,
                candidates,
                (miss.kind, miss.loading_limit.is_some()),
            )?
            .with_page_seen_since_input(
                miss.kind == LinearMissKind::AfterIntermediate || miss.skip_target_seen,
            );
        Self::linear_step_finished(runtime, step_index, operation, UNRECOGNIZED_PAGE)?;
        Ok(match (miss.kind, &step.transition, miss.loading_limit) {
            // Workflow #407 LOAD-4 (§5): a wait that ended on the attempt's loading allowance, the
            // intermediate page's included, is the confirmation's failure with the loading values.
            (LinearMissKind::Intermediate, Some(LinearTransition::Page { page, .. }), None) => {
                ContainedTaskError::with_detail(
                    INTERMEDIATE_UNOBSERVED,
                    format!(
                        "operation={} attempts={attempt} intermediate_page={page}",
                        operation.id
                    ),
                )
                .with_timing(postcondition_timing(miss.elapsed, miss.limit))
            }
            (kind, _, loading_limit) => closing_end(
                operation,
                step,
                (attempt, kind == LinearMissKind::AfterIntermediate),
                (awaited.as_str(), run.unrecorded_end),
                closing,
                (miss.elapsed, miss.limit),
                loading_limit,
            ),
        })
    }

    /// Workflow #463 U1, fix round 2 (`contracts/linear-steps.md`, "A screen the package never
    /// recorded"): the closing decision of a step whose failed wait of kind `kind` (ended on the
    /// attempt's loading allowance when `loading_ended`) ends the run with
    /// `page_confirmation_failed` ([`Self::linear_closing_pages`],
    /// [`Self::linear_closing_decision`]). Workflow #469 K1: its verdict on its pages, or the word
    /// of the condition that kept it from being made ([`closing_end`] makes the end of either).
    fn linear_closing<'p, R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        (run, loading): (LinearRun, &mut LoadingAllowance),
        step: &'p LinearStep,
        candidates: &LinearCandidates<'p>,
        miss: (LinearMissKind, bool),
    ) -> Result<LinearClosing<'p>, ContainedTaskRunError<R::Error>> {
        match self.linear_closing_pages(runtime, run, step, candidates, miss) {
            Ok(pages) => {
                let problem = self.linear_closing_decision(runtime, (run, loading), &pages)?;
                Ok(LinearClosing { problem, pages })
            }
            Err(problem) => Ok(LinearClosing {
                problem,
                pages: Vec::new(),
            }),
        }
    }

    /// Workflow #463 U1, fix round 2: the pages of the closing decision after a failed wait of
    /// kind `kind` (ended on the attempt's loading allowance when `loading_ended`): every page
    /// the wait awaited, then the step's own page. Not made, and the end stands as it is: a run
    /// that is not a task's own run (a layer's, a recovery entry's, or one the host starts
    /// itself, rule 5); a run inside a restart segment (R25-1); a wait that missed the
    /// intermediate page (rule 1 (a): the page may have flashed past onto one the package knows);
    /// a wait that ended on its loading allowance; an application entry; a package with sample
    /// consensus, whose observation gives no result of a frame by itself (rule 1 (b)); and a run
    /// whose time left, before its host deadline or the end of its admitted runtime budget
    /// ([`ContainedTaskRuntime::run_time_left`]), is shorter than twice the decision's bound, the
    /// step timeout (rule 6; fix round 3: the decision lasts its bound, and the capture and
    /// recognition of its last frame, the evaluation of the package's other pages and the work
    /// before the run's settlement come after it). Workflow #469 K1: where it is not made, the
    /// word of the first of these conditions that holds, the loading allowance's first (the
    /// outcome then carries its loading values, which codes mode drops): `loading_limit`,
    /// `unjudged_layer_run`, `unjudged_restart_segment`, `neither_page` (only the retry decision
    /// after a missed intermediate page ends with `page_confirmation_failed` there, and it names
    /// that word itself), `unjudged_consensus`, `unjudged_application_entry` and
    /// `unjudged_time_short`. The conditions and their effect are U1's.
    fn linear_closing_pages<'p, R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        step: &'p LinearStep,
        candidates: &LinearCandidates<'p>,
        (kind, loading_ended): (LinearMissKind, bool),
    ) -> Result<Vec<&'p str>, ConfirmationProblem> {
        if loading_ended {
            return Err(ConfirmationProblem::LoadingLimit);
        }
        if !run.own_task_run {
            return Err(ConfirmationProblem::UnjudgedLayerRun);
        }
        if run.restart_segment {
            return Err(ConfirmationProblem::UnjudgedRestartSegment);
        }
        if kind == LinearMissKind::Intermediate {
            return Err(ConfirmationProblem::NeitherPage);
        }
        if !self.evaluator.pack().target_consensus.is_empty() {
            return Err(ConfirmationProblem::UnjudgedConsensus);
        }
        let LinearFrom::Page(own_page) = &step.from else {
            return Err(ConfirmationProblem::UnjudgedApplicationEntry);
        };
        let bound = run.timing.pace().wall_span(run.step_timeout);
        if runtime
            .run_time_left()
            .is_some_and(|left| left < bound.saturating_mul(2))
        {
            return Err(ConfirmationProblem::UnjudgedTimeShort);
        }
        let mut pages = candidates.pages.clone();
        // Workflow #477 LR-1: a press step's own page is its candidate already, awaited once, and so
        // (Workflow #463 SELECT-STAY) is a select step's that stays on it: that page passing in the
        // decision reads `input_not_taken`, though such a tap may have chosen. Every other step's
        // own page is none of its candidates (admission keeps them apart).
        if !pages.contains(&own_page.as_str()) {
            pages.push(own_page.as_str());
        }
        Ok(pages)
    }

    /// Workflow #463 U1, fix round 2 (rules 1 to 3): the closing decision on `pages`. It observes
    /// for the step timeout at the capture interval from a first frame taken at once, as a retry
    /// decision observes, and only classifies: it never inputs, never goes on with the attempt
    /// and never hands a frame to the shared interrupt pages. `unrecorded_screen` for a screen
    /// the package never recorded, which needs all of these: on every frame up to the bound's end
    /// none of `pages` passed and no shared interrupt page is shown (recognised, never handled);
    /// no frame is a transition frame (LOAD-4, under `on`); the decision's first and last frames,
    /// and its last two captures, are unchanged by the Runtime's one frame-change measure
    /// (`StillScreen::WHOLE_FRAME`); and on its last frame, the one the run pins, no other page of
    /// the package passes. Every other end is another verdict (Workflow #469 K1: its word, which
    /// leaves the failed wait's end standing), and so is every error raised by its own capture,
    /// recognition or evaluation, whatever its kind (fix round 3: the task's deadline, a capture
    /// or a recognition that failed as a task error or as an operation error of the runtime, a
    /// failed check of the shared interrupt pages), `check_failed`: the failed wait's end
    /// stands. The one exception is a failure of the runtime's own bookkeeping, a record it could
    /// not write ([`ContainedTaskRuntime::is_bookkeeping_failure`]), which ends the run as it ends
    /// any run. Workflow #463 INT-1, fix round 1: and a frame on which the runtime's shared
    /// interrupt pages answer with the end of the run ([`SharedInterruptShown::Ended`]: the one
    /// page shown ends the run by its recognition alone, an `end_run` entry that names no
    /// handler) ends the decision and the run with that end, carried out as it is, as an offer of
    /// the frame in a wait ends them; it is no verdict and no error of the decision, so it is never
    /// `check_failed`, and every error of that check stays `check_failed` as before.
    fn linear_closing_decision<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        (run, loading): (LinearRun, &mut LoadingAllowance),
        pages: &[&str],
    ) -> Result<ConfirmationProblem, ContainedTaskRunError<R::Error>> {
        match self.linear_closing_observation(runtime, (run, loading), pages) {
            Ok(ClosingObserved::Verdict(problem)) => Ok(problem),
            Ok(ClosingObserved::RunEnded(ended)) => Err(ended),
            Err(ContainedTaskRunError::Boundary(error)) if R::is_bookkeeping_failure(&error) => {
                Err(ContainedTaskRunError::Boundary(error))
            }
            Err(_) => Ok(ConfirmationProblem::CheckFailed),
        }
    }

    /// The observation of [`Self::linear_closing_decision`]. Workflow #469 K1: each end is the
    /// verdict it already was, now named: `deadline_reached` where the task's deadline cuts it,
    /// `input_not_taken` where the step's own page (the last of `pages`) passes (fix round 2: the
    /// step's end makes it `returned_to_own_page` where another page was seen since the input,
    /// `LinearClosing::with_page_seen_since_input`) and `awaited_page_late` where an awaited page
    /// does, `transition_shown` on a transition frame,
    /// `interrupt_shown` on a shared interrupt page, `screen_moving` at its bound when its frames
    /// changed, the word of [`Self::another_page_on`] at its bound when another page of the
    /// package is on the last frame, and `unrecorded_screen` otherwise. Workflow #463 INT-1, fix
    /// round 1: on a frame whose one shared interrupt page ends the run by its recognition alone,
    /// that end ([`ClosingObserved::RunEnded`]).
    fn linear_closing_observation<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        (run, loading): (LinearRun, &mut LoadingAllowance),
        pages: &[&str],
    ) -> Result<ClosingObserved<R::Error>, ContainedTaskRunError<R::Error>> {
        let deadline = run.timing.deadline();
        let pace = run.timing.pace();
        let game = self.control.game.as_str();
        let bound = run.step_timeout;
        // PERF-B1 (R3): the pause before the decision's next frame, as a retry decision's.
        let mut backoff = CaptureBackoff::new(run.capture_interval, run.pacing);
        let started = budget_now(runtime, pace);
        // Workflow #407 LOAD-4: the budget instant of the decision's latest frame, its start
        // before the first.
        let mut last_frame_at = started;
        // The frame-change digests of the decision's first and latest frames.
        let mut first: Option<ColorDigest> = None;
        let mut previous: Option<ColorDigest> = None;
        loop {
            if budget_now(runtime, pace) >= deadline {
                return Ok(ClosingObserved::Verdict(
                    ConfirmationProblem::DeadlineReached,
                ));
            }
            let observation =
                self.linear_observe_scene(runtime, pages, run.timing, Some(&mut *loading))?;
            if budget_now(runtime, pace) >= deadline {
                return Ok(ClosingObserved::Verdict(
                    ConfirmationProblem::DeadlineReached,
                ));
            }
            let frame_at = budget_now(runtime, pace);
            let previous_frame_at = std::mem::replace(&mut last_frame_at, frame_at);
            let judged = self.judge_frame(
                runtime,
                None,
                observation.as_ref().ok(),
                loading,
                run.timing,
            )?;
            let page = observation
                .as_ref()
                .ok()
                .map(|observation| observation.page_label.clone());
            // Workflow #407 LOAD-4: the frame counts for the attempt's loading records as a
            // retry decision's frame does; nothing here waits on it.
            loading.frame(
                runtime,
                game,
                LoadingFrame {
                    transition: judged.transition,
                    page: page.as_deref(),
                    now: frame_at,
                    previous: previous_frame_at,
                },
            )?;
            // Rule 1 (b): one of `pages` passed on this frame by itself (the step's own page, the
            // last of them: the input did not take; an awaited page: it came after the wait);
            // LOAD-4: a transition frame. Neither is a screen the package never recorded.
            let scene = match observation {
                Ok(passed) => {
                    return Ok(ClosingObserved::Verdict(
                        if pages.last().is_some_and(|own| *own == passed.page_label) {
                            ConfirmationProblem::InputNotTaken
                        } else {
                            ConfirmationProblem::AwaitedPageLate
                        },
                    ));
                }
                Err(_) if judged.row == FrameRow::Transition => {
                    return Ok(ClosingObserved::Verdict(
                        ConfirmationProblem::TransitionShown,
                    ));
                }
                Err(scene) => scene,
            };
            // Rule 3: a shared interrupt page on the frame, recognised and not handled. Workflow
            // #463 INT-1, fix round 1: one whose recognition alone ends the run ends it here.
            match self.shown_shared_interrupt(runtime, &scene)? {
                SharedInterruptShown::NotShown => {}
                SharedInterruptShown::Shown => {
                    return Ok(ClosingObserved::Verdict(
                        ConfirmationProblem::InterruptShown,
                    ));
                }
                SharedInterruptShown::Ended(ended) => return Ok(ClosingObserved::RunEnded(ended)),
            }
            // PERF-B1 (R3).
            backoff.frame(&scene)?;
            let digest = StillScreen::WHOLE_FRAME.digest(&scene)?;
            let last_two_still = match &previous {
                Some(previous) => !StillScreen::WHOLE_FRAME.moved(previous, &digest)?,
                None => false,
            };
            let now = budget_now(runtime, pace);
            if now.saturating_duration_since(started) >= bound {
                // Rules 1 (c) and 2: the decision's last two captures, and its first and its last
                // frame, are alike; rule 1 (d): no other page of the package is on the last frame.
                let first_still = match &first {
                    Some(first) => !StillScreen::WHOLE_FRAME.moved(first, &digest)?,
                    None => false,
                };
                if !first_still || !last_two_still {
                    return Ok(ClosingObserved::Verdict(ConfirmationProblem::ScreenMoving));
                }
                return Ok(ClosingObserved::Verdict(
                    self.another_page_on(pages, &scene)
                        .unwrap_or(ConfirmationProblem::UnrecordedScreen),
                ));
            }
            if first.is_none() {
                first = Some(digest.clone());
            }
            previous = Some(digest);
            let boundary = LinearWaitPurpose::RetryDecision.boundary();
            let identity = runtime.task_boundary_identity(boundary);
            let wait_started = runtime.monotonic_now();
            let now = pace.budget(wait_started);
            pace_pause(
                runtime,
                pace,
                backoff
                    .interval()
                    .min(bound.saturating_sub(now.saturating_duration_since(started)))
                    .min(deadline.saturating_duration_since(now)),
            );
            let wait_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: run.timing,
                started: wait_started,
                ended: wait_ended,
                succeeded: true,
            });
        }
    }

    /// Workflow #463 U1, fix round 2 (rule 1 (d)): whether a page the package declares that
    /// `pages` leaves out (another step's page, an intermediate page, a skip target, a loading
    /// page) passes on `scene`, the frame the run would pin, in one scene evaluation that
    /// captures and records nothing. An error of that evaluation counts as such a page.
    /// Workflow #469 K1: which of them, as the word of that end: `loading_page_shown` when a
    /// declared loading page is among the pages that passed (a loading page shown over a page),
    /// `other_page_shown` for any other page, and `check_failed` for an error of the evaluation;
    /// `None` when no such page passes. Workflow #522 S4b: a page that could match but depends on
    /// a target the scene's placed copy leaves unread is such an error; one that does not depend
    /// on it is judged without it ([`Self::matching_pages_on_scene`]).
    pub(super) fn another_page_on(
        &self,
        pages: &[&str],
        scene: &Scene,
    ) -> Option<ConfirmationProblem> {
        let others = self
            .detector
            .page_ids()
            .chain(self.detector.loading_page_ids())
            .filter(|page| !pages.contains(page))
            .collect::<Vec<_>>();
        if others.is_empty() {
            return None;
        }
        match self.matching_pages_on_scene(scene, &others) {
            Ok(matched) if matched.is_empty() => None,
            Ok(matched) => Some(
                if matched.iter().any(|page| {
                    self.detector
                        .loading_page_ids()
                        .any(|loading| loading == page.as_str())
                }) {
                    ConfirmationProblem::LoadingPageShown
                } else {
                    ConfirmationProblem::OtherPageShown
                },
            ),
            Err(_) => Some(ConfirmationProblem::CheckFailed),
        }
    }

    /// The guard on the frame that passed this step, then the effect intent and the input
    /// bound to that frame's input context, in the order of the page-graph path; with a declared
    /// input recheck (Workflow #411 B12), to the input context of the recheck's last frame. ACT-2:
    /// the first attempt waits the step's gap and takes a fresh frame of the step's page first.
    /// Workflow #463 KP-1: with `key`, a key step's input is that key's action, drawn from no box
    /// and carrying no sampling, in place of the click's draw; every other part is the click's.
    /// Workflow #506 S1: with `round`, the step opens a round of the loop, and the loop's
    /// `continue`, where it declares one, is judged on each frame the guard is about to judge,
    /// before it: where it does not hold, nothing is sent and the frame decided on is returned.
    /// With `press`, the input is a press of a press step, drawn as its press's number says
    /// ([`PressDraw`]); every other click draws from the step's seed. Either asks the runtime for
    /// the seed at most once in the step's start ([`StepDraw`]): a draw made again after the
    /// sampling deadline check below takes the first one.
    #[allow(clippy::too_many_arguments)]
    fn linear_input<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        (step_index, attempt): (u32, u32),
        operation: &TaskOperation,
        observation: &PageObservation,
        step_timing: ContainedTaskTimingContext,
        key: Option<StepKey>,
        round: Option<RoundGate<'_>>,
        mut press: Option<&mut PressDraw>,
    ) -> Result<LinearDecided, ContainedTaskRunError<R::Error>> {
        let deadline = run.timing.deadline();
        // Workflow #386 SR-1 (scheduling model §2.1 items 1-3): the guard's observation whose
        // sampling timed out is made again in a new window (a fresh frame of the step's page)
        // and guarded again, never repeating an input; the one sampling deadline check before
        // the input precedes the effect intent.
        let mut retries =
            SampleRetries::new(run.pacing, ExecutionKernelLocation::ObservationBeforeInput);
        let mut step_timing = step_timing;
        let mut again: Option<PageObservation> = None;
        // One seed per step start: a click's first draw asks for it, a draw made again takes it.
        let mut step_draw = StepDraw::default();
        if attempt == 1 {
            let gap = runtime
                .step_action_gap()
                .map_err(ContainedTaskRunError::operation::<R>)?;
            if !gap.is_zero() {
                self.wait_pre_input(runtime, gap, run.timing.pace(), deadline)?;
                let (frame, timing) = self.linear_observe_before_input(
                    runtime,
                    run,
                    &observation.page_label,
                    &mut retries,
                )?;
                again = Some(frame);
                step_timing = timing;
            }
        }
        let (guard, action, sampling, input_context) = loop {
            let frame = again.as_ref().unwrap_or(observation);
            let page = frame.page_label.clone();
            // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): the round's
            // condition and the guard judge one frame.
            if let Some(gate) = round
                && let Some(condition) = gate.condition
                && !self.round_condition_holds(runtime, operation, (gate, condition), frame)?
            {
                return Ok(LinearDecided::NotMet(again.map(Box::new)));
            }
            let guarded = operation.guard_outcome(
                &self.control,
                frame,
                &self.evaluator,
                runtime,
                Some(step_timing),
            );
            let (guard, target) = match guarded {
                Ok(guarded) => guarded,
                Err(failure) => {
                    retries.retry(runtime, failure, run.step_timeout)?;
                    let (frame, timing) =
                        self.linear_observe_before_input(runtime, run, &page, &mut retries)?;
                    again = Some(frame);
                    step_timing = timing;
                    continue;
                }
            };
            // Workflow #411 B12 (Q9): a click that declares a recheck is checked again on fresh
            // frames of the step's page, as on the page-graph path; its input is drawn from and
            // bound to the last of them. A refusal ends the run as a guard refusal does, with no
            // input and no retry.
            let (guard, target, rechecked) = match operation.input_recheck {
                None => (guard, target, None),
                Some(recheck) => match self.recheck_before_input(
                    runtime,
                    operation,
                    recheck,
                    frame,
                    true,
                    (run.timing, run.step_timeout),
                    &mut retries,
                )? {
                    InputRecheck::Held(held) => {
                        let RecheckedInput {
                            observation: fresh,
                            timing,
                            guard,
                            target,
                        } = *held;
                        step_timing = timing;
                        (guard, target, Some(fresh))
                    }
                    InputRecheck::Refused { error, .. } => return Err(error.into()),
                },
            };
            let frame = rechecked.as_ref().unwrap_or(frame);
            let (action, sampling) = match key {
                // Workflow #463 KP-1: the key's action; no point is drawn.
                Some(key) => (key.action(), None),
                None => {
                    // Workflow #406 T12: the step's seed and the touch keys in effect, asked for
                    // once in the step's start; a press step's later press draws from that seed
                    // with its number mixed in.
                    let draw = match press.as_deref_mut() {
                        None => step_draw.draw(runtime, step_index, &operation.id)?,
                        Some(press) => press.draw(runtime, step_index, &operation.id)?,
                    };
                    let click = operation.click.as_ref().ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?;
                    // Workflow #392 DA-2b-B: a target found on a translated frame goes back to
                    // its base box first; the host maps the input. Workflow #522 S4c: in its
                    // declared anchor's zones when it names one. Workflow #522 S4d: a click's own
                    // boxes with its own anchor, a refusal of one naming the operation.
                    click
                        .draw_input_anchored::<R::Error>(
                            &self.control.resolution,
                            Some(&frame.display_map),
                            target.as_ref(),
                            super::target_display_anchor(&self.evaluator, target.as_ref()),
                            draw,
                            &mut runtime_touch_choice(runtime),
                        )
                        .map_err(|error| super::own_anchor_refusal(error, click, &operation.id))?
                }
            };
            if frame.sampling.is_some()
                && budget_observation_now(runtime, step_timing.pace()) >= step_timing.deadline()
            {
                let timeout = ContainedTaskError::new(
                    ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                );
                retries.retry(
                    runtime,
                    ContainedTaskRunError::<R::Error>::Task(timeout),
                    run.step_timeout,
                )?;
                let (frame, timing) =
                    self.linear_observe_before_input(runtime, run, &page, &mut retries)?;
                again = Some(frame);
                step_timing = timing;
                continue;
            }
            break (guard, action, sampling, frame.input_context.clone());
        };
        self.linear_send_input(
            runtime,
            run,
            step_index,
            operation,
            LinearInput {
                action,
                sampling,
                guard,
                input_context,
            },
        )?;
        Ok(LinearDecided::Sent)
    }

    /// Workflow #463 K1 (`contracts/linear-steps.md`, "Select steps"): a select step's attempt on
    /// the frame on which its page passed, the page graph's own
    /// ([`PreparedContainedTask::select_attempt`]): the step's layout is projected and decided by
    /// its policy, the choice is confirmed on a fresh frame, and one tap is drawn inside the chosen
    /// candidate's click box, bound to that frame's input context; the tap is then sent as a
    /// click's is ([`Self::linear_send_input`]). ACT-2: the step's gap and a fresh frame of its
    /// page come first. An observation whose sampling timed out is made again on a fresh frame of
    /// the step's page, never after an input; every other failure, and every failure of a select
    /// over a scan, whose moves may precede it, ends the run with its own code before any tap. An
    /// empty decision of a step that declares `on_empty` taps nothing and is returned. Workflow
    /// #506 S1: with `round`, the step opens a round of the loop: the loop's `continue`, where it
    /// declares one, is judged on each frame the attempt is about to decide on, before it, and the
    /// step's own empty decision with nothing unknown is the loop's exit; either taps nothing and
    /// returns the frame decided on. Workflow #482 LOOP-EMPTY: a step that opens a round and
    /// declares `on_empty` returns its empty decision as any step that declares it does, the run's
    /// end with its key. Workflow #506 S2: with `reads`, the step is a select of the
    /// body of a loop that declares `reads`: each attempt decides with the round's readings, which
    /// the step that opens the round first judges on the frame the attempt decides on.
    fn linear_select_input<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        step_index: u32,
        operation: &TaskOperation,
        observation: &PageObservation,
        (step_timing, round, mut reads): (
            ContainedTaskTimingContext,
            Option<RoundGate<'_>>,
            Option<&mut RoundReads<'_, '_>>,
        ),
    ) -> Result<LinearSelected, ContainedTaskRunError<R::Error>> {
        let pace = run.timing.pace();
        // As on the page-graph path: a select over a scan observes within its `max_ms` (capped by
        // the task's), and its sampling deadline is checked by the scan itself.
        let window = operation
            .scan_max_ms()
            .map_or(run.step_timeout, Duration::from_millis);
        let sampled = operation.scan_max_ms().is_none()
            && selection::sampling_budget_ms(operation, &self.evaluator, &self.detector)?.is_some();
        let mut retries =
            SampleRetries::new(run.pacing, ExecutionKernelLocation::ObservationBeforeInput);
        let mut step_timing = step_timing;
        let mut again: Option<PageObservation> = None;
        // One seed per step start: the tap's first draw asks for it, a draw made again takes it.
        let mut step_draw = StepDraw::default();
        let gap = runtime
            .step_action_gap()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        if !gap.is_zero() {
            self.wait_pre_input(runtime, gap, pace, run.timing.deadline())?;
            let (frame, _) = self.linear_observe_before_input(
                runtime,
                run,
                &observation.page_label,
                &mut retries,
            )?;
            step_timing = run
                .timing
                .with_deadline(budget_observation_now(runtime, pace) + window);
            again = Some(frame);
        }
        let (input, identity) = loop {
            let frame = again.as_ref().unwrap_or(observation);
            let page = frame.page_label.clone();
            // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): the round's
            // `continue` first, on the frame the attempt decides on.
            if let Some(gate) = round
                && let Some(condition) = gate.condition
                && !self.round_condition_holds(runtime, operation, (gate, condition), frame)?
            {
                return Ok(LinearSelected::NotMet(again.map(Box::new)));
            }
            // Workflow #506 S2 (`contracts/linear-steps.md`, "What a round reads"): the round's
            // readings, judged first by the step that opens the round on this frame, the one its
            // layout is projected on; admission rules out a body select before them. Fix round 1
            // (ruling 2): each judgement is the round's row of the run's diagnostics, written
            // before the decision.
            let readings = match reads.as_deref_mut() {
                None => None,
                Some(reads) => Some(
                    reads
                        .for_select(runtime, self, (operation, round), frame)?
                        .ok_or_else(|| {
                            invariant_broken(|outcome| {
                                outcome.pack_operation_id(operation.id.as_str())
                            })
                        })?,
                ),
            };
            let selected = match self.select_attempt(
                runtime,
                operation,
                frame,
                (step_index, step_timing),
                (&retries, run.step_timeout),
                readings,
            ) {
                Ok(selection::SelectAttempt::Selected(selected)) => *selected,
                // Workflow #506 S1: the empty decision of the step that opens a round is the
                // loop's exit, on the attempt's last frame. Workflow #482 LOOP-EMPTY: unless the
                // step declares `on_empty`, whose key then ends the run on the loop page, below,
                // in whichever round it decides so.
                Ok(selection::SelectAttempt::Empty { last_frame, .. })
                    if round.is_some() && operation.on_empty_key().is_none() =>
                {
                    return Ok(LinearSelected::NotMet(
                        last_frame.or_else(|| again.map(Box::new)),
                    ));
                }
                Ok(selection::SelectAttempt::Empty {
                    outcome_key,
                    page_label,
                    ..
                }) => {
                    return Ok(LinearSelected::Empty(LinearEmptyEnd {
                        page_label,
                        outcome_key,
                    }));
                }
                // A scan's failure may follow its own moves: it is never observed again.
                Err(failure) if operation.scan_max_ms().is_some() => return Err(failure),
                Err(failure) => {
                    retries.retry(runtime, failure, run.step_timeout)?;
                    let (frame, timing) =
                        self.linear_observe_before_input(runtime, run, &page, &mut retries)?;
                    again = Some(frame);
                    step_timing = timing;
                    continue;
                }
            };
            // Workflow #308 SEL-L4b: a scan drew the step's seed for its moves; its tap reuses
            // it. Workflow #406 T12: with the touch keys in effect. Every other tap draws the
            // step start's one draw.
            let draw = match selected.draw {
                Some(draw) => draw,
                None => step_draw.draw(runtime, step_index, &operation.id)?,
            };
            let (action, sampling) = selected.draw_input::<R::Error>(
                &self.control.resolution,
                draw,
                &mut runtime_touch_choice(runtime),
            )?;
            if sampled
                && budget_observation_now(runtime, step_timing.pace()) >= step_timing.deadline()
            {
                let timeout = ContainedTaskError::new(
                    ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                );
                retries.retry(
                    runtime,
                    ContainedTaskRunError::<R::Error>::Task(timeout),
                    run.step_timeout,
                )?;
                let (frame, timing) =
                    self.linear_observe_before_input(runtime, run, &page, &mut retries)?;
                again = Some(frame);
                step_timing = timing;
                continue;
            }
            // LINEAR-IDENTITY: the chosen candidate's business ID goes out with the tap, for the
            // step's own `expect_identity` after its arrival.
            break (
                LinearInput {
                    action,
                    sampling,
                    guard: selected.guard,
                    input_context: selected.frame.input_context,
                },
                selected.identity,
            );
        };
        self.linear_send_input(runtime, run, step_index, operation, input)?;
        Ok(LinearSelected::Tapped(identity))
    }

    /// A step's one input once its decision held: the step's pre-input wait, the effect intent,
    /// the input bound to `input`'s frame context and the effect completion, in the order of the
    /// page-graph path.
    fn linear_send_input<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        step_index: u32,
        operation: &TaskOperation,
        input: LinearInput,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let deadline = run.timing.deadline();
        let LinearInput {
            action,
            sampling,
            guard,
            input_context,
        } = input;
        // #385 P-k (performance model v1.4.2 §5.2): the step's pre-input wait, after the action
        // and its sampling check, before the effect intent; nothing is recognized again after it.
        self.wait_pre_input(
            runtime,
            run.pacing.pre_input_wait,
            run.timing.pace(),
            deadline,
        )?;
        runtime
            .record(ContainedTaskTrace::EffectIntent {
                step_index,
                operation_label: operation.id.clone(),
                action: action.clone(),
                sampling,
                guard,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        if budget_now(runtime, run.timing.pace()) >= deadline {
            return Err(self
                .task_timeout_error(
                    runtime,
                    TaskTimingStage::BeforeInput,
                    deadline,
                    None,
                    run.timing.pace(),
                )
                .into());
        }
        // STORE-FG-1 (design §2.7): a declared store step's tap goes to the store; every other
        // input as before.
        let sent = match self.store_input_target(run.store_routing, &operation.id, &action) {
            Some(store) => runtime.store_input(action, input_context, store),
            None => runtime.input(action, input_context),
        };
        sent.map_err(ContainedTaskRunError::operation::<R>)?;
        Self::linear_effect_completed(runtime, run, step_index, operation)
    }

    /// Workflow #386 SR-1 (scheduling model §2.1 items 1-2): the guard's observation of a step
    /// whose page is `page`, made again in a new window of the step timeout: a fresh frame on
    /// which only `page` is evaluated. A frame on which it does not pass is
    /// `contained_task_page_unknown`; a sampling timeout uses up another of `retries`.
    fn linear_observe_before_input<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        page: &str,
        retries: &mut SampleRetries,
    ) -> Result<(PageObservation, ContainedTaskTimingContext), ContainedTaskRunError<R::Error>>
    {
        loop {
            let step_timing = run.timing.with_deadline(
                budget_observation_now(runtime, run.timing.pace()) + run.step_timeout,
            );
            match self.linear_observe_scene(runtime, &[page], step_timing, None) {
                Ok(Ok(observation)) => return Ok((observation, step_timing)),
                Ok(Err(_)) => {
                    return Err(ContainedTaskError::new(
                        SharedCode::ContainedTaskPageUnknown.code(),
                    )
                    .into());
                }
                Err(observation) => retries.retry(runtime, observation.into(), run.step_timeout)?,
            }
        }
    }

    /// An application step's effect (§5.3 b–d): no guard, no effect intent and no input; the
    /// run's application lifecycle path records the `application.*` chain itself, as on the
    /// page-graph path, and the effect completion follows.
    fn linear_application<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        step_index: u32,
        operation: &TaskOperation,
        action: ApplicationLifecycleAction,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let deadline = run.timing.deadline();
        if budget_now(runtime, run.timing.pace()) >= deadline {
            return Err(self
                .task_timeout_error(
                    runtime,
                    TaskTimingStage::BeforeInput,
                    deadline,
                    None,
                    run.timing.pace(),
                )
                .into());
        }
        match runtime
            .control_application(action)
            .map_err(ContainedTaskRunError::operation::<R>)?
        {
            ApplicationEffectSupport::Performed => {}
            ApplicationEffectSupport::Unsupported => {
                return Err(ContainedTaskError::with_detail(
                    SharedCode::ApplicationEffectRequiresAssignedApplication.code(),
                    format!("operation={}", operation.id),
                )
                .into());
            }
        }
        Self::linear_effect_completed(runtime, run, step_index, operation)
    }

    /// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"; E4): an external step's
    /// effect, as an application step's (§5.3 b–d): no guard, no effect intent and no input of the
    /// kernel's. After the task deadline check the runtime runs the runner's one process and
    /// answers how it ended. A process that exited by itself, whatever its exit code, is followed by
    /// the effect completion; then an exit with 0 goes on to the step's post-input wait and arrival,
    /// and any other code ends the step and the run with `external_run_exit_nonzero`, naming the
    /// runner and the code. Every end without such an exit (the runtime runs none, the process did
    /// not start, it ran to its limit, the runner is unknown or hashes otherwise, the backend gives
    /// no address) ends the step and the run with its own code and no effect completion; a stop of
    /// the run ends it with the runtime's error. No `StepFinished` follows any of these ends: no
    /// page was awaited.
    fn linear_external<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        step_index: u32,
        operation: &TaskOperation,
        external: &LinearExternal,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let deadline = run.timing.deadline();
        if budget_now(runtime, run.timing.pace()) >= deadline {
            return Err(self
                .task_timeout_error(
                    runtime,
                    TaskTimingStage::BeforeInput,
                    deadline,
                    None,
                    run.timing.pace(),
                )
                .into());
        }
        let answer = runtime
            .run_external(&external.request(&operation.id))
            .map_err(ContainedTaskRunError::operation::<R>)?;
        if matches!(answer, ExternalStepAnswer::Exited { .. }) {
            Self::linear_effect_completed(runtime, run, step_index, operation)?;
        }
        match external.failure(&operation.id, answer) {
            Some(failure) => Err(failure.into()),
            None => Ok(()),
        }
    }

    /// `EffectCompleted` at the `EffectCompletedRecord` boundary, after a click or an
    /// application effect.
    fn linear_effect_completed<R: ContainedTaskRuntime>(
        runtime: &mut R,
        run: LinearRun,
        step_index: u32,
        operation: &TaskOperation,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let boundary = TaskTimingBoundary::EffectCompletedRecord;
        let identity = runtime.task_boundary_identity(boundary);
        let effect_started = runtime.monotonic_now();
        let effected = runtime.record(ContainedTaskTrace::EffectCompleted {
            step_index,
            operation_label: operation.id.clone(),
        });
        let effect_ended = runtime.monotonic_now();
        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
            boundary,
            identity,
            context: run.timing,
            started: effect_started,
            ended: effect_ended,
            succeeded: effected.is_ok(),
        });
        effected.map_err(ContainedTaskRunError::Boundary)
    }

    /// The wait after an input: `post_delay_ms`, or the window's lower bound when larger.
    fn linear_post_input_delay<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        delay: Duration,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let deadline = run.timing.deadline();
        // #385 P-k: the remaining time is budget time, the delay lasts delay × f.
        let pace = run.timing.pace();
        let boundary = TaskTimingBoundary::PostInputWait;
        let identity = runtime.task_boundary_identity(boundary);
        let wait_started = runtime.monotonic_now();
        let waited = if delay.is_zero() {
            Ok(())
        } else if deadline
            .checked_duration_since(budget_now(runtime, pace))
            .is_none_or(|remaining| delay >= remaining)
        {
            Err(self.task_timeout_error(
                runtime,
                TaskTimingStage::PostInputDelay,
                deadline,
                Some(delay),
                pace,
            ))
        } else {
            pace_pause(runtime, pace, delay);
            if budget_now(runtime, pace) >= deadline {
                Err(self.task_timeout_error(
                    runtime,
                    TaskTimingStage::PostInputDelay,
                    deadline,
                    None,
                    pace,
                ))
            } else {
                Ok(())
            }
        };
        let wait_ended = runtime.monotonic_now();
        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
            boundary,
            identity,
            context: run.timing,
            started: wait_started,
            ended: wait_ended,
            succeeded: waited.is_ok(),
        });
        waited.map_err(Into::into)
    }

    /// One attempt after its post-input wait (§5.4): the intermediate state, then the next
    /// step's page, or the candidates of a run of optional operations (Workflow #339). Workflow
    /// #407 LOAD-4: every wait of the attempt spends `loading`, its allowance.
    fn linear_after_input<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        step: &LinearStep,
        candidates: &LinearCandidates<'_>,
        arrival: LinearArrival,
        loading: &mut LoadingAllowance,
    ) -> LinearAttemptResult<R::Error> {
        match &step.transition {
            None => self.linear_arrival(
                runtime,
                (run, loading),
                candidates,
                arrival.budget,
                arrival.interval,
                LinearMissKind::Arrival,
            ),
            Some(LinearTransition::Page {
                page,
                timeout,
                interval,
            }) => {
                let started = budget_now(runtime, run.timing.pace());
                match self.linear_wait(
                    runtime,
                    &[page.as_str()],
                    *timeout,
                    *interval,
                    LinearWaitPurpose::AfterInput,
                    (run, &mut *loading),
                )? {
                    // The next step's arrival budget starts at the frame that showed the page.
                    Ok(_) => self.linear_arrival(
                        runtime,
                        (run, loading),
                        candidates,
                        arrival.budget,
                        arrival.interval,
                        LinearMissKind::AfterIntermediate,
                    ),
                    Err(loading_limit) => Ok(Err(LinearMiss {
                        kind: LinearMissKind::Intermediate,
                        elapsed: budget_elapsed_since(runtime, run.timing.pace(), started),
                        limit: *timeout,
                        skip_target_seen: false,
                        loading_limit,
                    })),
                }
            }
            Some(LinearTransition::Window { max, .. }) => self.linear_arrival(
                runtime,
                (run, loading),
                candidates,
                max.saturating_sub(arrival.post_input_delay)
                    .saturating_add(arrival.budget),
                arrival.interval,
                LinearMissKind::Arrival,
            ),
        }
    }

    /// The wait for the next step's page; several candidates of a run (Workflow #339) are awaited
    /// by `linear_wait_set`. Workflow #407 LOAD-4: it spends `loading`, the attempt's allowance.
    /// Workflow #463 K2: the endings and the target page of a last operation outside a run are
    /// awaited as one page is, the first that passes on a frame winning at once.
    fn linear_arrival<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        (run, loading): (LinearRun, &mut LoadingAllowance),
        candidates: &LinearCandidates<'_>,
        budget: Duration,
        interval: Duration,
        miss: LinearMissKind,
    ) -> LinearAttemptResult<R::Error> {
        if candidates.run_set {
            return self.linear_wait_set(
                runtime,
                (run, loading),
                candidates,
                budget,
                interval,
                miss,
                None,
            );
        }
        let started = budget_now(runtime, run.timing.pace());
        let waited = self.linear_wait(
            runtime,
            &candidates.pages,
            budget,
            interval,
            LinearWaitPurpose::AfterInput,
            (run, loading),
        )?;
        Ok(waited.map_err(|loading_limit| LinearMiss {
            kind: miss,
            elapsed: budget_elapsed_since(runtime, run.timing.pace(), started),
            limit: budget,
            skip_target_seen: false,
            loading_limit,
        }))
    }

    /// Workflow #339 §3.4: the wait for several candidates, the optional pages of a run first
    /// and its skip target last. An optional page that passes ends the wait. The skip target
    /// ends it only on a frame captured at least the settle after the capture that first
    /// showed it, so that an optional page arriving late still runs; frames on which nothing
    /// passes are ignored. The wait gives up `budget` after it starts, or, once the skip target
    /// was seen, the settle plus `budget` after that capture. `seen` is a capture that already
    /// showed the skip target (the retry decision's frame). Workflow #407 LOAD-4 (§5): a
    /// transition frame is no candidate; it pauses the wait, the settle and the first sighting of
    /// the skip target within `loading`, the attempt's allowance, and one after the allowance is
    /// spent ends the wait.
    #[allow(clippy::too_many_arguments)]
    fn linear_wait_set<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        (run, loading): (LinearRun, &mut LoadingAllowance),
        candidates: &LinearCandidates<'_>,
        budget: Duration,
        interval: Duration,
        miss: LinearMissKind,
        mut seen: Option<Instant>,
    ) -> LinearAttemptResult<R::Error> {
        let purpose = LinearWaitPurpose::AfterInput;
        let deadline = run.timing.deadline();
        let game = self.control.game.as_str();
        // Workflow #428 DIAG-SI: a wait set always holds its skip target.
        let skip_target = *candidates
            .pages
            .last()
            .ok_or_else(|| invariant_broken(|outcome| outcome))?;
        let settle = candidates.settle;
        // #385 P-k (performance model v1.4.2 §5.1, §5.3): the wait's budget and its settle are
        // budget time; `seen` is a budget instant.
        let pace = run.timing.pace();
        let mut retries =
            SampleRetries::new(run.pacing, ExecutionKernelLocation::ObservationAfterInput);
        // #385 P-k (§5.4 item 1): a wait that gave up starts the step's extra rounds first, each
        // `budget` from where the last one ended; a skip target already seen stays seen.
        let mut rounds = ExtraRounds::of(run.pacing);
        let mut round_end: Option<Instant> = None;
        // PERF-B1 (R3): the pause before the wait's next frame, lengthened over unchanged frames.
        let mut backoff = CaptureBackoff::new(interval, run.pacing);
        let wait_end = |started: Instant, seen: Option<Instant>, round_end: Option<Instant>| {
            let end = seen.map_or(started + budget, |first| first + settle + budget);
            round_end.map_or(end, |round_end| end.max(round_end))
        };
        let mut started = budget_now(runtime, pace);
        // Workflow #407 LOAD-4: the budget instant of the wait's latest frame, its start before
        // the first.
        let mut last_frame_at = started;
        loop {
            if budget_now(runtime, pace) >= deadline {
                return Err(self
                    .linear_task_timeout(
                        runtime,
                        purpose,
                        deadline,
                        TaskTimingCheckPosition::PostconditionBeforeCapture,
                        pace,
                    )
                    .into());
            }
            let observation_deadline = wait_end(started, seen, round_end);
            let timing = if self.evaluator.pack().target_consensus.is_empty() {
                run.timing
            } else {
                run.timing.with_deadline(observation_deadline)
            };
            let captured = budget_now(runtime, pace);
            let observation = match self.linear_observe_scene(
                runtime,
                &candidates.pages,
                timing,
                Some(&mut *loading),
            ) {
                Ok(observation) => observation,
                // Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`, "The
                // black picture"): a capture that saw no picture (an all-black picture its backend
                // refused as no frame) is a frame on which nothing passed, of which nothing is
                // compared or offered: the wait goes on to its end after its pause, as after such
                // a frame, and an end it reaches is its miss. Fix round 1 (ruling 6): the
                // observation's first capture only.
                Err(observation) if observation.no_picture => {
                    backoff.reset();
                    let mut limit =
                        wait_end(started, seen, round_end).saturating_duration_since(started);
                    let elapsed = budget_elapsed_since(runtime, pace, started);
                    if elapsed >= limit && rounds.another(runtime, Some((pace, deadline))) {
                        round_end = Some(started + elapsed + budget);
                        limit = elapsed + budget;
                    }
                    if elapsed >= limit {
                        return Ok(Err(LinearMiss {
                            kind: miss,
                            elapsed,
                            limit,
                            skip_target_seen: seen.is_some(),
                            loading_limit: None,
                        }));
                    }
                    let now = budget_now(runtime, pace);
                    let settle_left = seen
                        .and_then(|first| first.checked_add(settle))
                        .and_then(|end| end.checked_duration_since(now))
                        .filter(|left| !left.is_zero());
                    let sleep = backoff
                        .interval()
                        .min(limit.saturating_sub(elapsed))
                        .min(deadline.saturating_duration_since(now));
                    let boundary = purpose.boundary();
                    let identity = runtime.task_boundary_identity(boundary);
                    let wait_started = runtime.monotonic_now();
                    pace_pause(
                        runtime,
                        pace,
                        settle_left.map_or(sleep, |left| sleep.min(left)),
                    );
                    let wait_ended = runtime.monotonic_now();
                    runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                        boundary,
                        identity,
                        context: run.timing,
                        started: wait_started,
                        ended: wait_ended,
                        succeeded: true,
                    });
                    continue;
                }
                Err(observation) => {
                    // Workflow #386 SR-1 (scheduling model §2.1 item 1): a sampling timeout
                    // starts the wait over in a new window, without any input.
                    retries.retry(runtime, observation.into(), budget)?;
                    started = budget_now(runtime, pace);
                    seen = None;
                    round_end = None;
                    backoff.reset();
                    continue;
                }
            };
            if budget_now(runtime, pace) >= deadline {
                return Err(self
                    .linear_task_timeout(
                        runtime,
                        purpose,
                        deadline,
                        TaskTimingCheckPosition::PostconditionAfterCapture,
                        pace,
                    )
                    .into());
            }
            // Workflow #407 LOAD-4 (§5): LOAD-3's one judgement, any candidate that passes being
            // what the wait waits for; the frame spends the allowance as it says.
            let frame_at = budget_now(runtime, pace);
            let previous_frame_at = std::mem::replace(&mut last_frame_at, frame_at);
            let judged = self.judge_frame(
                runtime,
                None,
                observation.as_ref().ok(),
                loading,
                run.timing,
            )?;
            let page = observation
                .as_ref()
                .ok()
                .map(|observation| observation.page_label.clone());
            let at = LoadingFrame {
                transition: judged.transition,
                page: page.as_deref(),
                now: frame_at,
                previous: previous_frame_at,
            };
            match observation {
                // A transition frame (`on`) is offered to the shared interrupt pages first; a
                // handled one pauses the wait as below and spends nothing. Otherwise it spends the
                // allowance and pauses the wait, the settle and the skip target's first sighting
                // with it, as a handled interrupt does, or ends the wait once the allowance is
                // spent. It is no candidate, so never the skip target's first sighting.
                observation if judged.row == FrameRow::Transition => {
                    let scene = match &observation {
                        Ok(observation) => &observation.scene,
                        Err(scene) => scene,
                    };
                    let span = match self.offer_transition_interrupt(runtime, scene)? {
                        Some(paused) => {
                            let paused = pace.budget_span(paused);
                            started += paused;
                            if let Some(first) = &mut seen {
                                *first += paused;
                            }
                            if let Some(end) = &mut round_end {
                                *end += paused;
                            }
                            backoff.reset();
                            last_frame_at += paused;
                            continue;
                        }
                        None => match loading.frame(runtime, game, at)? {
                            Charge::Spent(limit) => {
                                return Ok(Err(LinearMiss {
                                    kind: miss,
                                    elapsed: budget_elapsed_since(runtime, pace, started),
                                    limit: wait_end(started, seen, round_end)
                                        .saturating_duration_since(started),
                                    skip_target_seen: seen.is_some(),
                                    loading_limit: Some(limit),
                                }));
                            }
                            Charge::Paused(span) => span,
                            Charge::None => Duration::ZERO,
                        },
                    };
                    started += span;
                    if let Some(first) = &mut seen {
                        *first += span;
                    }
                    if let Some(end) = &mut round_end {
                        *end += span;
                    }
                    backoff.held_frame(scene)?;
                }
                Ok(observation) => {
                    loading.frame(runtime, game, at)?;
                    let captured = if observation.sampling.is_some() {
                        pace.budget(observation.frame_started)
                    } else {
                        captured
                    };
                    if observation.page_label != skip_target || settle.is_zero() {
                        return Ok(Ok(observation));
                    }
                    match seen {
                        Some(first) if captured.saturating_duration_since(first) >= settle => {
                            return Ok(Ok(observation));
                        }
                        Some(_) => {}
                        None => seen = Some(captured),
                    }
                    // PERF-B1 (R3): the skip target while it settles.
                    backoff.frame(&observation.scene)?;
                }
                // Workflow #373 NAV-6 (§6.1 point 3): nothing passed on the frame; it is offered
                // to the shared interrupt pages, and the wait (its settle included) is paused
                // while one is handled.
                Err(scene) => {
                    loading.frame(runtime, game, at)?;
                    // PERF-B1 (R3).
                    backoff.frame(&scene)?;
                    if let Some(paused) = self.offer_shared_interrupt(runtime, &scene)? {
                        let paused = pace.budget_span(paused);
                        started += paused;
                        if let Some(first) = &mut seen {
                            *first += paused;
                        }
                        if let Some(end) = &mut round_end {
                            *end += paused;
                        }
                        backoff.reset();
                        last_frame_at += paused;
                        continue;
                    }
                }
            }
            let mut limit = wait_end(started, seen, round_end).saturating_duration_since(started);
            let elapsed = budget_elapsed_since(runtime, pace, started);
            if elapsed >= limit && rounds.another(runtime, Some((pace, deadline))) {
                // The next round keeps the interval: its first frame comes one interval on.
                round_end = Some(started + elapsed + budget);
                limit = elapsed + budget;
            }
            if elapsed >= limit {
                return Ok(Err(LinearMiss {
                    kind: miss,
                    elapsed,
                    limit,
                    skip_target_seen: seen.is_some(),
                    loading_limit: None,
                }));
            }
            // The settle bounds the sleep only while it lasts; after it, captures keep the
            // interval and never run back to back.
            let now = budget_now(runtime, pace);
            let settle_left = seen
                .and_then(|first| first.checked_add(settle))
                .and_then(|end| end.checked_duration_since(now))
                .filter(|left| !left.is_zero());
            // PERF-B1 (R3): the back-off's pause, cut at the wait's and the task's time left.
            let sleep = backoff
                .interval()
                .min(limit.saturating_sub(elapsed))
                .min(deadline.saturating_duration_since(now));
            let boundary = purpose.boundary();
            let identity = runtime.task_boundary_identity(boundary);
            let wait_started = runtime.monotonic_now();
            pace_pause(
                runtime,
                pace,
                settle_left.map_or(sleep, |left| sleep.min(left)),
            );
            let wait_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: run.timing,
                started: wait_started,
                ended: wait_ended,
                succeeded: true,
            });
        }
    }

    fn linear_retry_delay<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        delay: Duration,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let deadline = run.timing.deadline();
        // #385 P-k: the remaining time is budget time, the delay lasts delay × f.
        let pace = run.timing.pace();
        if deadline
            .checked_duration_since(budget_now(runtime, pace))
            .is_none_or(|remaining| delay > remaining)
        {
            return Err(self
                .task_timeout_error(
                    runtime,
                    TaskTimingStage::RetryDelay,
                    deadline,
                    Some(delay),
                    pace,
                )
                .into());
        }
        let boundary = TaskTimingBoundary::RetryWait;
        let identity = runtime.task_boundary_identity(boundary);
        let wait_started = runtime.monotonic_now();
        pace_pause(runtime, pace, delay);
        let wait_ended = runtime.monotonic_now();
        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
            boundary,
            identity,
            context: run.timing,
            started: wait_started,
            ended: wait_ended,
            succeeded: true,
        });
        Ok(())
    }

    /// Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): the step that opened a
    /// round decided on `frame` that the round's condition does not hold, and made no input: it
    /// finishes on its page, and the loop ends on that frame, which the operation after the loop's
    /// last decides on.
    fn linear_not_met<R: ContainedTaskRuntime>(
        runtime: &mut R,
        step_index: u32,
        operation: &TaskOperation,
        frame: Option<PageObservation>,
    ) -> Result<LinearStepEnd, ContainedTaskRunError<R::Error>> {
        let frame = frame.ok_or_else(|| {
            invariant_broken(|outcome| outcome.pack_operation_id(operation.id.as_str()))
        })?;
        Self::linear_step_finished(runtime, step_index, operation, &frame.page_label)?;
        Ok(LinearStepEnd::NotMet(Box::new(frame)))
    }

    /// LINEAR-IDENTITY (`contracts/linear-steps.md`, "Select steps"; `contracts/selection-graph.md`,
    /// "Expected identity"): a select step's own `expect_identity`, read once its arrival passed on
    /// `reached` and before the step finishes, by the page graph's one reading
    /// ([`Self::expect_identity_on`]): `reached` first, then a poll every `expect_after.interval_ms`
    /// until a Known reading or `expect_after.timeout_ms`, each poll's frame recognized against the
    /// step's one destination page, as its arrival is, and no input sent. `chosen` is the business
    /// ID this step's tap chose in this attempt, the only choice it compares with: the chosen ID
    /// passes and the step goes on from the last frame read; every other end is that reading's
    /// `selection_identity_mismatch` after the step's `StepFinished`, and the run ends there, no
    /// step after it sending anything. A step that declares none reads nothing and goes on from
    /// `reached`. Workflow #463 SELECT-STAY: `reached` is the frame the arrival captured after the
    /// step's post-input wait, its destination the step's own page where it stays there.
    fn linear_expect_identity<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        run: LinearRun,
        (step_index, operation, step): (u32, &TaskOperation, &LinearStep),
        reached: PageObservation,
        chosen: Option<String>,
    ) -> Result<PageObservation, ContainedTaskRunError<R::Error>> {
        let chosen = chosen
            .map(|identity| std::collections::BTreeMap::from([(operation.id.clone(), identity)]))
            .unwrap_or_default();
        let destination = [step.to.as_str()];
        let mut observation = Some(reached);
        self.expect_identity_on(
            runtime,
            operation,
            (step_index, operation.id.as_str()),
            &mut observation,
            &chosen,
            (run.timing, Some(&destination[..])),
        )?;
        observation.ok_or_else(|| {
            ContainedTaskRunError::Task(ContainedTaskError::new(
                SharedCode::ContainedTaskPageUnknown.code(),
            ))
        })
    }

    fn linear_step_finished<R: ContainedTaskRuntime>(
        runtime: &mut R,
        step_index: u32,
        operation: &TaskOperation,
        page_label: &str,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        runtime
            .record(ContainedTaskTrace::StepFinished {
                step_index,
                operation_label: operation.id.clone(),
                page_label: page_label.to_owned(),
                phase: None,
            })
            .map_err(ContainedTaskRunError::Boundary)
    }

    /// Captures until one of `candidates` passes, at most `budget` after the first capture;
    /// `Err(None)` once the budget is spent. A task deadline inside the wait fails the task.
    /// Workflow #386 SR-1 (scheduling model §2.1): an observation whose sampling timed out is
    /// made again in a new window of `budget`, as the run's pacing allows. #385 P-k (§5.4 item
    /// 1): a spent budget starts the step's extra rounds first, one `budget` each, captures only;
    /// the retry decision, whose frame decides whether the step inputs again, takes none.
    /// Workflow #407 LOAD-4 (§5): each frame is judged by LOAD-3's one judgement against
    /// `loading`; a transition frame (`on`) is no candidate, is offered to the shared interrupt
    /// pages first and otherwise spends the allowance and pauses the wait (its budget, its window,
    /// an extra round's end), and one after the allowance is spent ends the wait, `Err` with the
    /// loading values.
    fn linear_wait<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        candidates: &[&str],
        budget: Duration,
        interval: Duration,
        purpose: LinearWaitPurpose,
        (run, loading): (LinearRun, &mut LoadingAllowance),
    ) -> LinearWaitResult<R::Error> {
        let deadline = run.timing.deadline();
        let base_timing = run.timing;
        let game = self.control.game.as_str();
        // #385 P-k (performance model v1.4.2 §5.3): the wait's limits are budget time.
        let pace = run.timing.pace();
        let mut retries = SampleRetries::new(run.pacing, purpose.observation());
        let mut rounds = match purpose {
            LinearWaitPurpose::RetryDecision => ExtraRounds::NONE,
            LinearWaitPurpose::Entry | LinearWaitPurpose::AfterInput => ExtraRounds::of(run.pacing),
        };
        let mut started = budget_now(runtime, pace);
        let mut window_started = budget_observation_now(runtime, pace);
        // Workflow #407 LOAD-4: the budget instant of the wait's latest frame, its start before
        // the first.
        let mut last_frame_at = started;
        // Whether the window has seen a frame on which no awaited page passed.
        let mut missed = false;
        // PERF-B1 (R3): the pause before the wait's next frame, lengthened over unchanged frames.
        let mut backoff = CaptureBackoff::new(interval, run.pacing);
        loop {
            let timing = if self.evaluator.pack().target_consensus.is_empty() {
                base_timing
            } else {
                base_timing.with_deadline(window_started + budget)
            };
            if budget_now(runtime, pace) >= deadline {
                return Err(self
                    .linear_task_timeout(
                        runtime,
                        purpose,
                        deadline,
                        TaskTimingCheckPosition::PostconditionBeforeCapture,
                        pace,
                    )
                    .into());
            }
            // Test plan E-3 G3 (exec key 21) on the linear path (wave-17 acceptance ruling 2):
            // after frames on which no awaited page passed, a window too short for the next
            // sampled frame is spent, as an elapsed one is.
            if missed
                && self.consensus_window_spent(
                    runtime,
                    Some(candidates),
                    window_started + budget,
                    deadline,
                    pace,
                )?
            {
                if !rounds.another(runtime, Some((pace, deadline))) {
                    return Ok(Err(None));
                }
                started = budget_now(runtime, pace);
                window_started = budget_observation_now(runtime, pace);
                missed = false;
                continue;
            }
            let observation =
                match self.linear_observe_scene(runtime, candidates, timing, Some(&mut *loading)) {
                    Ok(observation) => observation,
                    // #402 HS-5d (register §1.279): after an input or an application effect, an
                    // observation whose frames did not keep one geometry (a paired Nemu
                    // session's display that moved from the main display to the application's
                    // between them, HS-5a D3) ends as a frame on which no awaited page passed,
                    // and the wait goes on in its budget: its check and the pause before the next
                    // observation, as after any such frame. Workflow #479 IOS-ENTRY (0.12.119):
                    // so does, after a `launch` or a `restart` (`run.after_application`), a frame
                    // the frame gate refused for its other orientation (a phone's upright home
                    // screen while the application has not turned it yet); after an input such a
                    // frame still ends the run. Workflow #479 IOS-BLACK (since 0.12.135): and, in
                    // every wait of a step plan (its entry, after an input or an effect, a retry
                    // decision), a capture that saw no picture (an all-black picture its backend
                    // refused as no frame); a retry decision that saw only such captures inputs
                    // nothing again. Fix round 1 (ruling 6): the observation's first capture only.
                    Err(observation)
                        if (matches!(purpose, LinearWaitPurpose::AfterInput)
                            && (is_geometry_change(&observation.failure)
                                || (run.after_application
                                    && (is_turned_frame(&observation.failure)
                                        || is_uncalibrated_capture::<R>(
                                            &observation.failure,
                                        )))))
                            || observation.no_picture =>
                    {
                        missed = true;
                        backoff.reset();
                        let now = budget_now(runtime, pace);
                        if now.saturating_duration_since(started) >= budget {
                            if !rounds.another(runtime, Some((pace, deadline))) {
                                return Ok(Err(None));
                            }
                            started = now;
                            window_started = budget_observation_now(runtime, pace);
                            missed = false;
                        }
                        let boundary = purpose.boundary();
                        let identity = runtime.task_boundary_identity(boundary);
                        let wait_started = runtime.monotonic_now();
                        let now = pace.budget(wait_started);
                        pace_pause(
                            runtime,
                            pace,
                            backoff
                                .interval()
                                .min(budget.saturating_sub(now.saturating_duration_since(started)))
                                .min(deadline.saturating_duration_since(now)),
                        );
                        let wait_ended = runtime.monotonic_now();
                        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                            boundary,
                            identity,
                            context: timing,
                            started: wait_started,
                            ended: wait_ended,
                            succeeded: true,
                        });
                        continue;
                    }
                    Err(observation) => {
                        retries.retry(runtime, observation.into(), budget)?;
                        started = budget_now(runtime, pace);
                        window_started = budget_observation_now(runtime, pace);
                        missed = false;
                        backoff.reset();
                        continue;
                    }
                };
            if budget_now(runtime, pace) >= deadline {
                return Err(self
                    .linear_task_timeout(
                        runtime,
                        purpose,
                        deadline,
                        TaskTimingCheckPosition::PostconditionAfterCapture,
                        pace,
                    )
                    .into());
            }
            // Workflow #407 LOAD-4 (§5): LOAD-3's one judgement, any candidate that passes being
            // what the wait waits for; the frame spends the allowance as it says.
            let frame_at = budget_now(runtime, pace);
            let previous_frame_at = std::mem::replace(&mut last_frame_at, frame_at);
            let judged = self.judge_frame(
                runtime,
                None,
                observation.as_ref().ok(),
                loading,
                base_timing,
            )?;
            let page = observation
                .as_ref()
                .ok()
                .map(|observation| observation.page_label.clone());
            let at = LoadingFrame {
                transition: judged.transition,
                page: page.as_deref(),
                now: frame_at,
                previous: previous_frame_at,
            };
            let scene = match observation {
                Ok(observation) if judged.row != FrameRow::Transition => {
                    loading.frame(runtime, game, at)?;
                    return Ok(Ok(observation));
                }
                Ok(observation) => observation.scene,
                Err(scene) => scene,
            };
            missed = true;
            if judged.row == FrameRow::Transition {
                // A transition frame (`on`) is offered to the shared interrupt pages first; a
                // handled one pauses the wait as below and spends nothing. Otherwise it spends the
                // allowance and pauses the wait, or ends it once the allowance is spent.
                match self.offer_transition_interrupt(runtime, &scene)? {
                    Some(paused) => {
                        let paused = pace.budget_span(paused);
                        started += paused;
                        window_started += paused;
                        backoff.reset();
                        last_frame_at += paused;
                        continue;
                    }
                    None => match loading.frame(runtime, game, at)? {
                        Charge::Spent(limit) => return Ok(Err(Some(limit))),
                        Charge::Paused(span) => {
                            started += span;
                            window_started += span;
                        }
                        Charge::None => {}
                    },
                }
                backoff.held_frame(&scene)?;
            } else {
                loading.frame(runtime, game, at)?;
                // PERF-B1 (R3).
                backoff.frame(&scene)?;
                // Workflow #373 NAV-6 (§6.1 point 3): a frame on which no awaited page passed is
                // offered to the shared interrupt pages; the wait's budget is paused while one is
                // handled.
                if let Some(paused) = self.offer_shared_interrupt(runtime, &scene)? {
                    let paused = pace.budget_span(paused);
                    started += paused;
                    window_started += paused;
                    backoff.reset();
                    last_frame_at += paused;
                    continue;
                }
            }
            let now = budget_now(runtime, pace);
            if now.saturating_duration_since(started) >= budget {
                // The next round keeps the interval: its first frame comes one interval on.
                if !rounds.another(runtime, Some((pace, deadline))) {
                    return Ok(Err(None));
                }
                started = now;
                window_started = budget_observation_now(runtime, pace);
                missed = false;
            }
            let boundary = purpose.boundary();
            let identity = runtime.task_boundary_identity(boundary);
            let wait_started = runtime.monotonic_now();
            let now = pace.budget(wait_started);
            // PERF-B1 (R3): the back-off's pause, cut at the wait's and the task's time left.
            pace_pause(
                runtime,
                pace,
                backoff
                    .interval()
                    .min(budget.saturating_sub(now.saturating_duration_since(started)))
                    .min(deadline.saturating_duration_since(now)),
            );
            let wait_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: timing,
                started: wait_started,
                ended: wait_ended,
                succeeded: true,
            });
        }
    }

    fn linear_task_timeout<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        purpose: LinearWaitPurpose,
        deadline: Instant,
        position: TaskTimingCheckPosition,
        pace: PaceClock,
    ) -> ContainedTaskError {
        let error = self.task_timeout_error(runtime, purpose.timeout_stage(), deadline, None, pace);
        match purpose {
            LinearWaitPurpose::AfterInput => error.with_timing_check_position(position),
            LinearWaitPurpose::Entry | LinearWaitPurpose::RetryDecision => error,
        }
    }

    /// One capture and the evaluation of `candidates` only, recorded as every capture is, at
    /// the `CapturePage` boundary (§5.3). The first passing candidate is the frame's page; with
    /// the frame's input reference the committed input context binds a following input.
    /// Workflow #407 LOAD-4: with `loading`, the frame's scene is also evaluated against its pages
    /// once its candidates' recognition is recorded (LOAD-3's `probe_loading`). Workflow #479
    /// IOS-BLACK fix round 1 (ruling 6): its failure marked as the observation's
    /// (`capture_frame_gated`).
    fn linear_observe_scene<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        candidates: &[&str],
        timing: ContainedTaskTimingContext,
        loading: Option<&mut LoadingAllowance>,
    ) -> Result<Result<PageObservation, Scene>, ObservationFailure<R::Error>> {
        self.capture_frame_gated(
            runtime,
            None,
            None,
            timing,
            Some(PageCandidates::Ordered(candidates)),
            None,
            None,
            loading,
        )
    }
}
