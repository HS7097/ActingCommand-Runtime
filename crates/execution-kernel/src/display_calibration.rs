// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C1 (since 0.12.183; the owner's direction of 12-14 and 12-20; the coordinator's
//! rulings of 12-20 on the first-run calibration, items 2, 3, 10, 11, 12 and 16;
//! `contracts/display-adapter.md` section 14, "The sweep"): the sweep of a display's factor. The
//! Lab's layout probe runs it on a saved frame and the Runtime's first-run calibration is to run it
//! on an instance's first frame, so both take this one. It takes no frame from a device, sends
//! nothing and reads no clock: the caller scores a candidate and says when its time is up.
//!
//! - **The range** ([`calibration_frame_range`]): the lower of the frame's width and height over
//!   the base's, rounded down, to the higher, rounded up, held to the factor's bounds. A plan may
//!   name a wider range ([`CalibrationPlan::calibration`]: the factor's bounds, which the caller
//!   gives): it is swept, less the frame's range, only when the frame's range ends with no
//!   qualifying candidate among those of its finest step.
//! - **The steps** ([`CALIBRATION_STEPS_MILLI`]: 0.1, then 0.01, then 0.001). The first steps over
//!   the range from its start, and takes its end where no step lands on it; each finer one steps
//!   over a step of the one before either side of the best so far, held to the range
//!   ([`calibration_window`]), and scores only what was not scored.
//! - **Early stop.** Every step but the finest stops once its best so far is at least
//!   [`CALIBRATION_HIGH_MILLI`] and [`CALIBRATION_DROP_STEPS`] candidates in a row after it lie
//!   more than [`CALIBRATION_DROP_MILLI`] below it; one that does not lie so far below starts the
//!   count again, since neighbouring candidates jitter.
//! - **A candidate** ([`CalibrationFrame::score`], [`CalibrationMatching::score`]): the frame
//!   brought by the frame gate under the rule of its factor (`lab_scene_under`: a run's map and its
//!   one resample) and each mark searched once over the whole scale frame by the comparison
//!   recognition takes (the exact score maps with the pack's metric, mask and factors, its
//!   threshold, the instance's template allowance; never the second comparison on a resampled
//!   frame, which would widen the peak). Its score is the lowest of its marks'; it qualifies when
//!   each of them is found exactly once. A scale frame that cannot hold a mark's template scores 0
//!   and does not qualify. Its position difference is the largest, over its marks and the known
//!   axes of their base places, of how far the mark was found from where the map moves its base
//!   place: by the zone of its declared anchor, else by the nearest of the start, the middle and
//!   the end.
//! - **The best** ([`calibration_best`], what the probe answers): the highest score, the middle of
//!   a run of equal scores. **The placement** ([`CalibrationSweep::placement`], what a calibration
//!   takes): among the qualifying candidates of the last finest step, the smallest position
//!   difference, then the highest score, then the middle of a run of such; beyond the tolerance
//!   ([`CALIBRATION_TOLERANCE_PX`]) it is misplaced. The score's peak and the layout's factor may
//!   lie apart, more than a step of the level before the finest: a plan that follows the place
//!   ([`CalibrationPlan::follow_place`], a calibration's) scans the finest step on, as far as
//!   another step of the level before, past the end of its window that holds the window's
//!   smallest position difference (and the other end does not).
//! - **The deadline**: `out_of_time`, asked before every candidate but the first; once it says the
//!   time is up no further candidate is scored, the sweep is not complete and nothing is placed.
//! - **The factor the marks' places give** (since 0.12.198; [`CalibrationMatching::calibrate`], a
//!   calibration's; the module `refine`): beside the placed candidate, the factor by which its
//!   marks lie nearest to where they were found, measured on the same frame, where (since 0.12.199)
//!   a mark is found by its place and may score a little below its bar.

mod refine;

pub use refine::{
    CALIBRATION_LEVER_MILLI, CALIBRATION_REFINE_DIP_MILLI, CALIBRATION_REFINE_REACH_MILLI,
    CalibrationMeasurement, CalibrationRefinement, calibration_factor_limit,
};

