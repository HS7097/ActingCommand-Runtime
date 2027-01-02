// SPDX-License-Identifier: AGPL-3.0-only

//! The sources a scan session reads (Workflow #308 slice SEL-L3): a select step's runtime, and
//! a saved frame sequence replayed through the same path (`dry_run_scan`).
//!
//! Every capture goes through the kernel's capture path without the OCR collector, so it is
//! recorded as every capture is and feeds neither post-admission OCR nor stability sampling
//! (S0 §2.3). Every capture must be the step's page with the dispatched frame's geometry. A
//! viewport is the step's guard on the latest frame, the layout's projection and the declared
//! start and end checks. A drag is a `task.effect_intent` of the select step, sampled between
//! random points of its two rectangles with the step's action seed and the drag's index, bound
//! to the latest frame, and then the input; it records no `task.effect_completed`. Slice SEL-L3b
//! adds two moves, recorded the same way: the drag with a pause and a brake
//! (`single_touch_drag_with_pause_and_brake_v1`) and the page flip, a tap sampled in its
//! rectangle; and the page checks of page-order evidence, judged on the latest frame. Workflow #500
//! SEEK: a select step's session pins the page its scan seeks from the same facts it evaluates
//! with, which then hold the variable's rows too; a replayed seek takes its flips, either way, from
//! the sequence's next frames, as an advance does, and (`package` revision 42) its drags within the
//! sought page, either way, too. REDRAG-FAR: a forward drag the session marks as made right after a
//! forward viewport that repeated the one before it is sampled with its press in the part of its
//! `from` rectangle away from the press of the forward drag sent before it ([`far_part`]), and its
//! effect intent names that part; a replay draws it so too.

use super::select::not_a_member;
use super::{
    ScanDeclaration, ScanDrag, ScanDragMotion, ScanDryRun, ScanDryRunDecided, ScanInput,
    ScanNameRead, ScanReadInstance, ScanReading, ScanSession, ScanSource, bound_inputs, u32_of,
};
use crate::codes::{ExecutionKernelCode, ExecutionKernelLocation};
use crate::contained_task::RunTables;
use crate::contained_task::list_reading::{ListReadingDryRun, not_a_list_reading};
use crate::contained_task::selection::{
    ProjectionNeed, check_policy_override, on_empty_mode_refusal,
};
use crate::contained_task::{
    ClickRect, ContainedTaskBoundaryTiming, ContainedTaskError, ContainedTaskGuardOutcome,
    ContainedTaskRunError, ContainedTaskRuntime, ContainedTaskTimingContext, ContainedTaskTrace,
    PageObservation, PointDraw, PreparedContainedTask, TaskOperation, budget_observation_now,
    drawn_tap, pace_pause, runtime_touch_choice, sample_geometry_matches,
    sampled_drag_with_pause_and_brake, sampled_swipe,
};
use crate::{InputFrameContext, ObservedFrame};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::{
    CandidateRect, DisplayMapKind, InputAction, InputSamplingEvidence, InstanceFactSnapshot,
    TaskSelectionBlocking, TaskTimingBoundary, TaskTimingBudgetOrigin,
};
use actingcommand_device::Frame;
use actingcommand_recognition::color_digest::{ColorDigest, ColorDigestGrid};
use actingcommand_recognition::{Rect, Scene};
use actingcommand_recognition_pack::{
    CandidateLayout, CandidateNameMark, RecognitionPackCode, RecognitionPackLocation, TargetSearch,
};
use actingcommand_selection_policy::{SelectionFactSnapshot, SelectionOutcome, SelectionPolicy};
use std::time::{Duration, Instant, SystemTime};

const SELECT_INVALID: ExecutionKernelCode = ExecutionKernelCode::ContainedTaskSelectInvalid;

