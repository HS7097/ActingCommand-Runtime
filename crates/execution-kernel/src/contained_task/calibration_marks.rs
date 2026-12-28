// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, items 1
//! and 3): what the tools read of a package's recognition targets when a game root's
//! `display-calibration.json` names them as its marks
//! ([`actingcommand_contract::DisplayCalibrationPackage`]). The tools check every target;
//! on a run's first frame and a saved frame (C3/C4) the server's feature package supplies
//! the declared marks, with the instance's template variants and allowance.

use super::{
    ContainedTaskError, PreparedContainedTask, contained_task_admission_error, first_failed_target,
    recognition_target_id, target_score_milli,
};
use crate::codes::ExecutionKernelCode;
use crate::{
    CalibrationMark, CalibrationMatching, CalibrationMeasurement, CalibrationPlacement,
    CalibrationPlan, CalibrationPoint, CalibrationRefinement, ExternallyVerifiedBundle,
    LabBaseScene, calibration_factor_limit, calibration_layout, canonical_page_anchor,
    lab_scene_under,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CaptureInsets, DisplayCalibrationBox, DisplayCalibrationPackage, DisplayCalibrationPage,
    DisplayCalibrationTarget, DisplayCalibrationTemplate, StandardPackDisplayCalibration,
    StandardPackDisplayLayout, StandardPackPageKind, StandardPackPages,
    display_calibration_axis_place,
};
use actingcommand_device::Frame;
use actingcommand_display_adapter::{DisplayCode, DisplayProblem};
use actingcommand_page_detector::{PageEvaluation, PageTargetRole};
use actingcommand_recognition::{Scene, SearchClock, score_milli};
use actingcommand_recognition_pack::{
    PackRegion, RecognitionTarget, TemplateTarget, UnmetTarget, UnmetTargetProblem,
    searched_factors,
};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