use crate::{ContainedTaskError, lab_scene_under};
use actingcommand_contract::{
    CaptureInsets, DisplayAnchor, DisplayArea, DisplayScaleBy, StandardPackDisplayLayout,
    TemplateAllowance,
};
use actingcommand_display_adapter::{Anchor, DisplayMap, Zone};
use actingcommand_recognition::resample::scaled_length;
use actingcommand_recognition::{
    MatchMetric, RecognitionError, RecognitionResult, RegionSpectra, ScaledScoreMaps, Scene,
    SearchClock, TemplateMask, TemplateMatch, TemplateMatchTimingStage,
};
use actingcommand_recognition_pack::{
    RecognitionPack, TemplateTarget, scored_mask, searched_factors,
};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// The steps of a calibration's sweep, coarsest first, in thousandths of a factor: 0.1 (the
/// owner's slider, from 0.1), then 0.01, then 0.001.
pub const CALIBRATION_STEPS_MILLI: [u32; 3] = [100, 10, 1];
/// The early stop's floor, in thousandths of a score: a step stops early only once its best score
/// so far reaches it.
pub const CALIBRATION_HIGH_MILLI: u16 = 800;
/// How far, in thousandths of a score, a candidate must lie below the best so far to count towards
/// the early stop: neighbouring candidates jitter by less.
pub const CALIBRATION_DROP_MILLI: u16 = 50;
/// How many candidates in a row must lie that far below the best for a step to stop early: one
/// alone may be a jitter.
pub const CALIBRATION_DROP_STEPS: u32 = 2;
/// The coordinator's ruling of 12-20, item 12: how far, in scale-frame pixels, the placed
/// candidate's marks may lie from where the map moves them; this version's constant, until it is
/// measured on a device.
pub const CALIBRATION_TOLERANCE_PX: u32 = 2;

/// One candidate of a sweep: its factor, its score, whether it qualifies, its position difference
/// and the mark that lies so far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalibrationPoint {
    pub factor_milli: u32,
    /// The lowest of its marks' scores, normalised (0 to 1); 0 where the scale frame cannot hold
    /// one of their templates.
    pub score: f32,
    /// Each of its marks found (its score reaches its threshold, under the allowance) exactly
    /// once.
    pub qualified: bool,
    /// The largest distance, in scale-frame pixels, of a mark from where the map moves its base
    /// place, over the known axes of its marks' base places; `None` where none is known or
    /// nothing was searched.
    pub misplaced_px: Option<u32>,
    /// Which mark lies that far, by its place among the marks the candidate is judged by, the
    /// first of several; `None` where `misplaced_px` is.
    pub misplaced_mark: Option<usize>,
}

impl CalibrationPoint {
    /// Whether the placement takes this candidate before `other`: the smaller position difference,
    /// then the higher score.
    pub(crate) fn placed_before(&self, other: &Self) -> bool {
        placement_order(self, other).is_lt()
    }

    /// Whether this candidate scores higher than `other`.
    pub(crate) fn scores_above(&self, other: &Self) -> bool {
        rank(self.score) > rank(other.score)
    }
}

/// A plan that is no plan, in thousandths of a factor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalibrationPlanError {
    /// A range whose start lies above its end.
    RangeReversed { from: u32, to: u32 },
    /// No step at all.
    NoStep,
    /// A step of 0.
    StepZero,
    /// A step longer than the one before it.
    StepLonger { step: u32, coarser: u32 },
}

impl fmt::Display for CalibrationPlanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RangeReversed { from, to } => {
                write!(
                    formatter,
                    "the range from {from} to {to} starts above its end"
                )
            }
            Self::NoStep => formatter.write_str("it has no step"),
            Self::StepZero => formatter.write_str("one of its steps is 0"),
            Self::StepLonger { step, coarser } => write!(
                formatter,
                "its step of {step} is longer than the step of {coarser} before it"
            ),
        }
    }
}

/// What a sweep scores, in thousandths of a factor: its range, the wider range it falls back on,
/// its steps (coarsest first) and whether its finest step follows the place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalibrationPlan {
    range: (u32, u32),
    wide: Option<(u32, u32)>,
    steps: Vec<u32>,
    follows_place: bool,
}

impl CalibrationPlan {
    /// The plan of `range`, falling back on `wide` (none: no fallback), by `steps`; its finest step
    /// does not follow the place. Refused: a range whose start lies above its end, no step, a step
    /// of 0, a step longer than the one before it.
    pub fn new(
        range: (u32, u32),
        wide: Option<(u32, u32)>,
        steps: Vec<u32>,
    ) -> Result<Self, CalibrationPlanError> {
        for (from, to) in std::iter::once(range).chain(wide) {
            if from > to {
                return Err(CalibrationPlanError::RangeReversed { from, to });
            }
        }
        if steps.is_empty() {
            return Err(CalibrationPlanError::NoStep);
        }
        if steps.contains(&0) {
            return Err(CalibrationPlanError::StepZero);
        }
        if let Some((coarser, step)) = steps
            .iter()
            .zip(steps.iter().skip(1))
            .find(|&(coarser, step)| step > coarser)
        {
            return Err(CalibrationPlanError::StepLonger {
                step: *step,
                coarser: *coarser,
            });
        }
        Ok(Self {
            range,
            wide,
            steps,
            follows_place: false,
        })
    }