/// The action seed of one drag of an attempt: the step's seed mixed with the drag's index
/// (SplitMix64), so every drag samples its own points and a replay samples the same ones.
pub(super) fn drag_seed(seed: u64, index: u32) -> u64 {
    let mut value = seed ^ (u64::from(index) + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// REDRAG-FAR (`contracts/selection-graph.md`, "Declaration", `advance`): the part of the press box
/// `from` that a forward drag made right after a forward viewport that repeated the one before it
/// presses in, given `previous`, the press of the forward drag sent before it: along each axis
/// apart, the run of `from` that [`far_run`] keeps. It lies in `from`, its width and height are at
/// least 1 px wherever `from`'s are, and along each axis at least 3 px long every pixel of it lies
/// at least a third of that length (rounded up) from `previous`.
pub(super) fn far_part(from: ClickRect, previous: (i32, i32)) -> ClickRect {
    let (x, width) = far_run(from.x, from.width, previous.0);
    let (y, height) = far_run(from.y, from.height, previous.1);
    ClickRect {
        x,
        y,
        width,
        height,
    }
}

/// REDRAG-FAR: along one axis, the run of the `length` pixels from `start` that [`far_part`] keeps,
/// away from the previous press at `previous`, as `(start, length)`. A box shorter than 3 px keeps
/// its whole length. Otherwise, with `q = ⌈length / 3⌉`, the box's pixels at least `q` from
/// `previous` form two runs, those at or before `previous − q` and those at or after
/// `previous + q`, either of them possibly empty; the longer is kept, the one of the lower
/// coordinates when they are as long. A previous press inside the box always leaves one of at least
/// 1 px; should both be empty, the whole length is kept.
pub(super) fn far_run(start: i32, length: i32, previous: i32) -> (i32, i32) {
    if length < 3 {
        return (start, length);
    }
    let first = i64::from(start);
    let last = first + i64::from(length) - 1;
    let reach = i64::from(length.unsigned_abs().div_ceil(3));
    let press = i64::from(previous);
    // At or before `previous − q`, and at or after `previous + q`, each within the box.
    let low = (last.min(press - reach) - first + 1).max(0);
    let high_start = first.max(press + reach);
    let high = (last - high_start + 1).max(0);
    let (run_start, run_length) = if low > 0 && low >= high {
        (first, low)
    } else if high > 0 {
        (high_start, high)
    } else {
        return (start, length);
    };
    match (i32::try_from(run_start), i32::try_from(run_length)) {
        (Ok(run_start), Ok(run_length)) => (run_start, run_length),
        _ => (start, length),
    }
}

/// REDRAG-FAR: the input `drag` is drawn as. A forward drag made right after a forward viewport that
/// repeated the one before it (`ScanDrag::after_repeat`) presses in [`far_part`] of its `from` box
/// away from `previous`, the press of the forward drag the source sent before it; its `to` box, its
/// duration, pause and brake are as declared. Every other move is drawn as declared, and so is that
/// drag when the source sent no forward drag before it.
pub(super) fn drawn_input(drag: &ScanDrag, previous: Option<(i32, i32)>) -> ScanInput {
    let Some(previous) = previous.filter(|_| drag.after_repeat) else {
        return drag.input;
    };
    match drag.input {
        ScanInput::Drag {
            from,
            to,
            duration_ms,
        } => ScanInput::Drag {
            from: far_part(from, previous),
            to,
            duration_ms,
        },
        ScanInput::HeldDrag {
            from,
            to,
            duration_ms,
            pause,
            brake,
        } => ScanInput::HeldDrag {
            from: far_part(from, previous),
            to,
            duration_ms,
            pause,
            brake,
        },
        ScanInput::Tap { .. } => drag.input,
    }
}

/// REDRAG-FAR: the press of `action` when `drag` is a forward drag (`Advance` drawn as a drag),
/// which the forward drag after a forward viewport that repeated the one before it presses away
/// from; `None` for every other move.
pub(super) fn forward_press_of(drag: &ScanDrag, action: &InputAction) -> Option<(i32, i32)> {
    if drag.motion != ScanDragMotion::Advance {
        return None;
    }
    match action {
        InputAction::Swipe { x1, y1, .. }
        | InputAction::SingleTouchDragWithPauseAndBrakeV1 { x1, y1, .. } => Some((*x1, *y1)),
        _ => None,
    }
}

/// A select step's runtime as a scan source. `replay` marks a saved frame sequence: it holds
/// only the frames of forward advances, so a reverse move cannot be replayed, and it does not
/// wait between captures.
pub(in crate::contained_task) struct RuntimeScanSource<'s, R: ContainedTaskRuntime> {
    task: &'s PreparedContainedTask,
    runtime: &'s mut R,
    operation: &'s TaskOperation,
    scan: &'s ScanDeclaration,
    layout: &'s CandidateLayout,
    step_index: u32,
    timing: ContainedTaskTimingContext,
    /// #385 P-k: the session's start, a budget instant of `timing`'s budget clock.
    started: Instant,
    /// The scan's deadline on the observation clock: candidate sampling stops at it. #385 P-k:
    /// a budget instant.
    deadline: Instant,
    /// The step's dispatched frame F1.
    first: &'s PageObservation,
    latest: Option<PageObservation>,
    /// The guard outcome of the latest viewport, which every drag from it carries.
    guard: Option<ContainedTaskGuardOutcome>,
    /// The guard was judged on the latest frame (SEL-L4b: `Confirm` judges it before the
    /// viewport reads the frame).
    guarded: bool,
    /// The step's draw (Workflow #406 T12: its seed and touch keys); each drag mixes its index
    /// into the seed.
    draw: PointDraw,
    replay: bool,
    /// Workflow #428 S168-4: the session reads a list; the frame its end check passed on is
    /// recorded as `ListReadingFrame` and kept in `end_captured_at`.
    list_reading: bool,
    end_captured_at: Option<SystemTime>,
    /// Workflow #503 LIST-A: the list reading declares `others: pass_over`, so each viewport asks
    /// the identity mapping's mark of every instance (`CandidateLayout::name_mark`).
    pass_over: bool,
    /// Workflow #503 LIST-A3: the dry run of a list reading keeps each instance's read of its
    /// name, its mark and the mapping's reading of each sample (`CandidateLayout::name_readings`);
    /// a run keeps none.
    keep_names: bool,
    /// REDRAG-FAR: the press of the latest forward drag (`Advance`) whose input was sent, which the
    /// forward drag after a forward viewport that repeated the one before it presses away from.
    forward_press: Option<(i32, i32)>,
    /// SCAN-MEASURED: the longest projection of a viewport this source has read, on the budget
    /// clock, which the need of every later viewport of a select's scan is taken from
    /// ([`ProjectionNeed::Measured`]); measured only while the step's pacing hands a margin.
    longest_projection: Option<Duration>,
}

impl<'s, R: ContainedTaskRuntime> RuntimeScanSource<'s, R> {
    /// Workflow #428 S168-4: the source of a `read_list` step, which records the frame its end
    /// check passed on. Workflow #503 LIST-A: with `pass_over`, each of its viewports marks the
    /// instances the identity mapping marks none of the wanted keys. Workflow #503 LIST-A3: with
    /// `keep_names` (the dry run only), each of its viewports keeps every instance's read of its
    /// name.
    pub(in crate::contained_task) fn reading_list(
        mut self,
        pass_over: bool,
        keep_names: bool,
    ) -> Self {
        self.list_reading = true;
        self.pass_over = pass_over;
        self.keep_names = keep_names;
        self
    }

    /// Workflow #482 K1-S1: the source of a select step that declares `others: pass_over`
    /// (`pass_over`), each of whose viewports marks the instances the identity mapping marks none
    /// of the step's keys, as a list reading's that passes over marks them; nothing changes for
    /// any other step.
    pub(in crate::contained_task) fn marking_names(mut self, pass_over: bool) -> Self {
        self.pass_over = pass_over;
        self
    }

    /// Workflow #428 S168-4: the device capture time of the frame a list reading's end check
    /// passed on, once it passed.
    pub(in crate::contained_task) const fn end_captured_at(&self) -> Option<SystemTime> {
        self.end_captured_at
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::contained_task) fn new(
        task: &'s PreparedContainedTask,
        runtime: &'s mut R,
        operation: &'s TaskOperation,
        scan: &'s ScanDeclaration,
        layout: &'s CandidateLayout,
        first: &'s PageObservation,
        (step_index, timing, deadline, draw): (u32, ContainedTaskTimingContext, Instant, PointDraw),
        replay: bool,
    ) -> Self {
        let started = budget_observation_now(runtime, timing.pace());
        Self {
            task,
            runtime,
            operation,
            scan,
            layout,
            step_index,
            timing,
            started,
            deadline,
            first,
            latest: None,
            guard: None,
            guarded: false,
            draw,
            replay,
            list_reading: false,
            end_captured_at: None,
            pass_over: false,
            keep_names: false,
            forward_press: None,
            longest_projection: None,
        }
    }

    /// The step's guard on the latest frame, judged once per frame.
    fn judge_guard(&mut self) -> Result<(), ContainedTaskRunError<R::Error>> {
        if self.guarded {
            return Ok(());
        }
        let observation = self.latest.as_ref().unwrap_or(self.first);
        let (guard, _) = self.operation.guard_outcome(
            &self.task.control,
            observation,
            &self.task.evaluator,
            &mut *self.runtime,
            Some(self.timing),
        )?;
        self.guard = Some(guard);
        self.guarded = true;
        Ok(())
    }

    /// The latest frame and its guard outcome (SEL-L4b): after a confirmed scan select, F2 and
    /// the guard outcome its selecting tap carries.
    pub(in crate::contained_task) fn into_parts(
        self,
    ) -> (Option<PageObservation>, Option<ContainedTaskGuardOutcome>) {
        (self.latest, self.guard)
    }

    /// The instance rectangles of a scene: every accepted anchor match moved by the layout's
    /// `instance_rect` (anchor matching only, no features). Since 0.12.206 through the enumeration
    /// the projection numbers (`SceneEvaluation::evaluate_layout_anchor`), so that a match the
    /// layout's `instance_suppress_iou_milli` takes out, on one capture and not on the next, does
    /// not keep the list from settling.
    fn anchors(&self, scene: &Scene) -> Result<Vec<CandidateRect>, ContainedTaskError> {
        let invalid = || {
            ContainedTaskError::with_detail(
                SELECT_INVALID.code(),
                format!("layout={} scan=not_repeated_anchor", self.layout.id),
            )
        };
        let (Some(anchor), Some(instance_rect)) =
            (self.layout.anchor.as_deref(), self.layout.instance_rect)
        else {
            return Err(invalid());
        };
        let (search, _) = self
            .task
            .evaluator
            .scene_context(scene)
            .evaluate_layout_anchor(self.layout, anchor)
            .map_err(|error| {
                ContainedTaskError::with_detail(
                    SharedCode::ContainedTaskRecognitionFailed.code(),
                    error.to_string(),
                )
            })?;
        match search {
            TargetSearch::Complete(matches) => matches
                .iter()
                .map(|matched| {
                    match (
                        matched.x.checked_add(instance_rect.x),
                        matched.y.checked_add(instance_rect.y),
                    ) {
                        (Some(x), Some(y)) => Ok(CandidateRect {
                            x,
                            y,
                            width: instance_rect.width,
                            height: instance_rect.height,
                        }),
                        _ => Err(invalid()),
                    }
                })
                .collect(),
            TargetSearch::Incomplete { found, timeout_ms } => {
                let count = u64::try_from(found).unwrap_or(u64::MAX);
                Err(ContainedTaskError::valued(
                    RecognitionPackCode::CandidateSearchIncomplete.code(),
                    |outcome| {
                        outcome
                            .stage(RecognitionPackLocation::CandidateSearchRepeatedAnchor)
                            .timeout_ms(timeout_ms)
                            .count(count)
                    },
                ))
            }
        }
    }

    /// The signature of the instance at `rect` (S0 §2.1): the color digest of the declared
    /// rectangle relative to the anchor match; `None` when it does not lie in the frame.
    fn signature(&self, scene: &Scene, rect: CandidateRect) -> Option<ColorDigest> {
        let instance_rect = self.layout.instance_rect?;
        let signature = self.scan.track.signature;
        let x = rect
            .x
            .checked_sub(instance_rect.x)?
            .checked_add(signature.rect.x)?;
        let y = rect
            .y
            .checked_sub(instance_rect.y)?
            .checked_add(signature.rect.y)?;
        let grid = ColorDigestGrid::new(signature.columns, signature.rows).ok()?;
        ColorDigest::compute(
            scene,
            Rect {
                x,
                y,
                width: signature.rect.width,
                height: signature.rect.height,
            },
            grid,
        )
        .ok()
    }

    /// Whether the declared check target passes on `scene`.
    fn check(&self, scene: &Scene, target_id: &str) -> Result<bool, ContainedTaskError> {
        self.task
            .evaluator
            .evaluate_target(scene, target_id)
            .map(|evaluation| evaluation.passed)
            .map_err(|error| {
                ContainedTaskError::with_detail(
                    SharedCode::ContainedTaskRecognitionFailed.code(),
                    error.to_string(),
                )
            })
    }
}

impl<R: ContainedTaskRuntime> ScanSource for RuntimeScanSource<'_, R> {
    type Error = R::Error;

    /// #385 P-k (performance model v1.4.2 §5.3): the session's budget time, so its bound and
    /// its settle timeouts are compared on the run's budget clock.
    fn elapsed(&mut self) -> Duration {
        budget_observation_now(&mut *self.runtime, self.timing.pace())
            .saturating_duration_since(self.started)
    }

    fn dispatched(&mut self) -> Result<Vec<CandidateRect>, ContainedTaskRunError<R::Error>> {
        Ok(self.anchors(&self.first.scene)?)
    }

    fn capture(
        &mut self,
        interval: Duration,
    ) -> Result<Vec<CandidateRect>, ContainedTaskRunError<R::Error>> {
        if !self.replay {
            let boundary = TaskTimingBoundary::PageRecognitionWait;
            let identity = self.runtime.task_boundary_identity(boundary);
            let started = self.runtime.monotonic_now();
            // The wait never runs past the scan's deadline; the session fails at it. #385 P-k:
            // the time left is budget time, and the wait lasts it × f.
            let pace = self.timing.pace();
            let left = self
                .deadline
                .saturating_duration_since(budget_observation_now(&mut *self.runtime, pace));
            pace_pause(&mut *self.runtime, pace, interval.min(left));
            let ended = self.runtime.monotonic_now();
            self.runtime
                .observe_task_boundary(ContainedTaskBoundaryTiming {
                    boundary,
                    identity,
                    context: self.timing,
                    started,
                    ended,
                    succeeded: true,
                });
        }
        let observation = match self.task.capture_frame(
            &mut *self.runtime,
            None,
            None,
            self.timing,
            None,
            None,
        )? {
            Some(observation)
                if crate::page_anchor_matches(
                    &self.task.control.game,
                    &observation.page_label,
                    &self.operation.from,
                ) =>
            {
                observation
            }
            other => {
                let observed =
                    other.map_or_else(|| "<unrecognized>".to_owned(), |frame| frame.page_label);
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::SelectionPageChanged.code(),
                    format!(
                        "operation={} from={} observed_page={observed}",
                        self.operation.id, self.operation.from
                    ),
                )
                .into());
            }
        };
        if observation.scene.width() != self.first.scene.width()
            || observation.scene.height() != self.first.scene.height()
            || !sample_geometry_matches(&self.first.input_context, &observation.input_context)
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::CandidateSamplePageOrGeometryChanged.code(),
            )
            .into());
        }
        let anchors = self.anchors(&observation.scene)?;
        self.latest = Some(observation);
        self.guarded = false;
        Ok(anchors)
    }

    fn guard(&mut self) -> Result<(), ContainedTaskRunError<R::Error>> {
        self.judge_guard()
    }

    fn viewport(&mut self) -> Result<ScanReading, ContainedTaskRunError<R::Error>> {
        self.judge_guard()?;
        let observation = self.latest.as_ref().unwrap_or(self.first);
        // SCAN-MEASURED (`contracts/business-identity-consensus.md`, the select step's budget):
        // a select's scan whose step's pacing hands a margin checks its first read viewport
        // against the layout's declared worst need, and every later one against the longest
        // projection it has measured times that margin, where that is less. A list reading, and a
        // step without a margin, check every viewport against the declared worst need and
        // measure nothing.
        let margin = self
            .timing
            .scan_margin_milli()
            .filter(|_| !self.list_reading);
        let need = match (margin, self.longest_projection) {
            (Some(margin_milli), Some(longest)) => ProjectionNeed::Measured {
                longest,
                margin_milli,
            },
            _ => ProjectionNeed::Declared,
        };
        let pace = self.timing.pace();
        let started = margin.map(|_| budget_observation_now(&mut *self.runtime, pace));
        // Workflow #503 LIST-B: with what the identity mapping judged of a layout's picture pool
        // beside the projection, which the mark below takes and which nothing keeps past this
        // viewport but a dry run's reads.
        let taken = self.task.project_transaction_needing(
            &mut *self.runtime,
            self.operation,
            observation,
            self.layout,
            (self.timing, self.deadline, need),
        )?;
        if let Some(started) = started {
            let spent =
                budget_observation_now(&mut *self.runtime, pace).saturating_duration_since(started);
            self.longest_projection = Some(
                self.longest_projection
                    .map_or(spent, |longest| longest.max(spent)),
            );
        }
        let (projection, judged) = (taken.projection, taken.judged);
        let start_check = self.check(&observation.scene, &self.scan.start.check)?;
        // Workflow #463 K-c: a scan that declares no end never passes an end check.
        let end_check = match &self.scan.end {
            Some(end) => self.check(&observation.scene, &end.check)?,
            None => false,
        };
        let identity_feature = self.scan.identity_feature.as_str();
        let instances = projection
            .candidates()
            .iter()
            .map(|candidate| {
                // Workflow #503 LIST-A: the mapping's mark, asked only by a list that passes over
                // and (Workflow #503 LIST-A3) by a list reading's dry run, which keeps it.
                let mark = (self.pass_over || self.keep_names).then(|| {
                    self.layout
                        .name_mark(&projection, &judged, &candidate.id, identity_feature)
                });
                ScanReadInstance {
                    rect: candidate.rect,
                    signature: self.signature(&observation.scene, candidate.rect),
                    actionable: candidate.actionable,
                    features: candidate.features.clone(),
                    passed_over: self.pass_over && mark == Some(CandidateNameMark::NoneOfTheKeys),
                    name_read: mark.filter(|_| self.keep_names).map(|mark| ScanNameRead {
                        mark,
                        samples: self.layout.name_readings(
                            &projection,
                            &candidate.id,
                            identity_feature,
                        ),
                        pictures: judged.samples(&candidate.id, identity_feature).to_vec(),
                    }),
                }
            })
            .collect();
        let frame_id = observation
            .input_context
            .as_ref()
            .map(|context| context.reference().frame_id);
        Ok(ScanReading {
            instances,
            start_check,
            end_check,
            frame_id,
            suppressed_instances: judged.suppressed_instances().map(u32_of),
        })
    }

    fn drag(&mut self, drag: ScanDrag) -> Result<(), ContainedTaskRunError<R::Error>> {
        // Workflow #500 SEEK: a seek's flips, either way, take the sequence's next frames, as an
        // advance does: the sequence is the captures of the run it replays, in order. `package`
        // revision 42: so do its drags within the sought page, either way.
        if self.replay
            && !matches!(
                drag.motion,
                ScanDragMotion::Advance
                    | ScanDragMotion::Seek { .. }
                    | ScanDragMotion::WithinPage { .. }
            )
        {
            let stage = match drag.motion {
                ScanDragMotion::Rewind => ExecutionKernelLocation::SelectScanStart,
                ScanDragMotion::Return { .. } => ExecutionKernelLocation::SelectReturn,
                ScanDragMotion::Advance
                | ScanDragMotion::Corrective
                | ScanDragMotion::Seek { .. }
                | ScanDragMotion::WithinPage { .. } => ExecutionKernelLocation::SelectScanAlign,
            };
            return Err(ContainedTaskError::valued(
                ExecutionKernelCode::SelectionScanReplayFrameMissing.code(),
                |outcome| outcome.stage(stage),
            )
            .into());
        }
        let resolution = &self.task.control.resolution;
        let draw = self.draw.with_seed(
            self.draw
                .action_seed
                .map(|seed| drag_seed(seed, drag.index)),
        );
        // Workflow #522 S4e (`contracts/display-adapter.md` section 8, "Scans"; the coordinator's
        // rulings of 12-20 on anchored scans, items 2 and 6): on a translation a drag of a scan
        // whose layout declares its anchor follows it, so every sampling region of the drag carries
        // it (`ledger` 17's member) and the host sends it, and the task evidence pairs it, in that
        // anchor's zones. Fix round 1 (items 11 and 13): so does a page flip's tap, its box the
        // scan's own. Without one, and under every other map, as before, byte for byte.
        let anchor = self
            .layout
            .display_anchor
            .filter(|_| self.first.display_map.kind() == DisplayMapKind::Translate);
        let anchored = |sampling: Option<InputSamplingEvidence>| {
            sampling.map(|sampling| sampling.with_display_anchor(anchor))
        };
        // REDRAG-FAR: a forward drag after a forward viewport that did not move presses away from
        // the forward drag before it; its sampling evidence names the part it pressed in.
        let (action, sampling) = match drawn_input(&drag, self.forward_press) {
            ScanInput::Drag {
                from,
                to,
                duration_ms,
            } => {
                from.validate(resolution)?;
                to.validate(resolution)?;
                let (action, sampling) = sampled_swipe(from, to, duration_ms, draw)?;
                (action, anchored(sampling))
            }
            ScanInput::HeldDrag {
                from,
                to,
                duration_ms,
                pause,
                brake,
            } => {
                from.validate(resolution)?;
                to.validate(resolution)?;
                // `package` revision 52 (the coordinator's work order of 12-20): the pause this
                // drag holds, drawn from its own seed as its points are; the action, which its
                // effect intent records and its input sends, carries the number drawn.
                let (action, sampling) = sampled_drag_with_pause_and_brake(
                    (from, to, duration_ms),
                    pause.drawn(draw.action_seed),
                    brake.map(|brake| (brake.displacement, brake.duration_ms)),
                    draw,
                )?;
                // The brake's end follows from the drag's end; it lies on the screen too, and
                // the action keeps its contract.
                if let InputAction::SingleTouchDragWithPauseAndBrakeV1 { x3, y3, .. } = &action {
                    resolution.validate_point(*x3, *y3)?;
                }
                action.validate().map_err(|_| {
                    ContainedTaskError::with_detail(
                        SELECT_INVALID.code(),
                        format!(
                            "operation={} scan drag=pause_and_brake_invalid",
                            self.operation.id
                        ),
                    )
                })?;
                (action, anchored(sampling))
            }
            ScanInput::Tap { rect } => {
                rect.validate(resolution)?;
                let (action, sampling) = drawn_tap::<R::Error>(
                    rect,
                    draw,
                    &mut runtime_touch_choice(&mut *self.runtime),
                )?;
                (action, anchored(sampling))
            }
        };
        let press = forward_press_of(&drag, &action);
        let guard = self.guard.clone().ok_or_else(|| {
            ContainedTaskError::with_detail(
                SELECT_INVALID.code(),
                format!(
                    "operation={} scan drag before a viewport",
                    self.operation.id
                ),
            )
        })?;
        let input_context = self
            .latest
            .as_ref()
            .unwrap_or(self.first)
            .input_context
            .clone();
        self.runtime
            .record(ContainedTaskTrace::EffectIntent {
                step_index: self.step_index,
                operation_label: self.operation.id.clone(),
                action: action.clone(),
                sampling,
                guard,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        self.runtime
            .input(action, input_context)
            .map_err(ContainedTaskRunError::operation::<R>)?;
        // REDRAG-FAR: the press of a forward drag, kept once its input was sent.
        if press.is_some() {
            self.forward_press = press;
        }
        Ok(())
    }

    fn page_checks(
        &mut self,
        checks: &[String],
    ) -> Result<Vec<u32>, ContainedTaskRunError<R::Error>> {
        let observation = self.latest.as_ref().unwrap_or(self.first);
        let mut passed = Vec::new();
        for (index, check) in checks.iter().enumerate() {
            if self.check(&observation.scene, check)? {
                passed.push(u32_of(index));
            }
        }
        Ok(passed)
    }

    /// Workflow #428 S168-4: a list reading's end check passed on the frame captured last; the
    /// host binds that frame for the list's evidence (`ListReadingFrame`).
    fn end_passed(&mut self) -> Result<(), ContainedTaskRunError<R::Error>> {
        if !self.list_reading {
            return Ok(());
        }
        let captured_at = self.latest.as_ref().unwrap_or(self.first).captured_at;
        self.runtime
            .record(ContainedTaskTrace::ListReadingFrame { captured_at })
            .map_err(ContainedTaskRunError::Boundary)?;
        self.end_captured_at = Some(captured_at);
        Ok(())
    }
}

/// A saved frame sequence as a runtime: every capture takes the next frame, every input and
/// record is accepted, and a capture past the last frame fails
/// `selection_scan_replay_frame_missing`.
struct ReplayRuntime {
    frames: std::vec::IntoIter<Frame>,
    /// Workflow #357 DB-2: the tables the replay was given.
    tables: RunTables,
}

impl ContainedTaskRuntime for ReplayRuntime {
    type Error = ContainedTaskError;

    fn capture(&mut self) -> Result<ObservedFrame, ContainedTaskError> {
        self.frames.next().map(ObservedFrame::from).ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::SelectionScanReplayFrameMissing.code())
        })
    }

    fn input(
        &mut self,
        _action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), ContainedTaskError> {
        Ok(())
    }

    fn record(&mut self, _trace: ContainedTaskTrace) -> Result<(), ContainedTaskError> {
        Ok(())
    }

    fn standard_pack_table(
        &mut self,
        path: &str,
    ) -> Option<std::sync::Arc<actingcommand_selection_policy::LoadedTable>> {
        self.tables.table(path)
    }
}

