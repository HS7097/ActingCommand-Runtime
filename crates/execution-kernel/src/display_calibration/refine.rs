// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522, since 0.12.198 (the coordinator's rulings of 12-28 on the factor the marks'
//! places give; `contracts/display-adapter.md` section 15, "The factor the marks' places give"):
//! the comparison of a template says less exactly how large a page is drawn than where its marks
//! lie. Once a calibration's sweep has placed a candidate every mark of which matched, within the
//! tolerance or beyond it, the marks' places give the factor once more.
//!
//! - **A place.** On the device a mark's middle lies at its anchor plus the factor times its base
//!   offset from the anchor: across and down, the start, the middle or the end of the anchor area,
//!   by the mark's declared anchor, else the one of the three the placed candidate's position
//!   difference was taken from. The middle of the template, not its corner: a template compared at
//!   a factor a little off still lies over the middle of what it matches.
//! - **The factor.** Of every qualifying candidate of the finest step, the least squares over all
//!   its marks and all axes whose base place is known; the mean of those factors, to the nearest
//!   thousandth. Each candidate rounds the places to another grid, so the mean loses most of what
//!   one rounding costs, and nothing is searched again.
//! - **None is given** where a mark one scale-frame pixel off along one axis would move the factor
//!   by more than [`CALIBRATION_LEVER_MILLI`] (every mark lies near its anchor), where the factor
//!   lies more than [`CALIBRATION_REFINE_REACH_MILLI`] from the placed candidate's (the matches are
//!   not to be trusted), outside the widest range of the plan, or is the placed candidate's own,
//!   and on a display that is the base's or a pure scale of it.
//! - **It is measured on the same frame** and stands only by that measure
//!   ([`CalibrationRefinement::refused`]) and the page's own check, which the caller makes. Once:
//!   nothing is given from the refined candidate again.
//! - **There a mark is found by its place** (since 0.12.199; the coordinator's rulings of 12-28 on
//!   finding the marks again): it counts as found where the best of the places that overlap its
//!   own scores no more than [`CALIBRATION_REFINE_DIP_MILLI`] below its bar. The places gave this
//!   factor, and from one factor to the next the scores of the same marks rise and fall by how the
//!   scale frame's pixels happen to fall on them, so a score a little short of a bar the mark
//!   reached under the placed candidate says nothing against it. What else of the frame looks like
//!   the mark is not asked again: the placed candidate found it once. But a base place known on one
//!   axis alone is a strip across the frame, of which one place alone may score so; and a mark no
//!   axis of whose base place is known has no place to be found by, and is found as a sweep's
//!   candidate finds it.
//!
//! The factor is integer arithmetic only, so the same places give the same one on every host.

use super::{
    CALIBRATION_STEPS_MILLI, CALIBRATION_TOLERANCE_PX, CalibrationMark, CalibrationMatching,
    CalibrationPlacement, CalibrationPlan, CalibrationPoint, CalibrationScoreError,
    CalibrationSweep, MarkFound, nearest_zone, sweep_calibration,
};
use crate::LabBaseScene;
use actingcommand_contract::{DisplayMapKind, TemplateAllowance};
use actingcommand_display_adapter::{Anchor, DisplayMap, DisplayProblem, Zone};
use actingcommand_recognition::{RecognitionResult, ScaledMatch, ScaledScoreMaps, Scene};
use std::collections::BTreeMap;

/// The most, in thousandths, the factor the marks' places give may move when one mark lies one
/// scale-frame pixel off along one axis: half the sweep's middle step.
pub const CALIBRATION_LEVER_MILLI: u32 = CALIBRATION_STEPS_MILLI[1] / 2;
/// The farthest, in thousandths, that factor may lie from the placed candidate's: the sweep's
/// coarsest step.
pub const CALIBRATION_REFINE_REACH_MILLI: u32 = CALIBRATION_STEPS_MILLI[0];
/// How far, in thousandths of a score, a mark may score below its bar under that factor and still
/// count as found at its place: more than the score of one mark rises and falls between
/// neighbouring factors by how the scale frame samples it.
pub const CALIBRATION_REFINE_DIP_MILLI: u32 = 50;