    /// A calibration's plan on a frame of `frame` size (width, height) for the base `base`, the
    /// factor held to `bounds` (the lowest and the highest an instance's rule may give): the
    /// frame's range ([`calibration_frame_range`]), falling back on `bounds` whole, by
    /// [`CALIBRATION_STEPS_MILLI`], its finest step following the place.
    pub fn calibration(
        frame: (u32, u32),
        base: (u32, u32),
        bounds: (u32, u32),
    ) -> Result<Self, CalibrationPlanError> {
        Self::new(
            calibration_frame_range(frame, base, bounds),
            Some(bounds),
            CALIBRATION_STEPS_MILLI.to_vec(),
        )
        .map(Self::follow_place)
    }

    /// The first-frame plan, for a run and for a saved frame. With anchors on the
    /// safe area its ratios can lower the start, never the full frame's upper bound.
    pub fn first_frame(
        frame: (u32, u32),
        base: (u32, u32),
        anchor_area: DisplayArea,
        insets: Option<CaptureInsets>,
    ) -> Result<Self, CalibrationPlanError> {
        let bounds = (1_000, 8_000);
        let mut plan = Self::calibration(frame, base, bounds)?;
        if anchor_area == DisplayArea::SafeArea
            && let Some(insets) = insets
        {
            let safe = (
                frame
                    .0
                    .saturating_sub(insets.left)
                    .saturating_sub(insets.right),
                frame
                    .1
                    .saturating_sub(insets.top)
                    .saturating_sub(insets.bottom),
            );
            plan.range.0 = plan
                .range
                .0
                .min(calibration_frame_range(safe, base, bounds).0);
        }
        Ok(plan)
    }

    /// The plan with its finest step following the place (see the module header).
    pub fn follow_place(self) -> Self {
        Self {
            follows_place: true,
            ..self
        }
    }

    pub fn range(&self) -> (u32, u32) {
        self.range
    }

    pub fn wide(&self) -> Option<(u32, u32)> {
        self.wide
    }

    pub fn steps(&self) -> &[u32] {
        &self.steps
    }

    pub fn follows_place(&self) -> bool {
        self.follows_place
    }
}

/// What a sweep did: every candidate it scored, by factor; the candidates of its last finest step,
/// by factor, among which a placement is chosen; whether a step stopped early; whether it swept the
/// wider range; whether it ended before its time was up.
#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationSweep {
    pub curve: Vec<CalibrationPoint>,
    pub finest: Vec<CalibrationPoint>,
    pub stopped_early: bool,
    pub widened: bool,
    pub complete: bool,
}

/// The factor a sweep places, or why it places none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CalibrationPlacement {
    /// The qualifying candidate nearest its place, within the tolerance.
    Placed(CalibrationPoint),
    /// No candidate of the last finest step qualifies.
    Unmatched,
    /// The qualifying candidate nearest its place lies beyond the tolerance (or no axis of a base
    /// place is known): that candidate.
    Misplaced(CalibrationPoint),
    /// The time was up before the sweep was done.
    Unfinished,
}

impl CalibrationSweep {
    /// The candidate of the highest score (see [`calibration_best`]); `None` for no candidate.
    pub fn best(&self) -> Option<CalibrationPoint> {
        calibration_best(&self.curve)
    }

    /// The placement (see the module header) under `tolerance_px` scale-frame pixels.
    pub fn placement(&self, tolerance_px: u32) -> CalibrationPlacement {
        if !self.complete {
            return CalibrationPlacement::Unfinished;
        }
        let Some(best) = self
            .finest
            .iter()
            .copied()
            .filter(|point| point.qualified)
            .min_by(placement_order)
        else {
            return CalibrationPlacement::Unmatched;
        };
        let tied =
            |point: CalibrationPoint| point.qualified && placement_order(&point, &best).is_eq();
        let Some(first) = self.finest.iter().copied().position(tied) else {
            return CalibrationPlacement::Unmatched;
        };
        let run = self.finest[first..]
            .iter()
            .take_while(|point| tied(**point))
            .count();
        let chosen = self
            .finest
            .get(first + run.saturating_sub(1) / 2)
            .copied()
            .unwrap_or(best);
        match chosen.misplaced_px {
            Some(misplaced) if misplaced <= tolerance_px => CalibrationPlacement::Placed(chosen),
            _ => CalibrationPlacement::Misplaced(chosen),
        }
    }
}