/// The task error of a replayed scan: the runtime's own errors are the replay's.
fn replay_error(error: ContainedTaskRunError<ContainedTaskError>) -> ContainedTaskError {
    match error {
        ContainedTaskRunError::Task(error)
        | ContainedTaskRunError::Boundary(error)
        | ContainedTaskRunError::NonfatalOperation(error) => error,
    }
}

/// One scan select evaluated offline over a saved frame sequence (Workflow #308 SEL-L3, S0 §1.1
/// and §6 row L3): the frames are the step's dispatched frame and then every capture the scan
/// takes, in order, as a forward run records them. The session runs as online up to `Decide`'s
/// coverage checks, with `facts` at `now_unix_ms` and the step's sealed policy. A scan that
/// needs a frame the sequence does not hold (a corrective or a rewind, which move backward, or
/// a capture past the last frame) fails `selection_scan_replay_frame_missing`; it never passes.
pub fn dry_run_scan(
    task: &PreparedContainedTask,
    operation_id: &str,
    scan: &ScanDeclaration,
    frames: Vec<Frame>,
    facts: &SelectionFactSnapshot,
    now_unix_ms: u64,
) -> Result<ScanDryRun, ContainedTaskError> {
    dry_run_scan_with_tables(
        task,
        operation_id,
        scan,
        frames,
        facts,
        now_unix_ms,
        RunTables::default(),
    )
}

