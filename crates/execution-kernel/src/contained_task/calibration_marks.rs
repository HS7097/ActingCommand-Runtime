// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, items 1
//! and 3): what the tools read of a package's recognition targets when a game root's
//! `display-calibration.json` names them as its marks
//! ([`actingcommand_contract::DisplayCalibrationPackage`]). Only the tools' check of that file
//! (`standard-pack check`, `package bundle --display-calibration`) reads it, through
//! [`PreparedContainedTask::describe_display_calibration_path`]; no run reads it.

use super::{
    ContainedTaskError, PreparedContainedTask, contained_task_admission_error,
    recognition_target_id,
};
use crate::ExternallyVerifiedBundle;
use crate::codes::ExecutionKernelCode;
use actingcommand_contract::{
    DisplayCalibrationBox, DisplayCalibrationPackage, DisplayCalibrationTarget,
    DisplayCalibrationTemplate,
};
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
        let mut targets = BTreeMap::new();
        for target in &self.evaluator.pack().targets {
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
}