/// The order of the placement: the smaller position difference first (none last), then the
/// higher score.
fn placement_order(left: &CalibrationPoint, right: &CalibrationPoint) -> Ordering {
    misplacement(left)
        .cmp(&misplacement(right))
        .then_with(|| rank(right.score).total_cmp(&rank(left.score)))
}

/// A candidate's position difference as the placement orders it: none after every number.
fn misplacement(point: &CalibrationPoint) -> u64 {
    point.misplaced_px.map_or(u64::MAX, u64::from)
}

/// A score as a sweep ranks it: itself when it is a finite number, else 0.
fn rank(score: f32) -> f32 {
    if score.is_finite() { score } else { 0.0 }
}

/// The best of `curve` (by factor): the highest score; of a run of neighbouring candidates of that
/// score (factors that bring a frame to the same scale frame score alike), the middle one, the
/// lower of two middles; `None` for no candidate.
pub fn calibration_best(curve: &[CalibrationPoint]) -> Option<CalibrationPoint> {
    let top = curve
        .iter()
        .map(|point| rank(point.score))
        .reduce(f32::max)?;
    let first = curve
        .iter()
        .position(|point| rank(point.score).total_cmp(&top).is_eq())?;
    let run = curve[first..]
        .iter()
        .take_while(|point| rank(point.score).total_cmp(&top).is_eq())
        .count();
    curve.get(first + run.saturating_sub(1) / 2).copied()
}

/// The range of a frame of `frame` size (width, height) for the base `base`, in thousandths: the
/// lower of the frame's width and height over the base's, rounded down, to the higher, rounded up,
/// each held to `bounds`.
pub fn calibration_frame_range(
    frame: (u32, u32),
    base: (u32, u32),
    bounds: (u32, u32),
) -> (u32, u32) {
    let over = |side: u32, base_side: u32| {
        let scaled = u64::from(side) * 1000;
        let base_side = u64::from(base_side.max(1));
        (scaled / base_side, scaled.div_ceil(base_side))
    };
    let (across, down) = (over(frame.0, base.0), over(frame.1, base.1));
    let (least, most) = (bounds.0.min(bounds.1), bounds.0.max(bounds.1));
    let held = |milli: u64| u32::try_from(milli).unwrap_or(u32::MAX).clamp(least, most);
    (held(across.0.min(down.0)), held(across.1.max(down.1)))
}

/// `from`, then `step` at a time while it stays at most `to`, and `to` where no step lands on it;
/// none when `from` lies above `to`.
pub fn calibration_steps(from: u32, to: u32, step: u32) -> Vec<u32> {
    let step = step.max(1);
    let mut factors = Vec::new();
    let mut factor = from;
    while factor <= to {
        factors.push(factor);
        match factor.checked_add(step) {
            Some(next) => factor = next,
            None => break,
        }
    }
    if factors.last().is_some_and(|last| *last < to) {
        factors.push(to);
    }
    factors
}

/// The factors from `reach` below `centre` to `reach` above it, held to `range`, `step` at a time,
/// and that window's end where no step lands on it.
pub fn calibration_window(centre: u32, reach: u32, range: (u32, u32), step: u32) -> Vec<u32> {
    calibration_steps(
        centre.saturating_sub(reach).max(range.0),
        centre.saturating_add(reach).min(range.1),
        step,
    )
}

/// The sweep of `plan` (see the module header): `score` scores one factor and `out_of_time` says
/// whether the time is up, asked before every candidate but the first, so at least one is scored.
/// Each factor is scored at most once.
pub fn sweep_calibration<E>(
    plan: &CalibrationPlan,
    mut score: impl FnMut(u32) -> Result<CalibrationPoint, E>,
    mut out_of_time: impl FnMut() -> Result<bool, E>,
) -> Result<CalibrationSweep, E> {
    let mut state = SweepState {
        plan,
        scored: BTreeMap::new(),
        complete: true,
        stopped_early: false,
    };
    let mut finest = state.pass(plan.range, None, &mut score, &mut out_of_time)?;
    let mut widened = false;
    if let Some(wide) = plan.wide
        && state.complete
        && !finest.iter().any(|point| point.qualified)
    {
        widened = true;
        finest = state.pass(wide, Some(plan.range), &mut score, &mut out_of_time)?;
    }
    Ok(CalibrationSweep {
        curve: state.scored.into_values().collect(),
        finest,
        stopped_early: state.stopped_early,
        widened,
        complete: state.complete,
    })
}