/// Workflow #357 DB-2 (TB7): [`dry_run_scan`] answering for shared tables from `tables`, as an
/// offline runtime answers from the dry run's root.
#[allow(clippy::too_many_arguments)]
pub fn dry_run_scan_with_tables(
    task: &PreparedContainedTask,
    operation_id: &str,
    scan: &ScanDeclaration,
    frames: Vec<Frame>,
    facts: &SelectionFactSnapshot,
    now_unix_ms: u64,
    tables: RunTables,
) -> Result<ScanDryRun, ContainedTaskError> {
    let mut runtime = ReplayRuntime {
        frames: frames.into_iter(),
        tables,
    };
    run_scan(
        task,
        &mut runtime,
        (operation_id, scan),
        (facts, now_unix_ms),
        true,
    )
    .map_err(replay_error)
}

/// Workflow #308 SEL-L6b (FCM row SEL-L6b, T-01): the scan of the select step `operation_id`
/// replayed over a saved frame sequence (`actinglab replay --frames`), with the facts a whole
/// package replay gives a select step (SEL-L6a): the given instance snapshot at the instant the
/// Runtime read it, or the empty offline snapshot at `now_unix_ms`. The snapshot is checked as
/// the select step checks its own (a valid snapshot and instant, else
/// `selection_state_unavailable`; the package's game and server, else
/// `selection_fact_context_mismatch`) and keeps the rows of the record lists the step's sealed
/// policy declares. The scan then runs as [`dry_run_scan`]: a move it holds no frame for fails
/// `selection_scan_replay_frame_missing`, never passes.
///
/// #411 Lab RP (contracts/remedies.md section 4): the snapshot also holds `run_parameters`, as a
/// run's select step reads them (the package's declared defaults, or given values replacing
/// them, [`PreparedContainedTask::given_run_parameters`]), overlaid before it is checked.
pub fn replay_scan(
    task: &PreparedContainedTask,
    operation_id: &str,
    scan: &ScanDeclaration,
    frames: Vec<Frame>,
    facts: &crate::OfflineReplayFacts,
    run_parameters: &crate::RunParameters,
) -> Result<ScanDryRun, ContainedTaskError> {
    replay_scan_with_tables(
        task,
        operation_id,
        scan,
        frames,
        facts,
        run_parameters,
        RunTables::default(),
    )
}

