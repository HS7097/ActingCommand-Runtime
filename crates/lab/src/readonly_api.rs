// SPDX-License-Identifier: AGPL-3.0-only

use actingcommand_device::CaptureBackendConfig;
use actingcommand_recognition::Scene;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub use actingcommand_execution_kernel::{
    ColorEvaluationResponse, DetectPageCheckResponse, DetectPageOutput, DetectPageResponse,
    FrameCoordinates, IsVisibleResponse, PageDetectionResponse, PageEvaluationResponse,
    PageTargetEvaluationResponse, PointResponse, RecognitionCoverageResponse,
    RecognizeClickOnlyResponse, RecognizeEvaluatedResponse, RecognizeResponse,
    RecoveryHintResponse, RectResponse, TargetEvaluationResponse, TemplateEvaluationResponse,
};

pub struct ReadonlyRecognitionInput {
    pub resources: Arc<crate::ExternallyVerifiedBundle>,
    pub scene: Option<Scene>,
    pub scene_path: Option<PathBuf>,
    /// #411 Lab B-2: the earlier frames of an offline frame set, oldest first; `scene` (or
    /// `scene_path`) is its current frame. Empty for one frame. `recognize`, `detect-page`,
    /// `current-page` and `is-visible` evaluate over the whole set.
    pub sample_scenes: Vec<Scene>,
    pub capture_config: Option<CaptureBackendConfig>,
    pub require_fresh: bool,
    pub fresh_delay: Duration,
    /// #479 TPL-ALLOW: the template allowance the reading judges every template comparison
    /// under, so that a saved frame of an instance answers what that instance's runs see
    /// (`detect-page` and `layout probe` take it as `--template-allowance-milli`);
    /// `TemplateAllowance::NONE` judges as before.
    pub template_allowance: actingcommand_recognition_pack::TemplateAllowance,
}

pub struct RecognizeRequest {
    pub input: ReadonlyRecognitionInput,
    pub target: String,
}

pub struct DetectPageRequest {
    pub input: ReadonlyRecognitionInput,
    pub check_pages: bool,
}

pub struct CurrentPageRequest {
    pub input: ReadonlyRecognitionInput,
}

pub struct IsVisibleRequest {
    pub input: ReadonlyRecognitionInput,
    pub target: String,
}