impl PreparedContainedTask {
    /// Workflow #522 C2a: [`Self::describe_path`]'s admission of the package `locator` names, for
    /// what the tools' check of a `display-calibration.json` reads of it: its targets
    /// ([`Self::display_calibration_package`]) and, since 0.12.198, how large a factor the places
    /// of a page's marks tell ([`Self::calibration_factor_limit`]).
    pub fn load_display_calibration_path(
        instance_label: &str,
        locator: &std::path::Path,
        deadline: std::time::Instant,
    ) -> Result<Self, ContainedTaskError> {
        let bundle =
            ExternallyVerifiedBundle::load_metadata_path(instance_label, locator, deadline)
                .map_err(contained_task_admission_error)?;
        Self::from_bundle(bundle)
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

    /// Ask before scoring even the first factor, and before the factor the marks' places
    /// give. Never turn a failed recognition operation or a broken frame into a zero score.
    fn measure_marks<E>(
        &self,
        image: &CalibrationImage<'_>,
        rule: &StandardPackDisplayLayout,
        ids: &[String],
        plan: &CalibrationPlan,
        mut active: impl FnMut() -> Result<(), E>,
        failure: impl Fn(ContainedTaskError) -> E,
    ) -> Result<CalibrationMeasurement, E> {
        let images = self.mark_images(ids).map_err(&failure)?;
        let marks = self.calibration_marks(&images);
        let clock = SearchClock::system();
        let matching = CalibrationMatching {
            marks: &marks,
            metric: self.evaluator.default_match_metric(),
            allowance: self.template_allowance(),
            clock: &clock,
        };
        matching.calibrate(
            plan,
            |factor| {
                active()?;
                let layout = calibration_layout(rule, factor);
                image.under(self, &layout).map_err(&failure)
            },
            |error| failure(marks_invalid(format!("calibration search: {error:?}"))),
        )
    }

    /// The template marks `ids` of this package's recognition pack, in that order, each with its
    /// template's image and its base place as its search box tells it.
    fn mark_images(&self, ids: &[String]) -> Result<Vec<MarkImage<'_>>, ContainedTaskError> {
        let (width, height) = self.resolution();
        ids.iter()
            .map(|id| {
                let Some(RecognitionTarget::Template(target)) = self
                    .evaluator
                    .pack()
                    .targets
                    .iter()
                    .find(|target| recognition_target_id(target) == id)
                else {
                    return Err(marks_invalid(format!("not a calibration template: {id}")));
                };
                let PackRegion::Rect(region) = &target.region else {
                    return Err(marks_invalid(format!("not a calibration rectangle: {id}")));
                };
                let (png, size) = self
                    .evaluator
                    .template_image(target)
                    .map_err(|error| marks_invalid(error.message().to_owned()))?;
                let base_place = (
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
                Ok(MarkImage {
                    target,
                    png,
                    size,
                    base_place,
                })
            })
            .collect()
    }

    /// `images` as a calibration compares them.
    fn calibration_marks<'a>(&self, images: &'a [MarkImage<'a>]) -> Vec<CalibrationMark<'a>> {
        let pack = self.evaluator.pack();
        images
            .iter()
            .map(|image| {
                CalibrationMark::of(pack, image.target, &image.png, image.size, image.base_place)
            })
            .collect()
    }

    /// Since 0.12.198: the largest factor, in thousandths, at which the places of the template
    /// marks `ids` tell the factor ([`calibration_factor_limit`]); 0 at none.
    pub fn calibration_factor_limit(&self, ids: &[String]) -> Result<u32, ContainedTaskError> {
        let images = self.mark_images(ids)?;
        Ok(calibration_factor_limit(
            &self.calibration_marks(&images),
            self.resolution(),
        ))
    }

    /// Since 0.12.198: the first target that kept the page of `evaluation` from being recognised
    /// ([`first_failed_target`]) and why; `None` for a page that was.
    fn unmet_target(&self, evaluation: &PageEvaluation) -> Option<UnmetTarget> {
        let target = first_failed_target(evaluation)?;
        if target.role == PageTargetRole::Forbidden {
            return Some(UnmetTarget {
                target_id: target.target_id.clone(),
                problem: UnmetTargetProblem::ForbiddenPassed,
                score_milli: target_score_milli(&target.evaluation),
            });
        }
        self.evaluator.unmet_target(&target.evaluation)
    }
}

/// `outcome` with the target that kept a page from being recognised, why, and its score or
/// confidence. The target's id, a word and a number: never a text that was read.
fn with_unmet_target(outcome: Outcome, unmet: Option<&UnmetTarget>) -> Outcome {
    let Some(unmet) = unmet else {
        return outcome;
    };
    let outcome = outcome
        .unmet_target_id(unmet.target_id.as_str())
        .unmet_target_problem(unmet.problem);
    match unmet.score_milli {
        Some(score) => outcome.unmet_target_score_milli(score),
        None => outcome,
    }
}

/// One template mark of a package as a calibration reads it.
struct MarkImage<'a> {
    target: &'a TemplateTarget,
    png: Vec<u8>,
    size: (u32, u32),
    base_place: (Option<i64>, Option<i64>),
}

fn marks_invalid(detail: String) -> ContainedTaskError {
    ContainedTaskError::with_detail(
        ExecutionKernelCode::ContainedTaskRecognitionInvalid.code(),
        detail,
    )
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

/// What a calibration found on one frame: what it decided, and every factor the marks' places gave
/// on the way (since 0.12.198), in the order the pages were tried.
pub struct CalibrationFirstFrame<'a> {
    pub decision: CalibrationDecision<'a>,
    pub refinements: Vec<CalibrationRefinedPage<'a>>,
}

/// The factor the places of a page's marks gave beside the candidate its sweep placed, and what
/// became of it.
#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationRefinedPage<'a> {
    pub page: &'a DisplayCalibrationPage,
    pub refinement: CalibrationRefinement,
    /// Why it was not taken and the placed candidate stands: it did not match, it lies no nearer
    /// (`CalibrationRefinement::refused`), or the page's rules did not recognise the page alone
    /// under it. `None` where it was taken.
    pub refused: Option<DisplayProblem>,
    /// The target that kept the page from being recognised under it, where one did.
    pub unmet: Option<UnmetTarget>,
}