/// Workflow #357 DB-2 (TB7): [`replay_scan`] answering for shared tables from `tables`.
#[allow(clippy::too_many_arguments)]
pub fn replay_scan_with_tables(
    task: &PreparedContainedTask,
    operation_id: &str,
    scan: &ScanDeclaration,
    frames: Vec<Frame>,
    facts: &crate::OfflineReplayFacts,
    run_parameters: &crate::RunParameters,
    tables: RunTables,
) -> Result<ScanDryRun, ContainedTaskError> {
    let prepared = task
        .program
        .operations
        .iter()
        .find(|operation| operation.id == operation_id)
        .ok_or_else(|| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskOperationMissing.code(),
                operation_id,
            )
        })?
        .prepared_select
        .as_deref()
        .ok_or_else(|| {
            ContainedTaskError::with_detail(
                SELECT_INVALID.code(),
                format!("operation={operation_id} is not a select step"),
            )
        })?;
    let (mut snapshot, now_unix_ms) = match facts {
        crate::OfflineReplayFacts::Empty { now_unix_ms } => (
            crate::offline::empty_offline_snapshot(crate::SelectionStateRequest {
                step_index: 0,
                operation_label: operation_id.to_owned(),
                game: task.control.game.clone(),
                server: task.control.server.clone(),
            }),
            *now_unix_ms,
        ),
        crate::OfflineReplayFacts::Snapshot {
            snapshot,
            read_at_unix_ms,
        } => (snapshot.clone(), *read_at_unix_ms),
    };
    // Workflow #455 TK-1 (`contracts/package-variables.md`, "A variable a rule gives"): a scan
    // that holds no value of a variable only a rule gives is refused before its first capture.
    task.refuse_missing_variable(run_parameters)?;
    run_parameters.overlay(&mut snapshot, now_unix_ms);
    if now_unix_ms == 0 || snapshot.validate().is_err() {
        return Err(ContainedTaskError::with_detail(
            ExecutionKernelCode::SelectionStateUnavailable.code(),
            format!("operation={operation_id} the replay's fact snapshot or instant is invalid"),
        ));
    }
    if snapshot.context.game_id != task.control.game
        || snapshot.context.server_id != task.control.server
    {
        return Err(ContainedTaskError::with_detail(
            ExecutionKernelCode::SelectionFactContextMismatch.code(),
            format!(
                "operation={operation_id} snapshot game={} server={}, package game={} server={}",
                snapshot.context.game_id,
                snapshot.context.server_id,
                task.control.game,
                task.control.server
            ),
        ));
    }
    // Workflow #500 SEEK: and the rows of the variable a scan that seeks its page reads.
    let seek_key = scan.seek_fact_key();
    let mut record_lists = prepared.policy().record_list_keys();
    record_lists.extend(seek_key.as_deref());
    let facts = SelectionFactSnapshot::from_instance_snapshot_with_lists(
        &snapshot,
        now_unix_ms,
        &record_lists,
    );
    dry_run_scan_with_tables(
        task,
        operation_id,
        scan,
        frames,
        &facts,
        now_unix_ms,
        tables,
    )
}

