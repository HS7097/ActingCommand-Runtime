// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, items 1
//! and 3): what the tools read of a package's recognition targets when a game root's
//! `display-calibration.json` names them as its marks
//! ([`actingcommand_contract::DisplayCalibrationPackage`]). The tools check every target;
//! on a run's first frame and a saved frame (C3/C4) the server's feature package supplies
//! the declared marks, with the instance's template variants and allowance.

use super::{
    ContainedTaskError, PreparedContainedTask, contained_task_admission_error,
    recognition_target_id,
};
use crate::codes::ExecutionKernelCode;
use crate::{
    CALIBRATION_TOLERANCE_PX, CalibrationMark, CalibrationMatching, CalibrationPlacement,
    CalibrationPlan, CalibrationPoint, CalibrationSweep, ExternallyVerifiedBundle, LabBaseScene,
    calibration_layout, canonical_page_anchor, lab_scene_under, sweep_calibration,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CaptureInsets, DisplayCalibrationBox, DisplayCalibrationPackage, DisplayCalibrationPage,
    DisplayCalibrationTarget, DisplayCalibrationTemplate, StandardPackDisplayCalibration,
    StandardPackDisplayLayout, StandardPackPageKind, StandardPackPages,
    display_calibration_axis_place,
};
use actingcommand_device::Frame;
use actingcommand_display_adapter::DisplayProblem;
use actingcommand_recognition::{Scene, SearchClock, score_milli};
use actingcommand_recognition_pack::{PackRegion, RecognitionTarget, searched_factors};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

impl PreparedContainedTask {
    /// Workflow #522 C2a: [`Self::describe_path`]'s admission of the package `locator` names,
    /// returning what the tools' check of a `display-calibration.json` reads of it
    /// ([`Self::display_calibration_package`]).
    pub fn describe_display_calibration_path(
        instance_label: &str,
        locator: &std::path::Path,
        deadline: std::time::Instant,
    ) -> Result<DisplayCalibrationPackage, ContainedTaskError> {
        let bundle =
            ExternallyVerifiedBundle::load_metadata_path(instance_label, locator, deadline)
                .map_err(contained_task_admission_error)?;
        Self::from_bundle(bundle)?.display_calibration_package()
    }

    /// Workflow #522 C2a: this package's base and each recognition target of its recognition pack
    /// by id, as a calibration mark reads it: a template target with the factors it is searched
    /// at (`searched_factors`), its search region when that is a rectangle of the base, the size
    /// of its template image and whether it declares its own `display_anchor`; any other target
    /// [`DisplayCalibrationTarget::Other`]. A template image that cannot be read or decoded is
    /// `contained_task_recognition_invalid` naming it.
    pub fn display_calibration_package(
        &self,
    ) -> Result<DisplayCalibrationPackage, ContainedTaskError> {
        self.describe_marks(|_| true)
    }

    /// The run needs the sizes of declared marks alone. In particular an unrelated
    /// template cannot change a calibration refusal.
    pub fn declared_calibration_marks(
        &self,
        declaration: &actingcommand_contract::StandardPackDisplayCalibration,
    ) -> Result<DisplayCalibrationPackage, ContainedTaskError> {
        let ids = declaration
            .pages
            .iter()
            .flat_map(|p| p.marks.iter().map(String::as_str))
            .collect::<std::collections::BTreeSet<_>>();
        self.describe_marks(|id| ids.contains(id))
    }

    fn describe_marks(
        &self,
        include: impl Fn(&str) -> bool,
    ) -> Result<DisplayCalibrationPackage, ContainedTaskError> {
        let mut targets = BTreeMap::new();
        for target in &self.evaluator.pack().targets {
            if !include(recognition_target_id(target)) {
                continue;
            }
            let read = match target {
                RecognitionTarget::Template(template) => {
                    let size = self.evaluator.template_size(template).map_err(|error| {
                        ContainedTaskError::with_detail(
                            ExecutionKernelCode::ContainedTaskRecognitionInvalid.code(),
                            error.message(),
                        )
                    })?;
                    let region = match &template.region {
                        PackRegion::Rect(rect) => Some(DisplayCalibrationBox {
                            x: i64::from(rect.x),
                            y: i64::from(rect.y),
                            width: i64::from(rect.width),
                            height: i64::from(rect.height),
                        }),
                        PackRegion::Keyword(_) | PackRegion::TemplateRelative(_) => None,
                    };
                    DisplayCalibrationTarget::Template(DisplayCalibrationTemplate {
                        factors_milli: searched_factors(template),
                        region,
                        template: size,
                        anchored: template.display_anchor.is_some(),
                    })
                }
                _ => DisplayCalibrationTarget::Other,
            };
            targets.insert(recognition_target_id(target).to_owned(), read);
        }
        Ok(DisplayCalibrationPackage {
            base: self.resolution(),
            targets,
        })
    }