impl CalibrationRefinedPage<'_> {
    /// What a run records of it: `display_calibration_refined`, or
    /// `display_calibration_refinement_refused` with the reason; both the page, the placed
    /// candidate's factor and how far its farthest mark lies, and the same of the factor the
    /// places gave (no distance where a mark was not found) with the lowest score of its marks
    /// (since 0.12.199; none where none was measured), and the target that kept the page from being
    /// recognised, where one did.
    pub fn outcome(&self) -> Outcome {
        let CalibrationRefinement { scored, refined } = &self.refinement;
        let mut outcome = match self.refused {
            None => Outcome::new(DisplayCode::CalibrationRefined),
            Some(problem) => {
                Outcome::new(DisplayCode::CalibrationRefinementRefused).display_problem(problem)
            }
        }
        .page_id(self.page.page.as_str())
        .factor_milli(scored.factor_milli)
        .refined_factor_milli(refined.factor_milli);
        if let Some(off) = scored.misplaced_px {
            outcome = outcome.misplaced_px(off);
        }
        if refined.qualified
            && let Some(off) = refined.misplaced_px
        {
            outcome = outcome.refined_misplaced_px(off);
        }
        if let Some(score) = self.refinement.refined_score() {
            outcome = outcome.refined_score_milli(score_milli(score));
        }
        with_unmet_target(outcome, self.unmet.as_ref())
    }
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
    /// Since 0.12.198, for `calibration_unverified`: the target that kept the declared page from
    /// being recognised; `None` where that page was and another whole page too, or no page was
    /// judged.
    pub unmet: Option<UnmetTarget>,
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
    /// lies and which mark that is, the pages recognised, and the target that kept the page from
    /// being one of them. Ids, words and numbers, never a pixel nor a text that was read.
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
        if let Some(pages) = &self.recognised {
            outcome = outcome.page_ids(pages.iter().map(String::as_str));
        }
        with_unmet_target(outcome, self.unmet.as_ref())
    }
}