/// Workflow #463 K-R3a (`contracts/selection-graph.md`, "Offline"): the scan select
/// `operation_id` dry-run over a saved frame sequence as far as its decision, the entry the Lab's
/// self-test calls. The frames are as for [`dry_run_scan`]: the step's dispatched frame, then
/// every capture the scan takes, in order (without a target consensus a capture takes one frame,
/// and a viewport settles once two captures agree, so a forward run of viewports v0 … vn is the
/// sequence v0, v0, v1, v1, …, vn, vn). The scan is the step's own admitted `scan`. Its policy is
/// the step's sealed document, or `policy_override`, checked as [`crate::dry_run_select`] checks
/// one and then held to every admission rule of a scan step that reads the policy, by the
/// functions admission calls (its last tie-break key, `on_empty`'s mode, the upper bound's
/// inputs; `contained_task_select_invalid`, the admission's detail). The facts are
/// `dry_run_select`'s: `snapshot` with `run_parameters` overlaid at `now_unix_ms`, with the rows
/// of the record lists the evaluated policy declares; a document that declares a shared table
/// finds none. The session runs as online up to its coverage checks, then decides as the step
/// does, with its unknown-instance check; nothing returns, confirms or is pressed. A failure
/// before the decision exists is the error, as `dry_run_scan`'s. Workflow #463 K-c: the session
/// and `Decide` are the ones a run's select calls (`ScanSession::run`,
/// `ScanSession::decide_attempt`), so a scan that declares no `end` answers here what it does in a
/// run: a decision only once its early stop held, else `selection_scan_early_stop_unreached`.
pub fn dry_run_scan_decide(
    task: &PreparedContainedTask,
    operation_id: &str,
    frames: Vec<Frame>,
    (snapshot, now_unix_ms): (&InstanceFactSnapshot, u64),
    run_parameters: &crate::RunParameters,
    policy_override: Option<&SelectionPolicy>,
) -> Result<ScanDryRunDecided, ContainedTaskError> {
    let operation = task
        .program
        .operations
        .iter()
        .find(|operation| operation.id == operation_id)
        .ok_or_else(|| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskOperationMissing.code(),
                operation_id,
            )
        })?;
    let prepared = operation.prepared_select.as_deref().ok_or_else(|| {
        ContainedTaskError::with_detail(
            SELECT_INVALID.code(),
            format!("operation={operation_id} is not a select step"),
        )
    })?;
    let scan = prepared.scan().ok_or_else(|| {
        ContainedTaskError::with_detail(
            SELECT_INVALID.code(),
            format!("operation={operation_id} scan=undeclared"),
        )
    })?;
    if let Some(policy) = policy_override {
        let layout = check_policy_override(task, prepared, policy)?;
        // Fix round K-a: every admission rule of a scan step that reads its policy, in
        // admission's order and with its details, each by the function admission calls: the
        // scan's own (its last tie-break key), `on_empty`'s mode where the step declares
        // `on_empty`, and the upper bound's inputs.
        let refusal = scan
            .admission_refusal(
                layout,
                Some(policy),
                &task.evaluator,
                (
                    task.control.resolution.width,
                    task.control.resolution.height,
                ),
                task.control.task_timeout().milliseconds,
            )
            .or_else(|| {
                operation
                    .on_empty_key()
                    .and_then(|_| on_empty_mode_refusal(policy))
            })
            .or_else(|| {
                bound_inputs(layout, policy, prepared.identity_feature())
                    .err()
                    .map(|detail| format!("upper_bound {detail}"))
            });
        if let Some(detail) = refusal {
            return Err(ContainedTaskError::with_detail(
                SELECT_INVALID.code(),
                format!("operation={operation_id} {detail}"),
            ));
        }
    }
    let policy = policy_override.unwrap_or(prepared.policy());
    let mut snapshot = snapshot.clone();
    run_parameters.overlay(&mut snapshot, now_unix_ms);
    // Workflow #500 SEEK: and the rows of the variable a scan that seeks its page reads.
    let seek_key = scan.seek_fact_key();
    let mut record_lists = policy.record_list_keys();
    record_lists.extend(seek_key.as_deref());
    let facts = SelectionFactSnapshot::from_instance_snapshot_with_lists(
        &snapshot,
        now_unix_ms,
        &record_lists,
    );
    let mut runtime = ReplayRuntime {
        frames: frames.into_iter(),
        tables: RunTables::default(),
    };
    scan_session(
        task,
        &mut runtime,
        (operation_id, scan, policy_override),
        (&facts, now_unix_ms),
        (true, PointDraw::uniform(None)),
        |session, source| {
            let end = session.run(source)?;
            let summary = session.summary(Some(&end));
            let (decision, _, unknown_check) = session.decide_attempt(end)?;
            let chosen = match (&decision.outcome, decision.selected.as_slice()) {
                (SelectionOutcome::Selected { .. }, [candidate_id])
                    if unknown_check.blocking == TaskSelectionBlocking::None =>
                {
                    // Fix round K-a: a selected candidate the scan holds no member for is an
                    // invariant broken, never a missing choice.
                    let position = session.member_position(candidate_id)?;
                    let member = summary
                        .members
                        .iter()
                        .find(|member| member.position_index == position)
                        .cloned()
                        .ok_or_else(|| not_a_member(candidate_id))?;
                    Some(member)
                }
                _ => None,
            };
            Ok(ScanDryRunDecided {
                scan: summary,
                decision,
                unknown_check,
                chosen,
            })
        },
    )
    .map_err(replay_error)
}