/// A sweep under way: its plan, every candidate scored by its factor, and whether it is still
/// within its time and a step stopped early.
struct SweepState<'p> {
    plan: &'p CalibrationPlan,
    scored: BTreeMap<u32, CalibrationPoint>,
    complete: bool,
    stopped_early: bool,
}

impl SweepState<'_> {
    /// The candidate of `factor`: as scored before, or scored now, the time asked first when
    /// anything was scored before; `None` once the time is up.
    fn point<E>(
        &mut self,
        factor: u32,
        score: &mut impl FnMut(u32) -> Result<CalibrationPoint, E>,
        out_of_time: &mut impl FnMut() -> Result<bool, E>,
    ) -> Result<Option<CalibrationPoint>, E> {
        if let Some(point) = self.scored.get(&factor) {
            return Ok(Some(*point));
        }
        if !self.scored.is_empty() && out_of_time()? {
            self.complete = false;
            return Ok(None);
        }
        let point = score(factor)?;
        self.scored.insert(factor, point);
        Ok(Some(point))
    }

    /// One pass of every step over `range`, its first step leaving out `skip` (the range a pass
    /// before swept): the candidates of its finest step, by factor (none once the time is up).
    fn pass<E>(
        &mut self,
        range: (u32, u32),
        skip: Option<(u32, u32)>,
        score: &mut impl FnMut(u32) -> Result<CalibrationPoint, E>,
        out_of_time: &mut impl FnMut() -> Result<bool, E>,
    ) -> Result<Vec<CalibrationPoint>, E> {
        let plan = self.plan;
        let high = f32::from(CALIBRATION_HIGH_MILLI) / 1000.0;
        let fall = f32::from(CALIBRATION_DROP_MILLI) / 1000.0;
        let mut listed = BTreeSet::new();
        let mut finest = Vec::new();
        for (level, step) in plan.steps.iter().copied().enumerate() {
            let coarser = level
                .checked_sub(1)
                .and_then(|before| plan.steps.get(before))
                .copied();
            let factors = match coarser {
                None => calibration_steps(range.0, range.1, step)
                    .into_iter()
                    .filter(|factor| skip.is_none_or(|(from, to)| !(from..=to).contains(factor)))
                    .collect::<Vec<_>>(),
                Some(reach) => {
                    let so_far = listed
                        .iter()
                        .filter_map(|factor| self.scored.get(factor).copied())
                        .collect::<Vec<_>>();
                    let Some(centre) = calibration_best(&so_far) else {
                        break;
                    };
                    calibration_window(centre.factor_milli, reach, range, step)
                }
            };
            let last = level + 1 == plan.steps.len();
            let (mut top, mut below) = (None::<f32>, 0_u32);
            let mut points = Vec::with_capacity(factors.len());
            for factor in factors {
                listed.insert(factor);
                let Some(point) = self.point(factor, score, out_of_time)? else {
                    return Ok(Vec::new());
                };
                points.push(point);
                if last {
                    continue;
                }
                let value = rank(point.score);
                match top {
                    Some(best) if value <= best => {
                        below = if best >= high && value < best - fall {
                            below + 1
                        } else {
                            0
                        };
                    }
                    _ => {
                        top = Some(value);
                        below = 0;
                    }
                }
                if below >= CALIBRATION_DROP_STEPS {
                    self.stopped_early = true;
                    break;
                }
            }
            if last {
                if plan.follows_place
                    && let Some(reach) = coarser
                {
                    let Some(onward) =
                        self.follow_place(&points, reach, step, range, score, out_of_time)?
                    else {
                        return Ok(Vec::new());
                    };
                    points.extend(onward);
                    points.sort_by_key(|point| point.factor_milli);
                }
                finest = points;
            }
        }
        Ok(finest)
    }

    /// The finest step past the end of its window `window` (by factor) that holds the window's
    /// smallest position difference, when the other end does not: `step` at a time, as far as
    /// `reach` past it, held to `range`. Nothing when neither end or both hold it, or no position
    /// difference is known; `None` once the time is up.
    fn follow_place<E>(
        &mut self,
        window: &[CalibrationPoint],
        reach: u32,
        step: u32,
        range: (u32, u32),
        score: &mut impl FnMut(u32) -> Result<CalibrationPoint, E>,
        out_of_time: &mut impl FnMut() -> Result<bool, E>,
    ) -> Result<Option<Vec<CalibrationPoint>>, E> {
        let (Some(first), Some(last)) = (window.first(), window.last()) else {
            return Ok(Some(Vec::new()));
        };
        let Some(least) = window.iter().filter_map(|point| point.misplaced_px).min() else {
            return Ok(Some(Vec::new()));
        };
        let at_least = |point: &CalibrationPoint| point.misplaced_px == Some(least);
        let factors = match (at_least(first), at_least(last)) {
            (false, true) => calibration_steps(
                last.factor_milli.saturating_add(step),
                last.factor_milli.saturating_add(reach).min(range.1),
                step,
            ),
            (true, false) => calibration_steps(
                first.factor_milli.saturating_sub(reach).max(range.0),
                first.factor_milli.saturating_sub(step),
                step,
            ),
            _ => Vec::new(),
        };
        let mut onward = Vec::with_capacity(factors.len());
        for factor in factors {
            match self.point(factor, score, out_of_time)? {
                Some(point) => onward.push(point),
                None => return Ok(None),
            }
        }
        Ok(Some(onward))
    }
}

