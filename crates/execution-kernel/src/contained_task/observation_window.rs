// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #390 EXEC-2 (forced-compromises mapping, rows E-05 and E-06): an operation's
//! observation window, and the recheck of a click on fresh frames before its input
//! (`contracts/resource-declarations.md`, section Task schema `0.9` observation windows and
//! input rechecks). Both are task schema `0.9` declarations of page-graph tasks.
//!
//! - **Observation window.** After the step's destination passed, the screen is watched for at
//!   most 60 s before the step finishes: until one destination held on a number of consecutive
//!   frames (`stable`), or for the whole window, so that a late popup is seen (`window_end`). A
//!   frame that shows no destination is offered to the shared interrupt pages (Workflow #373
//!   NAV-6, model §6.1 point 3), and a handled one extends the window by the handling time. The
//!   post-input delay keeps its 5 s bound.
//! - **Input recheck.** At the place of the one sampling deadline check before the effect intent
//!   (Workflow #386 SR-1), the click's decision is checked again on one fresh frame
//!   (`fresh_frame`), or on fresh frames until it held on a number of consecutive frames
//!   (`stable_frames`), or until it held on a number of consecutive frames that also stayed still
//!   (`still_frames`, Workflow #411 B12); the input is drawn from and bound to the last of them.
//!   Each fresh frame is an observation before the input: its sampling timeouts take SR-1's
//!   observe-only retries. A `linear_steps` task rechecks its clicks too (#411 B12), evaluating
//!   only the step's page on each fresh frame.

use super::loading::{FrameRow, LoadingAllowance, LoadingFrame};
use super::{
    ClickRect, ContainedTaskBoundaryTiming, ContainedTaskError, ContainedTaskGuardOutcome,
    ContainedTaskRunError, ContainedTaskRuntime, ContainedTaskTimingContext, ExtraRounds,
    FreshFrameObservation, PageCandidates, PageObservation, PostAdmissionOcrCollector,
    PostconditionResolution, PreparedContainedTask, SampleRetries, Scene, TaskControl,
    TaskOperation, budget_now, budget_observation_now, invariant_broken, machine_refusal,
    sample_retry,
};
use crate::codes::ExecutionKernelCode;
use crate::{RunFailureStage, RunOperationFailureDecision, RunOperationPolicy, RunStateMachine};
use actingcommand_contract::TaskSchema;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    DisplayAnchor, TaskTimingBoundary, TaskTimingCheckPosition, TaskTimingFailure, TaskTimingScope,
    TaskTimingStage,
};
use actingcommand_recognition::Rect;
use actingcommand_recognition::color_digest::{
    ColorDigest, ColorDigestError, FRAME_CHANGE_MAX_MILLI, frame_change_digest, frame_change_milli,
};
use actingcommand_recognition_pack::TargetEvaluation;
use serde::Deserialize;
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

/// The longest observation window an operation may declare (FCM E-05).
const MAX_WINDOW_MS: u64 = 60_000;
/// How many consecutive frames a stability wait may ask for.
const STABLE_FRAMES: RangeInclusive<u32> = 2..=32;
/// The first task schema that admits both declarations.
const TASK_SCHEMA: TaskSchema = TaskSchema::V0_9;

/// An operation's observation window, as the package writes it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "until", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum TaskObservationWindow {
    /// Watch the whole window: a late popup that is a destination of the operation ends it.
    WindowEnd { window_ms: u64 },
    /// End once one destination passed on `frames` consecutive frames, the arrival included.
    Stable { window_ms: u64, frames: u32 },
}

impl TaskObservationWindow {
    const fn window_ms(self) -> u64 {
        match self {
            Self::WindowEnd { window_ms } | Self::Stable { window_ms, .. } => window_ms,
        }
    }
}