/// Workflow #428 S168-LK (`contracts/resource-readings.md`, "List readings", "Offline"): the
/// `read_list` step `operation_id` dry-run over a saved frame sequence, the entry a self-check of
/// a recorded read step calls. The frames are as for [`dry_run_scan`]: the step's dispatched frame,
/// then every capture its scan takes, in order (without a target consensus a viewport settles once
/// two captures agree, so a forward run of viewports v0 … vn is the sequence v0, v0, v1, v1, …,
/// vn, vn). The dispatched frame must be the step's page (`select_page_mismatch`, as for a select's
/// dry run). The scan and its list are the run's own (`PreparedContainedTask::scan_list`, which the
/// step of either mode calls), within the scan's `max_ms`, with no wait between captures; nothing
/// is recorded, published or pressed. The answer is what the step's run records: the list whole or
/// its miss (whose warning [`ListReadingDryRun::warning`] gives), with the list's declaration and
/// the coverage viewports, each with its end check, and the positions it could not read
/// (`unknown`, which names where a miss of an unread position lies). A failure of the scan is the
/// error, with the stage `read_list`, as it ends a run; a move backward or a capture past the last
/// frame is `selection_scan_replay_frame_missing`, never a list. An operation that declares no list
/// reading is `contained_task_resource_reading_invalid`, `<operation id>:read_list`.
///
/// Workflow #503 LIST-A3 (register §1.534): the answer also holds every position the scan read
/// with the reads of its name the source kept (each with its mark, the text, the confidence and
/// the nearest wanted name the identity mapping gives it) and what it gives the list, and the
/// list's summary of the wanted keys; the unread positions' cause is the dry run's own word
/// (`ListUnreadCause`). A run's scan keeps no name.
pub fn dry_run_list_reading(
    task: &PreparedContainedTask,
    operation_id: &str,
    frames: Vec<Frame>,
) -> Result<ListReadingDryRun, ContainedTaskError> {
    let operation = task
        .program
        .operations
        .iter()
        .find(|operation| operation.id == operation_id)
        .ok_or_else(|| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskOperationMissing.code(),
                operation_id,
            )
        })?;
    let prepared = operation
        .prepared_list
        .as_deref()
        .ok_or_else(|| not_a_list_reading(operation_id))?;
    let mut runtime = ReplayRuntime {
        frames: frames.into_iter(),
        tables: RunTables::default(),
    };
    let started = runtime.observation_now();
    let deadline = started + Duration::from_millis(prepared.max_ms());
    let timing = ContainedTaskTimingContext::new(started, deadline, TaskTimingBudgetOrigin::Task);
    let first = match task
        .capture_frame(&mut runtime, None, None, timing, None, None)
        .map_err(replay_error)?
    {
        Some(first)
            if crate::page_anchor_matches(
                &task.control.game,
                &first.page_label,
                &operation.from,
            ) =>
        {
            first
        }
        other => {
            let observed =
                other.map_or_else(|| "<unrecognized>".to_owned(), |frame| frame.page_label);
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::SelectPageMismatch.code(),
                format!(
                    "operation={operation_id} from={} matched_pages={observed}",
                    operation.from
                ),
            ));
        }
    };
    let scanned = task
        .scan_list(&mut runtime, operation, prepared, &first, (0, timing), true)
        .map_err(replay_error)?;
    Ok(ListReadingDryRun {
        declaration: prepared.declaration(operation_id, scanned.passed_over, &scanned.positions),
        viewports: scanned.viewports,
        list: scanned.list,
        unknown: scanned.unknown,
        positions: scanned.positions,
        summary: scanned.summary,
    })
}

