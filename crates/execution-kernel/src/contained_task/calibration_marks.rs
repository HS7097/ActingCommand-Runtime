// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, items 1
//! and 3): what the tools read of a package's recognition targets when a game root's
//! `display-calibration.json` names them as its marks
//! ([`actingcommand_contract::DisplayCalibrationPackage`]). The tools check every target;
//! at run time (C3) the server's feature package supplies the declared marks, with the
//! instance's template variants and allowance.

use super::{
    ContainedTaskError, PreparedContainedTask, contained_task_admission_error,
    recognition_target_id,
};
use crate::ExternallyVerifiedBundle;
use crate::codes::ExecutionKernelCode;
use crate::{
    CalibrationMark, CalibrationMatching, CalibrationPlan, CalibrationSweep, calibration_layout,
    sweep_calibration,
};
use actingcommand_contract::{
    DisplayCalibrationBox, DisplayCalibrationPackage, DisplayCalibrationTarget,
    DisplayCalibrationTemplate,
};
use actingcommand_contract::{StandardPackDisplayLayout, display_calibration_axis_place};
use actingcommand_device::Frame;
use actingcommand_recognition::SearchClock;
use actingcommand_recognition_pack::{PackRegion, RecognitionTarget, searched_factors};
use std::collections::BTreeMap;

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

    /// Score the declared marks on a run's first frame. The run owns cancellation and
    /// its deadline: ask *before* scoring even the first factor. Never turn a failed
    /// recognition operation or a broken frame into a zero score.
    pub fn sweep_display<E>(
        &self,
        frame: &Frame,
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
                let scale = self
                    .control
                    .resolution
                    .validate_frame(frame, Some(&layout))
                    .map_err(&failure)?;
                let scene = scale.scene().map_err(&failure)?;
                matching
                    .score(factor, scale.map(), &scene)
                    .map_err(|error| invalid(format!("calibration search: {error:?}")))
            },
            || Ok(false),
        )
    }

    /// The same gate and page evaluation as a run, under its candidate rule.
    pub fn calibration_pages_on_frame(
        &self,
        frame: &Frame,
        layout: &StandardPackDisplayLayout,
        pages: &[&str],
    ) -> Result<Vec<String>, ContainedTaskError> {
        let scale = self
            .control
            .resolution
            .validate_frame(frame, Some(layout))?;
        self.matching_pages_on_scene(&scale.scene()?, pages)
    }
}