/// How a click is checked again before its input, as the package writes it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum TaskInputRecheck {
    /// One fresh frame must show the step's page with its guard passing.
    FreshFrame,
    /// Fresh frames until `frames` consecutive ones, the step's own frame included, showed the
    /// step's page with its guard passing.
    StableFrames { frames: u32 },
    /// Workflow #411 B12: fresh frames until `frames` consecutive ones, the step's own frame
    /// included, showed the step's page with its guard passing, each changed by at most
    /// `max_distance_milli` (the frame-change default when absent) from the frame before it in
    /// `region` (the whole frame when absent), by the Runtime's one frame-change measure.
    StillFrames {
        frames: u32,
        #[serde(default)]
        region: Option<ClickRect>,
        #[serde(default)]
        max_distance_milli: Option<u32>,
    },
}

/// Workflow #411 B12: what a `still_frames` recheck compares between consecutive frames.
#[derive(Debug, Clone, Copy)]
pub(super) struct StillScreen {
    region: Option<Rect>,
    max_milli: u32,
    /// Workflow #522 S4e: the anchor a select's slot moves with, its layout's (`display_anchor`);
    /// `None` for every other region.
    anchor: Option<DisplayAnchor>,
}

impl StillScreen {
    /// #411 A43b: the whole frame at the frame-change default, as a wait compares its frames.
    pub(super) const WHOLE_FRAME: Self = Self {
        region: None,
        max_milli: FRAME_CHANGE_MAX_MILLI,
        anchor: None,
    };

    /// ACT-1: the whole frame at a threshold of its own (`settle_change_max_milli`).
    pub(super) const fn whole_frame_within(max_milli: u32) -> Self {
        Self {
            region: None,
            max_milli,
            anchor: None,
        }
    }

    /// EMPTY-CONFIRM: `region` in base pixels at the frame-change default, as a `still_frames`
    /// recheck that declares no threshold compares it (a select's slot, waited still before the
    /// frame that confirms a one-frame end). Workflow #522 S4e: `anchor` is the one the slot's
    /// layout declares (`display_anchor`), with which the slot is read, and so compared, on a
    /// translated frame; `None` as before.
    pub(super) const fn of_region(region: Rect, anchor: Option<DisplayAnchor>) -> Self {
        Self {
            region: Some(region),
            max_milli: FRAME_CHANGE_MAX_MILLI,
            anchor,
        }
    }

    /// Workflow #392 DA-2b-A, fix round 1: a `still_frames` region in base pixels at the
    /// frame-change default, as a recheck declares it, for the gate tests outside this module.
    #[cfg(test)]
    pub(super) const fn region_for_test(region: Rect) -> Self {
        Self {
            region: Some(region),
            max_milli: FRAME_CHANGE_MAX_MILLI,
            anchor: None,
        }
    }

    /// The frame-change digest of `scene`'s region; a region the frame does not hold (admission
    /// keeps it in the coordinate space) is `contained_task_recognition_failed`, caused by the
    /// digest's refusal. Workflow #392 DA-2b-A: on the scene of a translated frame the declared
    /// region is a positional box, placed by the scene's layout (the frame's map) whole with the
    /// zone of its centre; a region the map refuses is the map's `display_map_unresolved`. The
    /// whole frame is the whole scale frame. Workflow #522 S4e: a slot whose layout declares its
    /// anchor is placed whole with that anchor instead, wholly inside the scale frame.
    pub(super) fn digest(self, scene: &Scene) -> Result<ColorDigest, ContainedTaskError> {
        let region = self
            .region
            .map(|region| super::display_gate::positional_scene_region(scene, region, self.anchor))
            .transpose()?;
        frame_change_digest(scene, region).map_err(recognition_failed)
    }

    /// Whether `current` changed by more than the threshold since `previous`.
    pub(super) fn moved(
        self,
        previous: &ColorDigest,
        current: &ColorDigest,
    ) -> Result<bool, ContainedTaskError> {
        frame_change_milli(previous, current)
            .map(|milli| milli > self.max_milli)
            .map_err(recognition_failed)
    }
}

fn recognition_failed(error: ColorDigestError) -> ContainedTaskError {
    ContainedTaskError::valued(
        SharedCode::ContainedTaskRecognitionFailed.code(),
        |outcome| outcome.caused_by(Outcome::new(error.code().code())),
    )
}