/// One scan session of the select step `operation_id` over `runtime`, whose next capture is the
/// step's dispatched frame: the path `dry_run_scan` replays (`replay`) and a runtime drives
/// online. The scan's time is its `max_ms`, from the runtime's clock.
pub(in crate::contained_task) fn run_scan<R: ContainedTaskRuntime>(
    task: &PreparedContainedTask,
    runtime: &mut R,
    (operation_id, scan): (&str, &ScanDeclaration),
    (facts, now_unix_ms): (&SelectionFactSnapshot, u64),
    replay: bool,
) -> Result<ScanDryRun, ContainedTaskRunError<R::Error>> {
    scan_session(
        task,
        runtime,
        (operation_id, scan, None),
        (facts, now_unix_ms),
        (replay, PointDraw::uniform(None)),
        |session, source| {
            let end = session.run(source)?;
            Ok(session.summary(Some(&end)))
        },
    )
}

/// Tests only (`package` revision 52): [`run_scan`] online, its moves drawn with `draw`, as a run's
/// select step draws them with its step's action seed.
#[cfg(test)]
pub(in crate::contained_task) fn run_scan_drawn<R: ContainedTaskRuntime>(
    task: &PreparedContainedTask,
    runtime: &mut R,
    (operation_id, scan): (&str, &ScanDeclaration),
    (facts, now_unix_ms): (&SelectionFactSnapshot, u64),
    draw: PointDraw,
) -> Result<ScanDryRun, ContainedTaskRunError<R::Error>> {
    scan_session(
        task,
        runtime,
        (operation_id, scan, None),
        (facts, now_unix_ms),
        (false, draw),
        |session, source| {
            let end = session.run(source)?;
            Ok(session.summary(Some(&end)))
        },
    )
}

/// Workflow #463 K-R3a: [`run_scan`]'s session over `runtime`, evaluating the step's sealed
/// policy or `policy_override` (a dry run's checked draft), handed to `body` with its source once
/// the dispatched frame is the step's page; `replay` marks a saved frame sequence and `draw` draws
/// the moves (the dry run and [`run_scan`] without an action seed).
fn scan_session<R: ContainedTaskRuntime, T>(
    task: &PreparedContainedTask,
    runtime: &mut R,
    (operation_id, scan, policy_override): (&str, &ScanDeclaration, Option<&SelectionPolicy>),
    (facts, now_unix_ms): (&SelectionFactSnapshot, u64),
    (replay, draw): (bool, PointDraw),
    body: impl FnOnce(
        &mut ScanSession<'_>,
        &mut RuntimeScanSource<'_, R>,
    ) -> Result<T, ContainedTaskRunError<R::Error>>,
) -> Result<T, ContainedTaskRunError<R::Error>> {
    let operation = task
        .program
        .operations
        .iter()
        .find(|operation| operation.id == operation_id)
        .ok_or_else(|| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskOperationMissing.code(),
                operation_id,
            )
        })?;
    let prepared = operation.prepared_select.as_deref().ok_or_else(|| {
        ContainedTaskError::with_detail(
            SELECT_INVALID.code(),
            format!("operation={operation_id} is not a select step"),
        )
    })?;
    let layout = task
        .evaluator
        .candidate_layout(prepared.layout_id())
        .ok_or_else(|| ContainedTaskError::new(SELECT_INVALID.code()))?;
    let started = runtime.observation_now();
    let budget = Duration::from_millis(scan.bounds.max_ms);
    let deadline = started + budget;
    let timing = ContainedTaskTimingContext::new(started, deadline, TaskTimingBudgetOrigin::Task);
    let first = match task.capture_frame(&mut *runtime, None, None, timing, None, None)? {
        Some(first)
            if crate::page_anchor_matches(
                &task.control.game,
                &first.page_label,
                &operation.from,
            ) =>
        {
            first
        }
        other => {
            let observed =
                other.map_or_else(|| "<unrecognized>".to_owned(), |frame| frame.page_label);
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::SelectPageMismatch.code(),
                format!(
                    "operation={operation_id} from={} matched_pages={observed}",
                    operation.from
                ),
            )
            .into());
        }
    };
    let frame = (first.scene.width(), first.scene.height());
    let policy = policy_override.unwrap_or(prepared.policy());
    let tables = crate::contained_task::run_tables::evaluation_tables(runtime, policy).map_err(
        |refusal| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::SelectionEvaluationFailed.code(),
                refusal.to_string(),
            )
        },
    )?;
    let mut session = ScanSession::with_tables(
        scan,
        layout,
        policy,
        &tables,
        facts,
        now_unix_ms,
        frame,
        budget,
    )?;
    // Workflow #392 DA-2b-S: placed by the dispatched frame's map, as a run's session is (a saved
    // sequence maps without a declaration, so nothing moves offline).
    session.place_on(&first.display_map)?;
    session.pin_seek(&task.control.package_id)?;
    // Workflow #482 K1-S1: a step that passes over passes over here as in a run.
    if prepared.passes_over() {
        session.passing_over();
    }
    let mut source = RuntimeScanSource::new(
        task,
        runtime,
        operation,
        scan,
        layout,
        &first,
        (0, timing, deadline, draw),
        replay,
    )
    .marking_names(prepared.passes_over());
    body(&mut session, &mut source)
}