/// A calibration's sweep of one page's marks, the placement it gives within the tolerance, and the
/// factor the marks' places gave beside it, measured; `None` where they gave none.
#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationMeasurement {
    pub sweep: CalibrationSweep,
    pub placement: CalibrationPlacement,
    pub refinement: Option<CalibrationRefinement>,
}

/// The candidate the sweep placed (within the tolerance or beyond it) and the one of the factor
/// the marks' places gave, whose marks are found by their places (see the module header): it
/// qualifies when each of them is, and its score is the lowest they score there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalibrationRefinement {
    pub scored: CalibrationPoint,
    pub refined: CalibrationPoint,
}

impl CalibrationRefinement {
    /// The lowest score of the marks under the refined candidate; `None` where its scale frame
    /// cannot hold their templates, so that none was measured. The marks gave a factor, so an axis
    /// of a base place is known, and a candidate that measured them has a position difference.
    pub fn refined_score(&self) -> Option<f32> {
        self.refined.misplaced_px.map(|_| self.refined.score)
    }

    /// Why the refined candidate does not stand by its own measure: a mark not found
    /// (`calibration_unmatched`), or its farthest mark beyond the tolerance or farther than the
    /// placed candidate's (`calibration_misplaced`). `None`: only the page's check is left.
    pub fn refused(&self) -> Option<DisplayProblem> {
        if !self.refined.qualified {
            return Some(DisplayProblem::CalibrationUnmatched);
        }
        let stands = match (self.refined.misplaced_px, self.scored.misplaced_px) {
            (Some(refined), Some(scored)) => refined <= CALIBRATION_TOLERANCE_PX.min(scored),
            (Some(refined), None) => refined <= CALIBRATION_TOLERANCE_PX,
            (None, _) => false,
        };
        (!stands).then_some(DisplayProblem::CalibrationMisplaced)
    }
}

/// Where one candidate's marks were found: the first corner of each one's template on the scale
/// frame of `map`, in the marks' order.
struct FoundMarks {
    map: DisplayMap,
    places: Vec<(i32, i32)>,
}

impl CalibrationMatching<'_> {
    /// The calibration of one frame by these marks: the sweep of `plan`, its placement, and the
    /// factor the marks' places give, measured as one more candidate by a rule of its own, so also
    /// where the sweep measured that factor. `scale` brings the frame under the rule of a factor;
    /// it is asked for each candidate, the refined one too, and says by its error when the time is
    /// up, which ends the whole.
    pub fn calibrate<E>(
        &self,
        plan: &CalibrationPlan,
        mut scale: impl FnMut(u32) -> Result<LabBaseScene, E>,
        unscored: impl Fn(CalibrationScoreError) -> E,
    ) -> Result<CalibrationMeasurement, E> {
        let mut found = BTreeMap::new();
        let sweep = sweep_calibration(
            plan,
            |factor| -> Result<CalibrationPoint, E> {
                let frame = scale(factor)?;
                let measured = self
                    .measure(factor, &frame.map, &frame.scene)
                    .map_err(&unscored)?;
                found.insert(
                    factor,
                    FoundMarks {
                        map: frame.map,
                        places: measured.places,
                    },
                );
                Ok(measured.point)
            },
            || Ok(false),
        )?;
        let placement = sweep.placement(CALIBRATION_TOLERANCE_PX);
        let scored = match placement {
            CalibrationPlacement::Placed(point) | CalibrationPlacement::Misplaced(point) => point,
            CalibrationPlacement::Unmatched | CalibrationPlacement::Unfinished => {
                return Ok(CalibrationMeasurement {
                    sweep,
                    placement,
                    refinement: None,
                });
            }
        };
        let refinement = match factor_by_places(self.marks, plan, &sweep, &scored, &found) {
            None => None,
            Some(factor) => {
                let frame = scale(factor)?;
                let refined = self
                    .score_by_places(factor, &frame.map, &frame.scene)
                    .map_err(&unscored)?;
                Some(CalibrationRefinement { scored, refined })
            }
        };
        Ok(CalibrationMeasurement {
            sweep,
            placement,
            refinement,
        })
    }

    /// The candidate of `factor_milli`, a factor the marks' places gave, on its scale frame `scene`
    /// of `map`, its marks found by their places (see the module header).
    fn score_by_places(
        &self,
        factor_milli: u32,
        map: &DisplayMap,
        scene: &Scene,
    ) -> Result<CalibrationPoint, CalibrationScoreError> {
        self.compare(factor_milli, map, scene, |mark, maps| {
            self.found_in_its_place(mark, map, maps)
        })
        .map(|measured| measured.point)
    }

    /// Where `mark` is found by its place under `map`: at the best of the places that overlap its
    /// own, which counts where it reaches the lowered bar, and for a mark whose base place is known
    /// on one axis alone, where no other place along that strip reaches it too. Where it does not
    /// reach it and the best place of the whole scale frame reaches the mark's bar itself, the mark
    /// lies there, out of place.
    fn found_in_its_place(
        &self,
        mark: &CalibrationMark<'_>,
        map: &DisplayMap,
        maps: &ScaledScoreMaps,
    ) -> RecognitionResult<MarkFound> {
        if mark.base_place == (None, None) {
            return self.found_once(mark, maps);
        }
        let lowered = TemplateAllowance::from_milli(
            self.allowance
                .milli()
                .saturating_add(CALIBRATION_REFINE_DIP_MILLI),
        );
        let near = |found: ScaledMatch| Ok(mark.overlaps_its_place(map, &found.matched));
        let selection = maps.select(0.0, near)?;
        let own = selection.accepted.map(|found| found.matched);
        if let Some(own) = own
            && lowered.admits(own.score, mark.threshold)
        {
            let alone = match mark.base_place {
                (Some(_), Some(_)) => true,
                _ => {
                    let strip = maps.matches_at_least(lowered.bar(mark.threshold), near)?;
                    maps.suppress_overlaps(strip, 0)?.len() == 1
                }
            };
            return Ok(MarkFound {
                place: own,
                counts: alone,
            });
        }
        let best = selection.best.matched;
        let elsewhere = self.allowance.admits(best.score, mark.threshold);
        Ok(MarkFound {
            place: own.filter(|_| !elsewhere).unwrap_or(best),
            counts: elsewhere,
        })
    }
}