/// Admission of an operation's observation window and input recheck
/// (`contained_task_operation_invalid`): task schema `0.9`; a window of 1 to 60,000 ms on an
/// operation with a destination; a recheck on a click; a stability wait of 2 to 32 frames whose
/// frames, one interval apart, fit in its window (the operation's confirmation interval in the
/// observation window, the control capture interval within the control step timeout); a
/// `still_frames` region inside the coordinate space (Workflow #411 B12).
pub(super) fn validate_operation(
    operation: &TaskOperation,
    control: &TaskControl,
    schema_version: &str,
) -> Result<(), ContainedTaskError> {
    let invalid = |field: &str| {
        ContainedTaskError::with_detail(
            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            format!("operation={} field={field}", operation.id),
        )
    };
    let fits = |frames: u32, interval_ms: u64, window_ms: u64| {
        STABLE_FRAMES.contains(&frames)
            && u64::from(frames - 1).saturating_mul(interval_ms) <= window_ms
    };
    if let Some(window) = operation.observation_window {
        let interval_ms = operation.effective_timing(control).interval.milliseconds;
        let valid = TaskSchema::at_least(schema_version, TASK_SCHEMA)
            && (1..=MAX_WINDOW_MS).contains(&window.window_ms())
            && !operation.destination_pages()?.is_empty()
            && match window {
                TaskObservationWindow::WindowEnd { .. } => true,
                TaskObservationWindow::Stable { window_ms, frames } => {
                    fits(frames, interval_ms, window_ms)
                }
            };
        if !valid {
            return Err(invalid("observation_window"));
        }
    }
    if let Some(recheck) = operation.input_recheck {
        let valid = TaskSchema::at_least(schema_version, TASK_SCHEMA)
            && operation.click.is_some()
            && operation.application.is_none()
            && operation.select.is_none()
            && match recheck {
                TaskInputRecheck::FreshFrame => true,
                TaskInputRecheck::StableFrames { frames } => fits(
                    frames,
                    control.capture_interval().milliseconds,
                    control.step_timeout().milliseconds,
                ),
                TaskInputRecheck::StillFrames { frames, region, .. } => {
                    fits(
                        frames,
                        control.capture_interval().milliseconds,
                        control.step_timeout().milliseconds,
                    ) && region.is_none_or(|region| region.validate(&control.resolution).is_ok())
                }
            };
        if !valid {
            return Err(invalid("input_recheck"));
        }
    }
    Ok(())
}

/// What became of a click's recheck.
pub(super) enum InputRecheck {
    /// The decision held on the fresh frames.
    Held(Box<RecheckedInput>),
    /// The decision did not hold: no input; `error` goes through the operation's failure
    /// decision with the page of the last fresh frame that showed one.
    Refused {
        error: ContainedTaskError,
        after_page: Option<String>,
    },
}

/// A decision that held: the input is drawn from `guard`'s `target` and bound to `observation`,
/// whose observation window is `timing`.
pub(super) struct RecheckedInput {
    pub(super) observation: PageObservation,
    pub(super) timing: ContainedTaskTimingContext,
    pub(super) guard: ContainedTaskGuardOutcome,
    pub(super) target: Option<TargetEvaluation>,
}

impl PreparedContainedTask {
    /// The operation's failure decision on `error`, a refusal before its input seen on a frame of
    /// `after_page`: `Ok(())` once it asked for recovery (the attempt ends there), the refusal
    /// otherwise. Without a retry policy the refusal ends the run.
    pub(super) fn refuse_before_input<E>(
        operation: &TaskOperation,
        retry_policy: Option<&RunOperationPolicy>,
        attempt: u32,
        error: ContainedTaskError,
        after_page: Option<String>,
        machine: &mut RunStateMachine,
    ) -> Result<(), ContainedTaskRunError<E>> {
        let Some(policy) = retry_policy else {
            return Err(error.into());
        };
        match operation.failure_decision(
            policy,
            attempt,
            error.code(),
            after_page,
            RunFailureStage::PreExecutionGuard,
        )? {
            RunOperationFailureDecision::RequestRecovery(trigger) => {
                machine
                    .operation_needs_recovery(trigger)
                    .map_err(|refused| {
                        machine_refusal(&refused, machine, Some(operation.id.as_str()))
                    })?;
                Ok(())
            }
            RunOperationFailureDecision::Fail(_) => Err(error.into()),
            // Workflow #428 DIAG-SI: a refusal before the input is never retried in place.
            RunOperationFailureDecision::Retry { .. } => {
                Err(
                    invariant_broken(|outcome| outcome.pack_operation_id(operation.id.as_str()))
                        .into(),
                )
            }
        }
    }

