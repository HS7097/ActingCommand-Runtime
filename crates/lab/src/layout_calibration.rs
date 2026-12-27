// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 C4: a saved frame and the feature package for its server. Only the
//! Runtime can take a second frame, adopt a factor or write a calibration fact.

use crate::env_detection::load_scene;
use crate::{ExternallyVerifiedBundle, Lab, LabPorts, OfflineDisplayRule, ProbeSize};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    CaptureInsets, DisplayArea, LabError, LabErrorClass, LabResult, RuntimeErrorCode,
    TemplateAllowance,
};
use actingcommand_display_adapter::{DisplayCode, DisplayLocation};
use actingcommand_execution_kernel::{
    CALIBRATION_STEPS_MILLI, CALIBRATION_TOLERANCE_PX, CalibrationDecision, CalibrationImage,
    CalibrationPlan, CalibrationProbe, CalibrationRefinedPage, PreparedContainedTask,
};
use actingcommand_resource_tooling::read_probe_calibration;
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct LayoutCalibration {
    pub root: PathBuf,
    pub anchor_area: DisplayArea,
    pub insets: CaptureInsets,
    pub limit_s: u32,
    /// Whether the page check compares a template short of its bar a second time, both sides
    /// smoothed: what `execution.smoothed_retry.enabled` is on the Runtime whose run is asked
    /// about. A run judges by that key, and the evaluator's own default is not it.
    pub smoothed_retry: bool,
}

#[derive(Debug, Serialize)]
pub struct LayoutCalibrationCandidate {
    pub status: &'static str,
    pub second_frame_required: bool,
    pub page: String,
    pub marks: Vec<String>,
    pub frame: ProbeSize,
    pub base: ProbeSize,
    pub rule: OfflineDisplayRule,
    pub from_milli: u32,
    pub to_milli: u32,
    pub steps_milli: [u32; 3],
    pub widened: bool,
    pub limit_s: u32,
    pub score: f32,
    pub misplaced_px: u32,
    pub tolerance_px: u32,
    /// Since 0.12.198: what became of each factor the marks' places gave, in the order the pages
    /// were tried, as a run records it (`display_calibration_refined`,
    /// `display_calibration_refinement_refused`); absent where they gave none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refinements: Vec<Outcome>,
    /// Since 0.12.198: whether the page check compared a second time
    /// ([`LayoutCalibration::smoothed_retry`]); a refusal's details say it too.
    pub smoothed_retry: bool,
}

impl<P: LabPorts> Lab<P> {
    /// The explicit calibration mode takes a saved image path, never a capture request.
    pub fn probe_calibration(
        &mut self,
        options: LayoutCalibration,
        scene_path: &Path,
        resources: Arc<ExternallyVerifiedBundle>,
        allowance: TemplateAllowance,
    ) -> LabResult<LayoutCalibrationCandidate> {
        let bundle = Arc::try_unwrap(resources).map_err(|_| {
            LabError::package_invalid("the calibration feature package is held elsewhere too")
        })?;
        let package = PreparedContainedTask::from_bundle(bundle)
            .map_err(|error| LabError::package_invalid(error.to_string()))?
            .with_template_allowance(allowance)
            .with_smoothed_retry(options.smoothed_retry);
        let (declarations, whole_pages) = read_probe_calibration(&options.root, &package)?;
        let scene = load_scene(
            self,
            None,
            Some(scene_path),
            None,
            false,
            Duration::ZERO,
            "calibration requires one saved frame",
        )?;
        let base = package.resolution();
        let frame = (scene.width(), scene.height());
        let plan =
            CalibrationPlan::first_frame(frame, base, options.anchor_area, Some(options.insets))
                .map_err(|error| LabError::usage(error.to_string()))?;
        let (from_milli, to_milli) = plan.range();
        let rule = OfflineDisplayRule {
            factor_milli: from_milli,
            anchor_area: options.anchor_area,
            insets: options.insets,
        };
        let probe = CalibrationProbe {
            package: &package,
            image: CalibrationImage::Saved {
                scene: &scene,
                safe_insets: rule.safe_insets(),
            },
            whole_pages: &whole_pages,
        };
        let limit = Duration::from_secs(u64::from(options.limit_s));
        let started = Instant::now();
        let expired = || {
            LabError::new(
                LabErrorClass::UsageValidation,
                RuntimeErrorCode::ContainedTaskDeadlineExceeded.as_str(),
                format!(
                    "calibration exceeded --sweep-limit-s {}; no candidate",
                    options.limit_s
                ),
                &[],
            )
        };
        let active = || {
            if started.elapsed() >= limit {
                Err(expired())
            } else {
                Ok(())
            }
        };
        let first = probe.first_frame(&declarations, &rule.layout(), &plan, active, |error| {
            let cause = error.outcome();
            LabError::new(
                LabErrorClass::UsageValidation,
                cause.code().as_str(),
                error.to_string(),
                &[],
            )
            .with_details(json!({"outcome": cause.envelope(Detail::Full)}))
        })?;
        // The final page check also consumes the shared budget. No partial answer.
        active()?;
        let refinements = first
            .refinements
            .iter()
            .map(CalibrationRefinedPage::outcome)
            .collect::<Vec<_>>();
        let (page, point, widened) = match first.decision {
            CalibrationDecision::Candidate {
                page,
                point,
                widened,
            } => (page, point, widened),
            CalibrationDecision::Unfinished => return Err(expired()),
            CalibrationDecision::Refused(refusal) => {
                let outcome = refusal.measured(
                    Outcome::new(DisplayCode::MapUnresolved)
                        .display_problem(refusal.problem)
                        .stage(DisplayLocation::Calibration)
                        .frame_width(frame.0)
                        .frame_height(frame.1)
                        .base_width(base.0)
                        .base_height(base.1),
                );
                let mut details = json!({
                    "outcome": outcome.envelope(Detail::Full),
                    "smoothed_retry": options.smoothed_retry
                });
                if !refinements.is_empty() {
                    details["refinements"] = json!(refinements);
                }
                return Err(LabError::new(
                    LabErrorClass::UsageValidation,
                    outcome.code().as_str(),
                    format!(
                        "no first-frame calibration candidate: {}",
                        refusal.problem.as_str()
                    ),
                    &[],
                )
                .with_details(details));
            }
        };
        Ok(LayoutCalibrationCandidate {
            status: "first_frame_candidate",
            second_frame_required: true,
            page: page.page.clone(),
            marks: page.marks.clone(),
            frame: ProbeSize {
                width: frame.0,
                height: frame.1,
            },
            base: ProbeSize {
                width: base.0,
                height: base.1,
            },
            rule: OfflineDisplayRule {
                factor_milli: point.factor_milli,
                ..rule
            },
            from_milli,
            to_milli,
            steps_milli: CALIBRATION_STEPS_MILLI,
            widened,
            limit_s: options.limit_s,
            score: point.score,
            misplaced_px: point.misplaced_px.ok_or_else(|| {
                LabError::device("the placed calibration candidate has no position residual")
            })?,
            tolerance_px: CALIBRATION_TOLERANCE_PX,
            refinements,
            smoothed_retry: options.smoothed_retry,
        })
    }
}