/// One template mark a candidate is judged by: its id; its template's image as the search reads it
/// (an instance's variant, where it reads one) and that image's size; the mask, the factors and the
/// threshold the pack scores it by; where its template starts in the base, across and down (each
/// `None` where it is not known); and the anchor it declares.
#[derive(Debug, Clone)]
pub struct CalibrationMark<'a> {
    pub id: &'a str,
    pub template_png: &'a [u8],
    pub template: (u32, u32),
    pub mask: Option<TemplateMask>,
    pub factors_milli: Vec<u32>,
    pub threshold: f32,
    pub base_place: (Option<i64>, Option<i64>),
    pub anchor: Option<DisplayAnchor>,
}

impl<'a> CalibrationMark<'a> {
    /// The template mark `target` of `pack`, its template's image `template_png` of `template`
    /// size, its base place `base_place`: scored as recognition scores it (`scored_mask`,
    /// `searched_factors`, `RecognitionPack::template_threshold`), with its declared anchor.
    pub fn of(
        pack: &RecognitionPack,
        target: &'a TemplateTarget,
        template_png: &'a [u8],
        template: (u32, u32),
        base_place: (Option<i64>, Option<i64>),
    ) -> Self {
        Self {
            id: &target.id,
            template_png,
            template,
            mask: scored_mask(&pack.schema_version, target),
            factors_milli: searched_factors(target),
            threshold: pack.template_threshold(target),
            base_place,
            anchor: target.display_anchor,
        }
    }

    /// Whether a scale frame of `width` x `height` holds the template at each of its factors.
    fn fits(&self, width: u32, height: u32) -> bool {
        self.factors_milli.iter().all(|factor| {
            scaled_length(self.template.0, *factor) <= width
                && scaled_length(self.template.1, *factor) <= height
        })
    }

    /// The mark's position difference when its template was found at `found` of the scale frame
    /// of `map`: the larger over the known axes of its base place; `None` where none is known.
    fn misplaced_px(&self, map: &DisplayMap, found: (i32, i32)) -> Option<u32> {
        let (across, down) = self.axes_misplaced(map, found);
        across.into_iter().chain(down).max()
    }

    /// Whether `found`, a place of the mark's template on the scale frame of `map`, overlaps the
    /// one the map moves its base place to, as far as the known axes of that place tell.
    fn overlaps_its_place(&self, map: &DisplayMap, found: &TemplateMatch) -> bool {
        let (across, down) = self.axes_misplaced(map, (found.x, found.y));
        let overlaps =
            |off: Option<u32>, side: i32| off.is_none_or(|off| i64::from(off) < i64::from(side));
        overlaps(across, found.width) && overlaps(down, found.height)
    }