/// The factor, in thousandths, the places of `marks` give (see the module header) beside `scored`,
/// the candidate `sweep` placed; `None` where they give none.
fn factor_by_places(
    marks: &[CalibrationMark<'_>],
    plan: &CalibrationPlan,
    sweep: &CalibrationSweep,
    scored: &CalibrationPoint,
    found: &BTreeMap<u32, FoundMarks>,
) -> Option<u32> {
    let placed = found.get(&scored.factor_milli)?;
    if placed.map.kind() != DisplayMapKind::Translate {
        return None;
    }
    let offsets = marks
        .iter()
        .zip(&placed.places)
        .enumerate()
        .flat_map(|(mark, (declared, place))| mark_offsets(mark, declared, &placed.map, *place))
        .collect::<Vec<_>>();
    if scored.factor_milli > factor_limit(&offsets) {
        return None;
    }
    let solved = sweep
        .finest
        .iter()
        .filter(|point| point.qualified)
        .filter_map(|point| found.get(&point.factor_milli))
        .filter_map(|candidate| solved_millionths(marks, &offsets, candidate))
        .collect::<Vec<_>>();
    let count = i128::try_from(solved.len())
        .ok()
        .filter(|count| *count > 0)?;
    let factor = u32::try_from(nearest(solved.iter().sum(), count * 1_000)).ok()?;
    let (from, to) = plan.wide().unwrap_or(plan.range());
    let taken = factor != scored.factor_milli
        && factor.abs_diff(scored.factor_milli) <= CALIBRATION_REFINE_REACH_MILLI
        && (from..=to).contains(&factor);
    taken.then_some(factor)
}

/// One of the two axes of a frame.
#[derive(Debug, Clone, Copy)]
enum Axis {
    Across,
    Down,
}

/// How a mark lies in the base along one axis: which mark, along which axis, by which third of the
/// anchor area, and twice the offset of its template's middle from that anchor in base pixels
/// (twice, so that a middle on a half pixel stays whole).
struct MarkOffset {
    mark: usize,
    axis: Axis,
    zone: Zone,
    doubled: i64,
}

impl MarkOffset {
    /// The offset of the mark `mark`, whose template of `side` starts at `at` of a base `base` long
    /// along `axis`, from the anchor of `zone`.
    fn of(mark: usize, axis: Axis, zone: Zone, (at, side): (i64, u32), base: i64) -> Self {
        Self {
            mark,
            axis,
            zone,
            doubled: 2 * at + i64::from(side) - halves(zone) * base,
        }
    }
}

/// One axis of a map: where the anchor area starts on the scale frame and how long it is, the
/// base's length, and how many device pixels the scale frame's length shows.
struct AxisSpan {
    start: i64,
    length: i64,
    base: i64,
    device: i64,
    scaled: i64,
}

impl AxisSpan {
    fn of(map: &DisplayMap, axis: Axis) -> Self {
        let (area, frame, base) = (map.anchor_area(), map.frame_area(), map.base());
        // The frame as the scale frame shows it: a quarter turn swaps the delivered sides.
        let (across, down) = match map.turn() {
            Some(_) => (map.frame().height(), map.frame().width()),
            None => (map.frame().width(), map.frame().height()),
        };
        match axis {
            Axis::Across => Self {
                start: area.x - frame.x,
                length: area.width,
                base: i64::from(base.width()),
                device: i64::from(across),
                scaled: frame.width,
            },
            Axis::Down => Self {
                start: area.y - frame.y,
                length: area.height,
                base: i64::from(base.height()),
                device: i64::from(down),
                scaled: frame.height,
            },
        }
    }
}

/// Where a third's anchor lies along a length, in halves of it.
const fn halves(zone: Zone) -> i64 {
    match zone {
        Zone::Start => 0,
        Zone::Middle => 1,
        Zone::End => 2,
    }
}

/// The offsets of the mark `mark`, declared as `declared` and found at `place` of the scale frame
/// of `map`, along each axis its base place is known on.
fn mark_offsets(
    mark: usize,
    declared: &CalibrationMark<'_>,
    map: &DisplayMap,
    place: (i32, i32),
) -> impl Iterator<Item = MarkOffset> {
    let zones = declared.anchor.map(|anchor| Anchor::from(anchor).zones());
    let offset = |axis: Axis, at: i64, found: i32, side: u32, zone: Option<Zone>| {
        let span = AxisSpan::of(map, axis);
        let zone = zone.unwrap_or_else(|| {
            nearest_zone(i64::from(found) - at, span.start, span.length - span.base)
        });
        MarkOffset::of(mark, axis, zone, (at, side), span.base)
    };
    let across = declared.base_place.0.map(|at| {
        let zone = zones.map(|(zone, _)| zone);
        offset(Axis::Across, at, place.0, declared.template.0, zone)
    });
    let down = declared.base_place.1.map(|at| {
        let zone = zones.map(|(_, zone)| zone);
        offset(Axis::Down, at, place.1, declared.template.1, zone)
    });
    across.into_iter().chain(down)
}

/// The largest factor, in thousandths, the marks lie far enough from their anchors to tell; 0 where
/// every one lies on its anchor or none has a base place. By least squares the factor `f` is the
/// sum of place times offset over the sum of the offsets' squares, so one place a scale-frame pixel
/// off (`f` device pixels) moves it by `f` times its offset over that sum: by no more than
/// [`CALIBRATION_LEVER_MILLI`] thousandths for the largest offset, or the marks give no factor.
fn factor_limit(offsets: &[MarkOffset]) -> u32 {
    let doubled = |offset: &MarkOffset| i128::from(offset.doubled);
    let largest = offsets
        .iter()
        .map(|offset| doubled(offset).abs())
        .max()
        .unwrap_or(0);
    if largest == 0 {
        return 0;
    }
    let squares = offsets
        .iter()
        .map(|offset| doubled(offset) * doubled(offset))
        .sum::<i128>();
    // `f * offset <= lever * squares`, both sides fourfold: the offsets are doubled.
    let limit = i128::from(CALIBRATION_LEVER_MILLI) * squares / (2 * largest);
    u32::try_from(limit).unwrap_or(u32::MAX)
}

/// The largest factor, in thousandths, at which `marks` on a base of `base` (width, height) tell
/// the factor by their places, for the tools that see no display: each mark by its declared anchor,
/// else by the thirds the middle of its template lies in, as the display adapter places a box
/// without one. 0: at none, as where no mark has a base place.
pub fn calibration_factor_limit(marks: &[CalibrationMark<'_>], base: (u32, u32)) -> u32 {
    let offsets = marks
        .iter()
        .enumerate()
        .flat_map(|(mark, declared)| {
            let zones = declared.anchor.map(|anchor| Anchor::from(anchor).zones());
            let offset = |axis: Axis, at: i64, side: u32, base: u32, zone: Option<Zone>| {
                let zone = zone.unwrap_or_else(|| Zone::of_centre(at, i64::from(side), base));
                MarkOffset::of(mark, axis, zone, (at, side), i64::from(base))
            };
            let across = declared.base_place.0.map(|at| {
                let zone = zones.map(|(zone, _)| zone);
                offset(Axis::Across, at, declared.template.0, base.0, zone)
            });
            let down = declared.base_place.1.map(|at| {
                let zone = zones.map(|(_, zone)| zone);
                offset(Axis::Down, at, declared.template.1, base.1, zone)
            });
            across.into_iter().chain(down)
        })
        .collect::<Vec<_>>();
    factor_limit(&offsets)
}

/// The factor, in millionths, by which the marks of one candidate lie nearest to where they were
/// found on the device, by least squares; `None` where it is out of any measure.
fn solved_millionths(
    marks: &[CalibrationMark<'_>],
    offsets: &[MarkOffset],
    found: &FoundMarks,
) -> Option<i128> {
    let (across, down) = (
        AxisSpan::of(&found.map, Axis::Across),
        AxisSpan::of(&found.map, Axis::Down),
    );
    let (mut sum_across, mut sum_down, mut squares) = (0_i128, 0_i128, 0_i128);
    for offset in offsets {
        let (mark, place) = (marks.get(offset.mark)?, found.places.get(offset.mark)?);
        let (at, side, span, sum) = match offset.axis {
            Axis::Across => (place.0, mark.template.0, &across, &mut sum_across),
            Axis::Down => (place.1, mark.template.1, &down, &mut sum_down),
        };
        let middle = 2 * i64::from(at) + i64::from(side);
        let anchor = 2 * span.start + halves(offset.zone) * span.length;
        let doubled = i128::from(offset.doubled);
        *sum += i128::from(middle - anchor) * doubled;
        squares += doubled * doubled;
    }
    // A scale-frame pixel is `device / scaled` device pixels of its axis, which the rounding of
    // the scale frame's size leaves a little off the candidate's factor and off the other axis's.
    let product = |left: i64, right: i64| i128::from(left) * i128::from(right);
    let above = sum_across * product(across.device, down.scaled)
        + sum_down * product(down.device, across.scaled);
    let below = squares * product(across.scaled, down.scaled);
    (below > 0).then(|| nearest(above * 1_000_000, below))
}

/// `above / below` to the nearest whole number, halves up, for a positive `below`.
fn nearest(above: i128, below: i128) -> i128 {
    (2 * above + below).div_euclid(2 * below)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Marks at `offsets` base pixels from their anchors along one axis each.
    fn at(offsets: &[i64]) -> Vec<MarkOffset> {
        offsets
            .iter()
            .enumerate()
            .map(|(mark, offset)| MarkOffset {
                mark,
                axis: Axis::Across,
                zone: Zone::Middle,
                doubled: 2 * offset,
            })
            .collect()
    }

    /// The bound the contract states: a pixel may move the factor by 0.005. One mark alone needs an
    /// offset of 200 times the factor, two as far apart half of it each, on either side of their
    /// anchors, four a quarter; near marks beside a far one add little.
    #[test]
    fn a_mark_alone_needs_two_hundred_times_the_factor() {
        let cases: [(u32, &[i64], bool); 13] = [
            (2_000, &[400], true),
            (2_000, &[399], false),
            (1_500, &[-300], true),
            (1_500, &[-299], false),
            (2_000, &[200, -200], true),
            (2_000, &[199, 199], false),
            (2_000, &[100, 100, -100, -100], true),
            (2_000, &[99, 99, -99, -99], false),
            (2_000, &[400, 30], true),
            (2_000, &[380, 90], true),
            (2_000, &[380, 80], false),
            (2_000, &[0, 0], false),
            (2_000, &[], false),
        ];
        for (factor, offsets, enough) in cases {
            let limit = factor_limit(&at(offsets));
            assert_eq!(factor <= limit, enough, "{factor} {offsets:?}: {limit}");
        }
    }
}