    /// The root classifies the pages; the feature package must recognise that exact set.
    pub fn calibration_whole_pages(&self, pages: &StandardPackPages) -> Option<BTreeSet<String>> {
        let ids = self
            .page_ids()
            .into_iter()
            .map(|page| canonical_page_anchor(self.game(), page))
            .collect::<BTreeSet<_>>();
        if self.execution_mode() != "recognize_only"
            || self.game() != pages.game.as_str()
            || ids
                != pages
                    .pages
                    .iter()
                    .map(|p| p.id.clone())
                    .collect::<BTreeSet<_>>()
        {
            return None;
        }
        Some(
            pages
                .pages
                .iter()
                .filter(|p| p.kind == StandardPackPageKind::Page)
                .map(|p| p.id.clone())
                .collect(),
        )
    }

    /// Ask before scoring even the first factor. Never turn a failed recognition
    /// operation or a broken frame into a zero score.
    fn sweep_display<E>(
        &self,
        image: &CalibrationImage<'_>,
        rule: &StandardPackDisplayLayout,
        ids: &[String],
        plan: &CalibrationPlan,
        mut active: impl FnMut() -> Result<(), E>,
        failure: impl Fn(ContainedTaskError) -> E,
    ) -> Result<CalibrationSweep, E> {
        let pack = self.evaluator.pack();
        let invalid = |detail: String| {
            failure(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskRecognitionInvalid.code(),
                detail,
            ))
        };
        let mut images = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(RecognitionTarget::Template(target)) = pack
                .targets
                .iter()
                .find(|target| recognition_target_id(target) == id)
            else {
                return Err(invalid(format!("not a calibration template: {id}")));
            };
            let PackRegion::Rect(region) = &target.region else {
                return Err(invalid(format!("not a calibration rectangle: {id}")));
            };
            let (png, size) = self
                .evaluator
                .template_image(target)
                .map_err(|error| invalid(error.message().to_owned()))?;
            let (width, height) = self.resolution();
            let base = (
                display_calibration_axis_place(
                    i64::from(region.x),
                    i64::from(region.width),
                    i64::from(size.0),
                    i64::from(width),
                ),
                display_calibration_axis_place(
                    i64::from(region.y),
                    i64::from(region.height),
                    i64::from(size.1),
                    i64::from(height),
                ),
            );
            images.push((target, png, size, base));
        }
        let marks = images
            .iter()
            .map(|(target, bytes, size, base)| {
                CalibrationMark::of(pack, target, bytes, *size, *base)
            })
            .collect::<Vec<_>>();
        let clock = SearchClock::system();
        let matching = CalibrationMatching {
            marks: &marks,
            metric: self.evaluator.default_match_metric(),
            allowance: self.template_allowance(),
            clock: &clock,
        };
        sweep_calibration(
            plan,
            |factor| {
                active()?;
                let layout = calibration_layout(rule, factor);
                let scale = image.under(self, &layout).map_err(&failure)?;
                matching
                    .score(factor, &scale.map, &scale.scene)
                    .map_err(|error| invalid(format!("calibration search: {error:?}")))
            },
            || Ok(false),
        )
    }
}

/// A saved frame has no producer geometry. Both paths use the kernel's frame gate
/// for the map, resampling and placement of the scene under the candidate rule.
pub enum CalibrationImage<'a> {
    Captured(&'a Frame),
    Saved {
        scene: &'a Scene,
        safe_insets: Option<CaptureInsets>,
    },
}

impl CalibrationImage<'_> {
    fn under(
        &self,
        package: &PreparedContainedTask,
        layout: &StandardPackDisplayLayout,
    ) -> Result<LabBaseScene, ContainedTaskError> {
        match self {
            Self::Captured(frame) => {
                let scale = package
                    .control
                    .resolution
                    .validate_frame(frame, Some(layout))?;
                Ok(LabBaseScene {
                    map: *scale.map(),
                    scene: scale.scene()?,
                })
            }
            Self::Saved { scene, safe_insets } => {
                lab_scene_under(package.resolution(), scene, Some(layout), *safe_insets)?
                    .ok_or_else(|| {
                        ContainedTaskError::with_detail(
                            ExecutionKernelCode::ContainedTaskRecognitionInvalid.code(),
                            "no scale frame under the calibration rule",
                        )
                    })
            }
        }
    }
}