    /// The click's decision on the step's frame (`decision`) checked again on fresh frames, each
    /// made in a new window of `window` within the run's `timing` (`observation`): one fresh
    /// frame, or fresh frames one control capture interval apart until the decision held on the
    /// declared number of consecutive frames. A fresh frame with no page of the package is
    /// `contained_task_page_unknown` for `fresh_frame` and a frame that did not hold for
    /// `stable_frames` and `still_frames`; a guard that does not pass refuses the input for
    /// `fresh_frame` and is a frame that did not hold for the others. Workflow #411 B12: for
    /// `still_frames` a frame whose region changed by more than the threshold since the frame
    /// before it starts the count again at one. A wait that does not hold within `window` of its
    /// start refuses the input with `contained_task_input_stability_unconfirmed`
    /// (`stable_frames`) or `contained_task_input_still_unconfirmed` (`still_frames`). With
    /// `linear`, a fresh frame is evaluated against the step's page only (the page of
    /// `decision`), as a `linear_steps` task observes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn recheck_before_input<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        recheck: TaskInputRecheck,
        decision: &PageObservation,
        linear: bool,
        observation: (ContainedTaskTimingContext, Duration),
        retries: &mut SampleRetries,
    ) -> Result<InputRecheck, ContainedTaskRunError<R::Error>> {
        let (timing, window) = observation;
        let step_page = [decision.page_label.as_str()];
        let pages = linear.then_some(step_page.as_slice());
        let (frames, still) = match recheck {
            TaskInputRecheck::FreshFrame => loop {
                let (fresh, step_timing) =
                    self.recheck_frame(runtime, pages, timing, window, retries)?;
                let Ok(fresh) = fresh else {
                    return Err(ContainedTaskError::new(
                        SharedCode::ContainedTaskPageUnknown.code(),
                    )
                    .into());
                };
                match operation.guard_outcome(
                    &self.control,
                    &fresh,
                    &self.evaluator,
                    runtime,
                    Some(step_timing),
                ) {
                    Ok((guard, target)) => {
                        return Ok(InputRecheck::Held(Box::new(RecheckedInput {
                            observation: fresh,
                            timing: step_timing,
                            guard,
                            target,
                        })));
                    }
                    Err(failure) if sample_retry::is_timeout(&failure) => {
                        retries.retry(runtime, failure, window)?;
                    }
                    Err(ContainedTaskRunError::Task(error)) => {
                        return Ok(InputRecheck::Refused {
                            error,
                            after_page: Some(fresh.page_label),
                        });
                    }
                    Err(failure) => return Err(failure),
                }
            },
            TaskInputRecheck::StableFrames { frames } => (frames, None),
            TaskInputRecheck::StillFrames {
                frames,
                region,
                max_distance_milli,
            } => (
                frames,
                Some(StillScreen {
                    region: region.map(|region| Rect {
                        x: region.x,
                        y: region.y,
                        width: region.width,
                        height: region.height,
                    }),
                    max_milli: max_distance_milli.unwrap_or(FRAME_CHANGE_MAX_MILLI),
                    anchor: None,
                }),
            ),
        };
        let unconfirmed = match still {
            None => ExecutionKernelCode::ContainedTaskInputStabilityUnconfirmed,
            Some(_) => ExecutionKernelCode::ContainedTaskInputStillUnconfirmed,
        };
        let task_deadline = timing.deadline();
        let interval = Duration::from_millis(self.control.capture_interval().milliseconds);
        // #385 P-k (performance model v1.4.2 §5.3): the stability wait's limits are budget time.
        let pace = timing.pace();
        let deadline = budget_observation_now(runtime, pace) + window;
        let mut held = 1_u32;
        let mut after_page = Some(decision.page_label.clone());
        // Workflow #411 B12: the frame-change digest of the latest frame, the step's own first.
        let mut previous = still
            .map(|still| still.digest(&decision.scene))
            .transpose()?;
        loop {
            let now = budget_observation_now(runtime, pace);
            if now >= deadline {
                return Ok(InputRecheck::Refused {
                    error: ContainedTaskError::valued(unconfirmed.code(), |outcome| {
                        outcome
                            .pack_operation_id(operation.id.as_str())
                            .timeout_ms(window)
                    }),
                    after_page,
                });
            }
            let task_left = task_deadline.saturating_duration_since(budget_now(runtime, pace));
            pause(
                runtime,
                TaskTimingBoundary::PageRecognitionWait,
                interval
                    .min(deadline.saturating_duration_since(now))
                    .min(task_left),
                timing,
            );
            if budget_now(runtime, pace) >= task_deadline {
                return Err(self
                    .task_timeout_error(
                        runtime,
                        TaskTimingStage::BeforeInput,
                        task_deadline,
                        None,
                        pace,
                    )
                    .into());
            }
            let (fresh, step_timing) =
                self.recheck_frame(runtime, pages, timing, window, retries)?;
            // Workflow #411 B12: whether the region changed by more than the threshold since the
            // frame before this one, whatever that frame showed.
            let mut moved = false;
            if let (Some(still), Some(previous)) = (still, previous.as_mut()) {
                let scene = match &fresh {
                    Ok(observation) => &observation.scene,
                    Err(scene) => scene,
                };
                let digest = still.digest(scene)?;
                moved = still.moved(previous, &digest)?;
                *previous = digest;
            }
            let Ok(fresh) = fresh else {
                held = 0;
                after_page = None;
                continue;
            };
            match operation.guard_outcome(
                &self.control,
                &fresh,
                &self.evaluator,
                runtime,
                Some(step_timing),
            ) {
                Ok((guard, target)) => {
                    // A frame that moved starts the count again: it is the first still frame.
                    held = if moved { 1 } else { held + 1 };
                    if held >= frames {
                        return Ok(InputRecheck::Held(Box::new(RecheckedInput {
                            observation: fresh,
                            timing: step_timing,
                            guard,
                            target,
                        })));
                    }
                    after_page = Some(fresh.page_label);
                }
                Err(failure) if sample_retry::is_timeout(&failure) => {
                    retries.retry(runtime, failure, window)?;
                    held = 0;
                }
                Err(ContainedTaskRunError::Task(error))
                    if error.code().as_str()
                        == ExecutionKernelCode::ContainedTaskGuardRefused.as_str() =>
                {
                    held = 0;
                    after_page = Some(fresh.page_label);
                }
                Err(ContainedTaskRunError::Task(error)) => {
                    return Ok(InputRecheck::Refused {
                        error,
                        after_page: Some(fresh.page_label),
                    });
                }
                Err(failure) => return Err(failure),
            }
        }
    }

    /// A fresh frame of an input recheck, made in a new window of `window` within the run's
    /// `timing`: recognized against every page of the package, or with `pages` against those only
    /// (a `linear_steps` step's page, Workflow #411 B12). A frame without a passing page returns
    /// its scene; a sampling timeout uses up another of `retries`.
    fn recheck_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        pages: Option<&[&str]>,
        timing: ContainedTaskTimingContext,
        window: Duration,
        retries: &mut SampleRetries,
    ) -> Result<FreshFrameObservation, ContainedTaskRunError<R::Error>> {
        let Some(pages) = pages else {
            return self.observe_fresh_frame(runtime, timing, window, retries);
        };
        loop {
            let step_timing =
                timing.with_deadline(budget_observation_now(runtime, timing.pace()) + window);
            match self.capture_frame_scene(
                runtime,
                None,
                None,
                step_timing,
                Some(PageCandidates::Ordered(pages)),
                None,
            ) {
                Ok(observed) => return Ok((observed, step_timing)),
                Err(failure) => retries.retry(runtime, failure, window)?,
            }
        }
    }

    /// The operation's observation window after its destination passed on `arrived`. Its frames
    /// are taken one `interval` apart and evaluated as confirmation frames are: an error page
    /// fails the step as during the confirmation; a frame on which no destination passed is
    /// offered to the shared interrupt pages, and a handled one extends the window by the time
    /// the handling took. `window_end`: another destination ends the window at once (the step
    /// arrived there); otherwise the window ends at its end on a frame that shows a destination,
    /// waiting up to `budget` (the step's confirmation budget) after its end for one, after which
    /// the step is unconfirmed. `stable`: the window ends on the frame that makes the declared
    /// number of consecutive frames of one destination; a window that ends first fails the run
    /// with `contained_task_observation_stability_unconfirmed`. A frame whose sampling timed out
    /// is observed again in a new window of `budget` (Workflow #386 SR-1), as `retries` allows.
    /// #385 P-k (performance model v1.4.2 §5.4 item 1): a window that ends that way, within the
    /// task's budget, starts the step's extra rounds (`rounds`) first, captures only: `stable`
    /// another window of `window_ms` from now, `window_end` another `budget` from now in which a
    /// frame that shows a destination ends it. ACT-4: a frame shows a destination only as the
    /// step's final state ([`Self::final_state`]). Workflow #407 LOAD-3 (§5): each frame is judged
    /// by the one judgement ([`Self::judge_frame`]) against the input's loading pages, and the
    /// window only suppresses: under `on` a transition frame is a frame of no destination, and no
    /// frame pauses the window or spends the allowance; its transitions are recorded.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn observe_window<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        operation: &TaskOperation,
        window: TaskObservationWindow,
        arrived: PageObservation,
        (interval, budget): (Duration, Duration),
        timing: ContainedTaskTimingContext,
        (retries, mut rounds, loading): (&mut SampleRetries, ExtraRounds, &mut LoadingAllowance),
    ) -> Result<PostconditionResolution, ContainedTaskRunError<R::Error>> {
        let task_deadline = timing.deadline();
        let consensus = !self.evaluator.pack().target_consensus.is_empty();
        // #385 P-k (performance model v1.4.2 §5.3): the window and its budget are budget time.
        let pace = timing.pace();
        let started = budget_observation_now(runtime, pace);
        let mut end = started + Duration::from_millis(window.window_ms());
        // #411 A15: the page the last frame matched, none when it matched no page.
        let mut last_frame_page = Some(arrived.page_label.clone());
        let mut current = arrived;
        // Whether the latest frame showed a destination (`current`), and on how many consecutive
        // frames `current`'s page passed.
        let mut latest = true;
        let mut held = 1_u32;
        loop {
            let now = budget_observation_now(runtime, pace);
            let limit = match window {
                TaskObservationWindow::Stable { frames, window_ms } => {
                    if held >= frames {
                        return Ok(PostconditionResolution::Reached(current));
                    }
                    if now >= end && rounds.another(runtime, Some((pace, task_deadline))) {
                        end = now + Duration::from_millis(window_ms);
                    }
                    if now >= end {
                        return Err(ContainedTaskError::valued(
                            ExecutionKernelCode::ContainedTaskObservationStabilityUnconfirmed
                                .code(),
                            |outcome| {
                                outcome
                                    .pack_operation_id(operation.id.as_str())
                                    .timeout_ms(window_ms)
                            },
                        )
                        .into());
                    }
                    end
                }
                TaskObservationWindow::WindowEnd { .. } => {
                    if now >= end && latest {
                        return Ok(PostconditionResolution::Reached(current));
                    }
                    if now >= end + budget && rounds.another(runtime, Some((pace, task_deadline))) {
                        end = now;
                    }
                    let limit = end + budget;
                    if now >= limit {
                        let observed_ms = |at: Instant| {
                            u64::try_from(at.saturating_duration_since(started).as_millis())
                                .unwrap_or(u64::MAX)
                        };
                        return Ok(PostconditionResolution::Failed {
                            observation: None,
                            last_frame_page,
                            hit_error_page: false,
                            timing_failure: Some(TaskTimingFailure {
                                scope: TaskTimingScope::Postcondition,
                                stage: TaskTimingStage::Postcondition,
                                elapsed_ms: observed_ms(now),
                                limit_ms: observed_ms(limit),
                                required_delay_ms: None,
                            }),
                            still_limit: None,
                            loading_limit: None,
                            // Workflow #469 K2 fix round 2: the window opened on its destination.
                            destination_reached: true,
                        });
                    }
                    limit
                }
            };
            let task_left = task_deadline.saturating_duration_since(budget_now(runtime, pace));
            pause(
                runtime,
                TaskTimingBoundary::PostconditionWait,
                interval
                    .min(limit.saturating_duration_since(now))
                    .min(task_left),
                timing,
            );
            if budget_now(runtime, pace) >= task_deadline {
                return Err(self
                    .task_timeout_error(
                        runtime,
                        TaskTimingStage::Postcondition,
                        task_deadline,
                        None,
                        pace,
                    )
                    .with_timing_check_position(TaskTimingCheckPosition::PostconditionBeforeCapture)
                    .into());
            }
            let frame_timing = if consensus {
                timing.with_deadline(budget_observation_now(runtime, pace) + budget)
            } else {
                timing
            };
            let observed =
                match self.capture_page_loading(runtime, ocr_collector, frame_timing, loading) {
                    Ok(observed) => observed,
                    Err(observation) => {
                        retries.retry(runtime, observation.into(), budget)?;
                        latest = false;
                        held = 0;
                        continue;
                    }
                };
            if budget_now(runtime, pace) >= task_deadline {
                return Err(self
                    .task_timeout_error(
                        runtime,
                        TaskTimingStage::Postcondition,
                        task_deadline,
                        None,
                        pace,
                    )
                    .with_timing_check_position(TaskTimingCheckPosition::PostconditionAfterCapture)
                    .into());
            }
            // LOAD-3 (§3.1): the one judgement; ACT-4: a destination page that is not the step's
            // final state, or that a transition frame suppresses, is a frame of no destination.
            let judged = self.judge_frame(
                runtime,
                Some(operation),
                observed.as_ref().ok(),
                loading,
                timing,
            )?;
            let page = observed
                .as_ref()
                .ok()
                .map(|observation| observation.page_label.clone());
            if judged.row == FrameRow::Conflict {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskRecognitionConflict.code(),
                    page.unwrap_or_default(),
                )
                .into());
            }
            let frame_at = budget_now(runtime, pace);
            loading.watch(
                runtime,
                &self.control.game,
                LoadingFrame {
                    transition: judged.transition,
                    page: page.as_deref(),
                    now: frame_at,
                    previous: frame_at,
                },
            )?;
            let scene = match observed {
                Ok(observation) => {
                    last_frame_page = Some(observation.page_label.clone());
                    if judged.row == FrameRow::ErrorPage {
                        return Ok(PostconditionResolution::Failed {
                            observation: Some(observation),
                            last_frame_page,
                            hit_error_page: true,
                            timing_failure: None,
                            still_limit: None,
                            loading_limit: None,
                            destination_reached: false,
                        });
                    }
                    if judged.row == FrameRow::Reached {
                        latest = true;
                        if observation.page_label == current.page_label {
                            held += 1;
                        } else if matches!(window, TaskObservationWindow::WindowEnd { .. }) {
                            return Ok(PostconditionResolution::Reached(observation));
                        } else {
                            held = 1;
                        }
                        current = observation;
                        continue;
                    }
                    observation.scene
                }
                Err(scene) => {
                    last_frame_page = None;
                    scene
                }
            };
            latest = false;
            held = 0;
            if let Some(paused) = self.offer_shared_interrupt(runtime, &scene)? {
                end += pace.budget_span(paused);
            }
        }
    }
}

/// A wait of `duration` between two frames, recorded at `boundary`. #385 P-k: it lasts
/// `duration × f / 1000` at the factor of `timing`'s budget clock.
fn pause<R: ContainedTaskRuntime>(
    runtime: &mut R,
    boundary: TaskTimingBoundary,
    duration: Duration,
    timing: ContainedTaskTimingContext,
) {
    let identity = runtime.task_boundary_identity(boundary);
    let started = runtime.monotonic_now();
    runtime.pause(timing.pace().wall_span(duration));
    let ended = runtime.monotonic_now();
    runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
        boundary,
        identity,
        context: timing,
        started,
        ended,
        succeeded: true,
    });
}