    /// How far the mark's template, found at `found` of the scale frame of `map`, lies from where
    /// the map moves its base place, across and down; `None` on an axis whose place is not known.
    fn axes_misplaced(&self, map: &DisplayMap, found: (i32, i32)) -> (Option<u32>, Option<u32>) {
        let (area, frame, base) = (map.anchor_area(), map.frame_area(), map.base());
        let zones = self.anchor.map(|anchor| Anchor::from(anchor).zones());
        let across = self.base_place.0.map(|at| {
            axis_misplaced(
                i64::from(found.0) - at,
                area.x - frame.x,
                area.width - i64::from(base.width()),
                zones.map(|(zone, _)| zone),
            )
        });
        let down = self.base_place.1.map(|at| {
            axis_misplaced(
                i64::from(found.1) - at,
                area.y - frame.y,
                area.height - i64::from(base.height()),
                zones.map(|(_, zone)| zone),
            )
        });
        (across, down)
    }
}

/// How far `offset` (a found place less its base place, along one axis) lies from where a map
/// moves the base place: the anchor area's `start` in the scale frame plus nothing, half the `room`
/// (rounded down) or all of it, by `zone`, else by the nearest of the three.
fn axis_misplaced(offset: i64, start: i64, room: i64, zone: Option<Zone>) -> u32 {
    let zone = zone.unwrap_or_else(|| nearest_zone(offset, start, room));
    u32::try_from(off_zone(offset, start, room, zone)).unwrap_or(u32::MAX)
}

/// How far `offset` lies from where the zone `zone` moves the base place (see
/// [`axis_misplaced`]).
fn off_zone(offset: i64, start: i64, room: i64, zone: Zone) -> u64 {
    let moved = match zone {
        Zone::Start => 0,
        Zone::Middle => room.div_euclid(2),
        Zone::End => room,
    };
    (offset - start - moved).unsigned_abs()
}

/// The zone `offset` lies nearest to where it moves the base place, the first of start, middle and
/// end at a tie.
fn nearest_zone(offset: i64, start: i64, room: i64) -> Zone {
    [Zone::Start, Zone::Middle, Zone::End]
        .into_iter()
        .min_by_key(|zone| off_zone(offset, start, room, *zone))
        .unwrap_or(Zone::Start)
}

/// How a candidate's marks are compared: the marks, the pack's metric, the instance's template
/// allowance and the clock the comparison's own search limit is read on.
pub struct CalibrationMatching<'a> {
    pub marks: &'a [CalibrationMark<'a>],
    pub metric: MatchMetric,
    pub allowance: TemplateAllowance,
    pub clock: &'a SearchClock,
}

/// A candidate that could not be scored.
#[derive(Debug)]
pub enum CalibrationScoreError {
    /// The frame gate refused the frame under the candidate's rule.
    Refused(Box<ContainedTaskError>),
    /// The frame gate answered no map for the frame under the candidate's rule.
    Unmapped,
    /// The template of the mark `mark` could not be searched.
    Unsearched {
        mark: String,
        error: Box<RecognitionError>,
    },
}