/// A candidate is good for this frame only. The run alone can verify a second one.
pub enum CalibrationDecision<'a> {
    Candidate {
        page: &'a DisplayCalibrationPage,
        point: CalibrationPoint,
        widened: bool,
    },
    Refused(CalibrationRefusal<'a>),
    Unfinished,
}

/// Why no declared page gave a candidate, and what was measured on the one page the reason is
/// told of: of several it holds for, the one that came nearest to a candidate, the earlier
/// declared of two alike.
#[derive(Debug)]
pub struct CalibrationRefusal<'a> {
    pub problem: DisplayProblem,
    /// `None` only for a declaration of no page, which its reader refuses.
    pub page: Option<&'a DisplayCalibrationPage>,
    /// The candidate chosen on that page; for `calibration_unmatched`, which chooses none, its
    /// candidate of the highest score.
    pub point: Option<CalibrationPoint>,
    /// For `calibration_unverified`, every page the verification recognised; `None` where no page
    /// was judged.
    pub recognised: Option<Vec<String>>,
}

impl CalibrationRefusal<'_> {
    /// Whether its page came nearer to a candidate than `other`'s: a placement that was not
    /// verified before one out of place, and that before none; of two alike the higher score where
    /// nothing was placed, else the one a placement takes first.
    fn nearer_than(&self, other: &Self) -> bool {
        let reached = |refusal: &Self| match refusal.problem {
            DisplayProblem::CalibrationUnverified => 2,
            DisplayProblem::CalibrationMisplaced => 1,
            _ => 0,
        };
        if other.page.is_none() {
            return true;
        }
        match reached(self).cmp(&reached(other)) {
            Ordering::Less => false,
            Ordering::Greater => true,
            Ordering::Equal => match (&self.point, &other.point) {
                (Some(own), Some(held)) if self.problem == DisplayProblem::CalibrationUnmatched => {
                    own.scores_above(held)
                }
                (Some(own), Some(held)) => own.placed_before(held),
                (own, held) => own.is_some() && held.is_none(),
            },
        }
    }

    /// `outcome` with what was measured, as a run's failure and the layout probe's refusal both
    /// name it: the page, the candidate's factor and its lowest score, how far its farthest mark
    /// lies and which mark that is, and the pages recognised. Ids and geometry, never a pixel.
    /// Where nothing was placed a mark was not found, or not once, so no distance is told.
    pub fn measured(&self, outcome: Outcome) -> Outcome {
        let Some(page) = self.page else {
            return outcome;
        };
        let mut outcome = outcome.page_id(page.page.as_str());
        if let Some(point) = &self.point {
            outcome = outcome
                .factor_milli(point.factor_milli)
                .score_milli(score_milli(point.score));
            if self.problem != DisplayProblem::CalibrationUnmatched
                && let Some(off) = point.misplaced_px
            {
                outcome = outcome.misplaced_px(off);
                if let Some(mark) = point.misplaced_mark.and_then(|place| page.marks.get(place)) {
                    outcome = outcome.target_id(mark.as_str());
                }
            }
        }
        match &self.recognised {
            Some(pages) => outcome.page_ids(pages.iter().map(String::as_str)),
            None => outcome,
        }
    }
}

/// What the feature package's page rules said of one frame under a candidate's factor.
pub struct CalibrationVerification {
    /// The declared page was recognised, and no other whole page.
    pub holds: bool,
    /// Every page recognised, overlays too, in the package's order, without the game's prefix.
    pub recognised: Vec<String>,
}

pub struct CalibrationProbe<'a> {
    pub package: &'a PreparedContainedTask,
    pub image: CalibrationImage<'a>,
    pub whole_pages: &'a BTreeSet<String>,
}