/// What the feature package's page rules said of one frame under a candidate's factor.
pub struct CalibrationVerification {
    /// The declared page was recognised, and no other whole page.
    pub holds: bool,
    /// Every page recognised, overlays too, in the package's order, without the game's prefix.
    pub recognised: Vec<String>,
    /// The first target that kept the declared page from being recognised, where it was not.
    pub unmet: Option<UnmetTarget>,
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
        let evaluations = self
            .package
            .page_evaluations_on_scene(&scale.scene, &pages)?;
        let anchor = |evaluation: &PageEvaluation| {
            canonical_page_anchor(self.package.game(), &evaluation.page_id)
        };
        let recognised = evaluations
            .iter()
            .filter(|evaluation| evaluation.matched)
            .map(anchor)
            .collect::<Vec<_>>();
        let another = |anchor: &String| anchor != page && self.whole_pages.contains(anchor);
        Ok(CalibrationVerification {
            holds: recognised.iter().any(|anchor| anchor == page)
                && !recognised.iter().any(another),
            recognised,
            unmet: evaluations
                .iter()
                .find(|evaluation| !evaluation.matched && anchor(evaluation) == page)
                .and_then(|evaluation| self.package.unmet_target(evaluation)),
        })
    }

    /// Try declared pages in order. A score peak alone is neither a placement
    /// nor a page match. The caller owns the deadline across all pages. Where none
    /// gives a candidate, the page that came nearest says why, the earlier of two alike.
    ///
    /// Since 0.12.198 the factor the marks' places give is tried before the placed candidate,
    /// within the tolerance or beyond it: it is the page's candidate where it stands by its own
    /// measure and the page's rules hold under it, and otherwise the placed one is judged as if
    /// there had been none.
    pub fn first_frame<'d, E>(
        &self,
        declarations: &'d StandardPackDisplayCalibration,
        rule: &StandardPackDisplayLayout,
        plan: &CalibrationPlan,
        mut active: impl FnMut() -> Result<(), E>,
        failure: impl Fn(ContainedTaskError) -> E,
    ) -> Result<CalibrationFirstFrame<'d>, E> {
        let mut nearest = CalibrationRefusal {
            problem: DisplayProblem::CalibrationUnmatched,
            page: None,
            point: None,
            recognised: None,
            unmet: None,
        };
        let mut refinements = Vec::new();
        for page in &declarations.pages {
            active()?;
            let measured = self.package.measure_marks(
                &self.image,
                rule,
                &page.marks,
                plan,
                &mut active,
                &failure,
            )?;
            active()?;
            let widened = measured.sweep.widened;
            if let Some(refinement) = measured.refinement {
                let point = refinement.refined;
                let (refused, unmet) = match refinement.refused() {
                    Some(problem) => (Some(problem), None),
                    None => {
                        let mapped = calibration_layout(rule, point.factor_milli);
                        let verified = self.verify(&mapped, &page.page).map_err(&failure)?;
                        let refused =
                            (!verified.holds).then_some(DisplayProblem::CalibrationUnverified);
                        (refused, verified.unmet)
                    }
                };
                refinements.push(CalibrationRefinedPage {
                    page,
                    refinement,
                    refused,
                    unmet,
                });
                if refused.is_none() {
                    return Ok(CalibrationFirstFrame {
                        decision: CalibrationDecision::Candidate {
                            page,
                            point,
                            widened,
                        },
                        refinements,
                    });
                }
                active()?;
            }
            let (problem, point, verified) = match measured.placement {
                CalibrationPlacement::Placed(point) => {
                    let mapped = calibration_layout(rule, point.factor_milli);
                    let verified = self.verify(&mapped, &page.page).map_err(&failure)?;
                    if verified.holds {
                        return Ok(CalibrationFirstFrame {
                            decision: CalibrationDecision::Candidate {
                                page,
                                point,
                                widened,
                            },
                            refinements,
                        });
                    }
                    (
                        DisplayProblem::CalibrationUnverified,
                        Some(point),
                        Some(verified),
                    )
                }
                CalibrationPlacement::Misplaced(point) => {
                    (DisplayProblem::CalibrationMisplaced, Some(point), None)
                }
                CalibrationPlacement::Unmatched => (
                    DisplayProblem::CalibrationUnmatched,
                    measured.sweep.best(),
                    None,
                ),
                CalibrationPlacement::Unfinished => {
                    return Ok(CalibrationFirstFrame {
                        decision: CalibrationDecision::Unfinished,
                        refinements,
                    });
                }
            };
            let (recognised, unmet) = match verified {
                Some(verified) => (Some(verified.recognised), verified.unmet),
                None => (None, None),
            };
            let refusal = CalibrationRefusal {
                problem,
                page: Some(page),
                point,
                recognised,
                unmet,
            };
            if refusal.nearer_than(&nearest) {
                nearest = refusal;
            }
        }
        active()?;
        Ok(CalibrationFirstFrame {
            decision: CalibrationDecision::Refused(nearest),
            refinements,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::DisplayArea;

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
            unmet: None,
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

    /// The pictures of the test below: a package of base 176x72 on a frame of 288x82.
    mod drawn {
        use super::super::super::{TaskControl, TaskProgram};
        use super::*;
        use actingcommand_device::{CaptureBackendName, PixelFormat};
        use actingcommand_page_detector::{PageDetector, PageSet};
        use actingcommand_recognition_pack::{
            AssetResolver, RecognitionEvaluator, RecognitionPack, RecognitionPackResult,
        };
        use serde_json::{Value, json};
        use std::sync::Arc;

        pub const BASE: (u32, u32) = (176, 72);
        pub const FRAME: (u32, u32) = (288, 82);
        pub const HOME: [u8; 3] = [255, 0, 0];
        pub const AWAY: [u8; 3] = [0, 0, 255];
        /// A mark's side in the base, 3x3 cells of 5x5.
        const SIDE: u32 = 15;
        const BACKGROUND: [u8; 3] = [128; 3];
        type Picture = [&'static str; 3];
        type Pixel = (u32, u32);
        /// Each mark: its picture, its base place, and the device pixel it is drawn from at 6/5.
        const MARKS: [(&str, Picture, Pixel, Pixel); 3] = [
            ("first", ["#.#", ".##", "#.."], (143, 8), (175, 10)),
            ("second", ["##.", "..#", ".#."], (18, 49), (95, 54)),
            ("third", [".#.", "#..", "#.#"], (143, 49), (175, 54)),
        ];

        pub fn marks() -> Vec<String> {
            MARKS.map(|(id, ..)| id.to_owned()).to_vec()
        }

        fn cell(picture: Picture, x: u32, y: u32) -> [u8; 3] {
            let white = picture[(y / 5) as usize].as_bytes()[(x / 5) as usize] == b'#';
            [if white { 255 } else { 0 }; 3]
        }

        fn image((width, height): (u32, u32), pixel: impl Fn(u32, u32) -> [u8; 3]) -> Frame {
            let mut pixels = Vec::with_capacity((width * height * 3) as usize);
            for y in 0..height {
                for x in 0..width {
                    pixels.extend(pixel(x, y));
                }
            }
            Frame::from_pixels(
                width,
                height,
                pixels,
                PixelFormat::Rgb8,
                CaptureBackendName::FixtureSimulation,
            )
            .expect("a picture")
        }

        /// The frame that shows the marks, and in its first corner the page's colour `page`.
        pub fn frame(page: [u8; 3]) -> Frame {
            let of = |from: u32, at: u32| {
                at.checked_sub(from)
                    .map(|off| (2 * off + 1) * 5 / 12)
                    .filter(|pixel| *pixel < SIDE)
            };
            image(FRAME, |x, y| {
                if x < 4 && y < 4 {
                    return page;
                }
                MARKS
                    .into_iter()
                    .find_map(|(_, picture, _, from)| {
                        Some(cell(picture, of(from.0, x)?, of(from.1, y)?))
                    })
                    .unwrap_or(BACKGROUND)
            })
        }

        #[derive(Debug)]
        struct Templates;

        impl AssetResolver for Templates {
            fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
                let (_, picture, ..) = MARKS
                    .into_iter()
                    .find(|(id, ..)| path.strip_suffix(".png") == Some(*id))
                    .expect("a mark's template");
                let png = image((SIDE, SIDE), |x, y| cell(picture, x, y))
                    .png_for_artifact()
                    .expect("its PNG");
                Ok(png)
            }
        }

        /// The box a recording declares around a crop on one axis: 48 more on each side, held to
        /// the base.
        fn grown(at: u32, base: u32) -> (u32, u32) {
            let from = at.saturating_sub(48);
            (from, (at + SIDE + 48).min(base) - from)
        }

        /// A package whose two pages are told by the first pixel's colour; its marks declare no
        /// anchor.
        pub fn package() -> PreparedContainedTask {
            let space = json!({"width": BASE.0, "height": BASE.1});
            let colour = |id: &str, expected: [u8; 3]| {
                json!({"type": "color", "id": id, "expected": expected,
                       "region": {"x": 0, "y": 0, "width": 1, "height": 1}})
            };
            let templates = MARKS.map(|(id, _, at, _)| {
                let ((x, width), (y, height)) = (grown(at.0, BASE.0), grown(at.1, BASE.1));
                json!({"type": "template", "id": id, "template_path": format!("{id}.png"),
                       "threshold": 0.87,
                       "region": {"x": x, "y": y, "width": width, "height": height}})
            });
            let targets = [colour("page/home", HOME), colour("page/away", AWAY)]
                .into_iter()
                .chain(templates)
                .collect::<Vec<Value>>();
            let pack: RecognitionPack = serde_json::from_value(json!({
                "schema_version": "0.7", "game": "neutral", "server": "test",
                "coordinate_space": space,
                "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
                "targets": targets
            }))
            .expect("recognition pack");
            let evaluator = RecognitionEvaluator::with_asset_resolver(pack, Arc::new(Templates))
                .expect("recognition evaluator");
            let page_set: PageSet = serde_json::from_value(json!({
                "schema_version": "0.3",
                "pages": [{"id": "neutral/home", "required": ["page/home"]},
                          {"id": "neutral/away", "required": ["page/away"]}]
            }))
            .expect("page set");
            let detector = PageDetector::new(page_set).expect("page detector");
            detector.validate(&evaluator).expect("page targets");
            let control: TaskControl = serde_json::from_value(json!({
                "schema_version": "Lab-1y.control.v1", "package_id": "neutral.test.features",
                "execution_mode": "navigable_route", "game": "neutral", "server": "test",
                "resolution": space, "entry_task_id": "task", "capture_interval_ms": 1,
                "step_timeout_ms": 1_000, "timeout_ms": 5_000
            }))
            .expect("task control");
            let program: TaskProgram = serde_json::from_value(json!({
                "schema_version": "0.6", "task_id": "task", "game": "neutral",
                "server_scope": ["test"], "coordinate_space": space, "target_page": "home",
                "operations": [{"id": "return", "from": "away", "to": "home",
                                "click": {"kind": "point", "x": 1, "y": 0},
                                "unguarded_trusted_coordinate": true}]
            }))
            .expect("task program");
            PreparedContainedTask {
                control,
                program,
                evaluator,
                detector,
                entry_page: None,
                scheduling_outcome: None,
                post_admission_ocr: None,
                post_admission_fields: None,
                entry_count: 1,
                task_count: 1,
            }
        }
    }

    /// Since 0.12.198 (`contracts/display-adapter.md` section 15, "The factor the marks' places
    /// give"): the marks are laid out by 1.2226, the first's and the third's middle 184 device
    /// pixels from the left edge and 150.5 of the base, the second's as far from the right one, and
    /// drawn 6/5 as large, whose score places a factor several pixels out of place.
    /// - A captured frame and the same frame read back from its picture are measured alike, as a
    ///   run and the layout probe do: the factor the places give is the candidate.
    /// - Where the other page shows, that factor's page check fails: it is refused
    ///   `calibration_unverified`, and the frame is refused as before, `calibration_misplaced`,
    ///   told of the candidate the sweep placed.
    #[test]
    fn the_factor_of_the_marks_places_is_a_saved_frames_too_and_needs_the_page() {
        /// The calibration of `image` by `declared` as a run and the layout probe call it.
        fn first_frame<'d>(
            package: &PreparedContainedTask,
            declared: &'d StandardPackDisplayCalibration,
            image: CalibrationImage<'_>,
        ) -> CalibrationFirstFrame<'d> {
            let whole_pages = BTreeSet::from(["home".to_owned(), "away".to_owned()]);
            let plan =
                CalibrationPlan::first_frame(drawn::FRAME, drawn::BASE, DisplayArea::Screen, None)
                    .expect("a plan");
            let rule: StandardPackDisplayLayout = serde_json::from_value(serde_json::json!({
                "schema_version": "actingcommand.display-layout.v1", "game": "neutral",
                "scale": {"by": "height", "area": "screen"}, "anchor_area": "screen",
                "correction": {"radius_px": 0}
            }))
            .expect("a display rule");
            CalibrationProbe {
                package,
                image,
                whole_pages: &whole_pages,
            }
            .first_frame(
                declared,
                &rule,
                &plan,
                || Ok::<(), std::convert::Infallible>(()),
                |error| panic!("the frame is measured: {error}"),
            )
            .unwrap_or_else(|never| match never {})
        }
        fn read_back(frame: &Frame) -> Scene {
            Scene::from_rgb8(frame.width, frame.height, &frame.pixels).expect("the saved frame")
        }
        let package = drawn::package();
        let declared = StandardPackDisplayCalibration {
            game: "neutral".to_owned(),
            pages: vec![DisplayCalibrationPage {
                page: "home".to_owned(),
                marks: drawn::marks(),
            }],
        };

        let home = drawn::frame(drawn::HOME);
        let captured = first_frame(&package, &declared, CalibrationImage::Captured(&home));
        let scene = read_back(&home);
        let saved = first_frame(
            &package,
            &declared,
            CalibrationImage::Saved {
                scene: &scene,
                safe_insets: None,
            },
        );
        assert_eq!(captured.refinements, saved.refinements);
        for first in [captured, saved] {
            let [taken] = first.refinements.as_slice() else {
                panic!("one factor of the places: {:?}", first.refinements);
            };
            let CalibrationRefinement { scored, refined } = taken.refinement;
            assert_eq!(taken.refused, None, "{taken:?}");
            assert!(scored.misplaced_px.is_some_and(|off| off > 2), "{taken:?}");
            assert!((1220..=1224).contains(&refined.factor_milli), "{taken:?}");
            assert!(
                refined.misplaced_px.is_some_and(|off| off <= 1),
                "{taken:?}"
            );
            assert_eq!(
                taken.outcome().code().as_str(),
                "display_calibration_refined"
            );
            match first.decision {
                CalibrationDecision::Candidate { point, .. } => assert_eq!(point, refined),
                CalibrationDecision::Refused(refusal) => panic!("a candidate: {refusal:?}"),
                CalibrationDecision::Unfinished => panic!("a candidate: unfinished"),
            }
        }

        let away = drawn::frame(drawn::AWAY);
        let first = first_frame(&package, &declared, CalibrationImage::Captured(&away));
        let [refused] = first.refinements.as_slice() else {
            panic!("one factor of the places: {:?}", first.refinements);
        };
        assert_eq!(
            refused.refused,
            Some(DisplayProblem::CalibrationUnverified),
            "{refused:?}"
        );
        assert_eq!(
            refused.outcome().code().as_str(),
            "display_calibration_refinement_refused"
        );
        let CalibrationDecision::Refused(refusal) = first.decision else {
            panic!("the other page gives no candidate");
        };
        assert_eq!(refusal.problem, DisplayProblem::CalibrationMisplaced);
        assert_eq!(
            refusal.point,
            Some(refused.refinement.scored),
            "{refusal:?}"
        );
    }
}