impl CalibrationMatching<'_> {
    /// The candidate of `factor_milli` on its scale frame `scene`, which `map` brought the frame to
    /// (see the module header).
    pub fn score(
        &self,
        factor_milli: u32,
        map: &DisplayMap,
        scene: &Scene,
    ) -> Result<CalibrationPoint, CalibrationScoreError> {
        self.measure(factor_milli, map, scene)
            .map(|measured| measured.point)
    }

    /// [`Self::score`] with where each mark was found.
    fn measure(
        &self,
        factor_milli: u32,
        map: &DisplayMap,
        scene: &Scene,
    ) -> Result<MeasuredCandidate, CalibrationScoreError> {
        self.compare(factor_milli, map, scene, |mark, maps| {
            self.found_once(mark, maps)
        })
    }

    /// Where a sweep's candidate finds `mark` by its score maps `maps`: at the best place of the
    /// whole scale frame, which counts where it reaches the mark's bar and no other place does.
    fn found_once(
        &self,
        mark: &CalibrationMark<'_>,
        maps: &ScaledScoreMaps,
    ) -> RecognitionResult<MarkFound> {
        let best = maps.best()?.matched;
        let places = maps.matches_at_least(self.allowance.bar(mark.threshold), |_| Ok(true))?;
        let matches = maps.suppress_overlaps(places, 0)?.len();
        Ok(MarkFound {
            place: best,
            counts: self.allowance.admits(best.score, mark.threshold) && matches == 1,
        })
    }

    /// The candidate of `factor_milli` on its scale frame `scene` of `map`: each mark compared once
    /// over the whole of it, and found where `find` says by its score maps.
    fn compare(
        &self,
        factor_milli: u32,
        map: &DisplayMap,
        scene: &Scene,
        find: impl Fn(&CalibrationMark<'_>, &ScaledScoreMaps) -> RecognitionResult<MarkFound>,
    ) -> Result<MeasuredCandidate, CalibrationScoreError> {
        let held = self
            .marks
            .iter()
            .all(|mark| mark.fits(scene.width(), scene.height()));
        if self.marks.is_empty() || !held {
            return Ok(MeasuredCandidate {
                point: CalibrationPoint {
                    factor_milli,
                    score: 0.0,
                    qualified: false,
                    misplaced_px: None,
                    misplaced_mark: None,
                },
                places: Vec::new(),
            });
        }
        let mut spectra = RegionSpectra::default();
        let mut lowest: Option<f32> = None;
        let mut qualified = true;
        let mut misplaced: Option<(u32, usize)> = None;
        let mut places = Vec::with_capacity(self.marks.len());
        for (place, mark) in self.marks.iter().enumerate() {
            let searched = |error: RecognitionError| CalibrationScoreError::Unsearched {
                mark: mark.id.to_owned(),
                error: Box::new(error),
            };
            let maps = scene
                .exact_score_maps(
                    mark.template_png,
                    None,
                    self.metric,
                    TemplateMatchTimingStage::Exact,
                    mark.mask,
                    &mark.factors_milli,
                    &mut spectra,
                    self.clock,
                )
                .map_err(searched)?;
            let MarkFound {
                place: found,
                counts,
            } = find(mark, &maps).map_err(searched)?;
            lowest = Some(lowest.map_or(found.score, |low| low.min(found.score)));
            qualified = qualified && counts;
            if let Some(off) = mark.misplaced_px(map, (found.x, found.y))
                && misplaced.is_none_or(|(worst, _)| off > worst)
            {
                misplaced = Some((off, place));
            }
            places.push((found.x, found.y));
        }
        Ok(MeasuredCandidate {
            point: CalibrationPoint {
                factor_milli,
                score: lowest.unwrap_or(0.0),
                qualified,
                misplaced_px: misplaced.map(|(off, _)| off),
                misplaced_mark: misplaced.map(|(_, place)| place),
            },
            places,
        })
    }
}

/// Where a candidate found a mark, and whether that counts as the mark found.
struct MarkFound {
    place: TemplateMatch,
    counts: bool,
}

/// A candidate and the first corner of the place each of its marks was found at on its scale frame,
/// in the marks' order; no place where the scale frame cannot hold their templates.
struct MeasuredCandidate {
    point: CalibrationPoint,
    places: Vec<(i32, i32)>,
}

/// `rule`, a display layout rule of an instance by `factor`, with its factor `factor_milli`: the
/// rule a candidate maps under.
pub fn calibration_layout(
    rule: &StandardPackDisplayLayout,
    factor_milli: u32,
) -> StandardPackDisplayLayout {
    let mut layout = rule.clone();
    layout.scale.by = DisplayScaleBy::Factor;
    layout.scale.factor_milli = Some(factor_milli);
    layout
}

/// A frame read back from its picture (no producer geometry) that a sweep scores: the package's
/// base, the frame, the instance's rule (its factor set to each candidate's,
/// [`calibration_layout`]), the safe area's insets the gate reads under a rule on the safe area,
/// and how its marks are compared.
pub struct CalibrationFrame<'a> {
    pub base: (u32, u32),
    pub scene: &'a Scene,
    pub layout: &'a StandardPackDisplayLayout,
    pub safe_insets: Option<CaptureInsets>,
    pub matching: CalibrationMatching<'a>,
}

impl CalibrationFrame<'_> {
    /// The candidate of `factor_milli`: the frame brought by the frame gate under the rule of that
    /// factor (`lab_scene_under`), then scored on its scale frame ([`CalibrationMatching::score`]).
    pub fn score(&self, factor_milli: u32) -> Result<CalibrationPoint, CalibrationScoreError> {
        let layout = calibration_layout(self.layout, factor_milli);
        let mapped = lab_scene_under(self.base, self.scene, Some(&layout), self.safe_insets)
            .map_err(|refusal| CalibrationScoreError::Refused(Box::new(refusal)))?
            .ok_or(CalibrationScoreError::Unmapped)?;
        self.matching
            .score(factor_milli, &mapped.map, &mapped.scene)
    }
}