impl CalibrationProbe<'_> {
    /// All page rules apply. Overlays may coexist; another whole page may not.
    pub fn verify(
        &self,
        layout: &StandardPackDisplayLayout,
        page: &str,
    ) -> Result<CalibrationVerification, ContainedTaskError> {
        let pages = self.package.page_ids();
        let scale = self.image.under(self.package, layout)?;
        let recognised = self
            .package
            .matching_pages_on_scene(&scale.scene, &pages)?
            .iter()
            .map(|matched| canonical_page_anchor(self.package.game(), matched))
            .collect::<Vec<_>>();
        let another = |anchor: &String| anchor != page && self.whole_pages.contains(anchor);
        Ok(CalibrationVerification {
            holds: recognised.iter().any(|anchor| anchor == page)
                && !recognised.iter().any(another),
            recognised,
        })
    }

    /// Try declared pages in order. A score peak alone is neither a placement
    /// nor a page match. The caller owns the deadline across all pages. Where none
    /// gives a candidate, the page that came nearest says why, the earlier of two alike.
    pub fn first_frame<'d, E>(
        &self,
        declarations: &'d StandardPackDisplayCalibration,
        rule: &StandardPackDisplayLayout,
        plan: &CalibrationPlan,
        mut active: impl FnMut() -> Result<(), E>,
        failure: impl Fn(ContainedTaskError) -> E,
    ) -> Result<CalibrationDecision<'d>, E> {
        let mut nearest = CalibrationRefusal {
            problem: DisplayProblem::CalibrationUnmatched,
            page: None,
            point: None,
            recognised: None,
        };
        for page in &declarations.pages {
            active()?;
            let sweep = self.package.sweep_display(
                &self.image,
                rule,
                &page.marks,
                plan,
                &mut active,
                &failure,
            )?;
            active()?;
            let (problem, point, recognised) = match sweep.placement(CALIBRATION_TOLERANCE_PX) {
                CalibrationPlacement::Placed(point) => {
                    let mapped = calibration_layout(rule, point.factor_milli);
                    let verified = self.verify(&mapped, &page.page).map_err(&failure)?;
                    if verified.holds {
                        return Ok(CalibrationDecision::Candidate {
                            page,
                            point,
                            widened: sweep.widened,
                        });
                    }
                    (
                        DisplayProblem::CalibrationUnverified,
                        Some(point),
                        Some(verified.recognised),
                    )
                }
                CalibrationPlacement::Misplaced(point) => {
                    (DisplayProblem::CalibrationMisplaced, Some(point), None)
                }
                CalibrationPlacement::Unmatched => {
                    (DisplayProblem::CalibrationUnmatched, sweep.best(), None)
                }
                CalibrationPlacement::Unfinished => return Ok(CalibrationDecision::Unfinished),
            };
            let refusal = CalibrationRefusal {
                problem,
                page: Some(page),
                point,
                recognised,
            };
            if refusal.nearer_than(&nearest) {
                nearest = refusal;
            }
        }
        active()?;
        Ok(CalibrationDecision::Refused(nearest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_told_of_the_page_that_came_nearest() {
        use DisplayProblem::{
            CalibrationMisplaced as Misplaced, CalibrationUnmatched as Unmatched,
            CalibrationUnverified as Unverified,
        };
        let page = DisplayCalibrationPage {
            page: "home".to_owned(),
            marks: vec!["first".to_owned(), "last".to_owned()],
        };
        let refusal = |problem: DisplayProblem, score: f32, off: u32| CalibrationRefusal {
            problem,
            page: Some(&page),
            point: Some(CalibrationPoint {
                factor_milli: 1_750,
                score,
                qualified: problem != Unmatched,
                misplaced_px: Some(off),
                misplaced_mark: Some(1),
            }),
            recognised: None,
        };
        for (nearer, farther) in [
            (refusal(Unverified, 0.96, 2), refusal(Misplaced, 1.0, 3)),
            (refusal(Misplaced, 0.96, 9), refusal(Unmatched, 0.94, 0)),
            (refusal(Unmatched, 0.9, 40), refusal(Unmatched, 0.7, 0)),
            (refusal(Misplaced, 0.96, 3), refusal(Misplaced, 1.0, 7)),
            (refusal(Misplaced, 1.0, 3), refusal(Misplaced, 0.96, 3)),
        ] {
            assert!(
                nearer.nearer_than(&farther) && !farther.nearer_than(&nearer),
                "{nearer:?} before {farther:?}"
            );
            // Of two alike neither comes first, so the page declared earlier stays.
            assert!(!nearer.nearer_than(&nearer), "{nearer:?}");
        }
    }
}
