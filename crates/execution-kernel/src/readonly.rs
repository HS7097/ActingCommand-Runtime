// SPDX-License-Identifier: AGPL-3.0-only

//! Pure read-only recognition decisions over caller-supplied resources and scenes.

use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{EnvResolved, NeedsDetection};
use actingcommand_page_detector::{PageDetector, PageTargetEvaluation, TimedPageEvaluation};
use actingcommand_recognition::{MatchMetric, Scene};
use actingcommand_recognition_pack::{
    PackRect, RecognitionEvaluator, TargetEvaluation, TargetKind,
};
use serde::Serialize;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

pub type ReadonlyRecognitionResult<T> = Result<T, ReadonlyRecognitionError>;

/// Reuses the production evaluator for a source already proved by the ledger owner.
pub fn evaluate_saved_artifact_ocr(
    bundle: &crate::ExternallyVerifiedBundle,
    png: &[u8],
    dimensions: (u32, u32),
    target: &str,
    deadline: std::time::Instant,
) -> ReadonlyRecognitionResult<actingcommand_recognition_pack::OcrObservationEvaluation> {
    let actual = actingcommand_device::capture::parse_png_dimensions(png)
        .map_err(|error| ReadonlyRecognitionError::new(error.to_string()))?;
    if actual != dimensions
        || u64::from(actual.0)
            .checked_mul(u64::from(actual.1))
            .is_none_or(|pixels| pixels > 16 * 1024 * 1024)
    {
        return Err(ReadonlyRecognitionError::new(
            "saved frame dimensions invalid",
        ));
    }
    let scene =
        Scene::from_png(png).map_err(|error| ReadonlyRecognitionError::new(error.to_string()))?;
    let evaluator = bundle
        .loaded_bundle()
        .evaluator()
        .ok_or_else(|| ReadonlyRecognitionError::new("contained OCR evaluator missing"))?;
    let timeout_ms = u64::try_from(
        deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_millis(),
    )
    .map_err(|error| ReadonlyRecognitionError::new(error.to_string()))?;
    evaluator
        .evaluate_ocr_observation_with_timeout(&scene, target, timeout_ms)
        .map_err(pack_error)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadonlyRecognitionError {
    message: String,
    conflicting_pages: Option<Vec<String>>,
    ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
}

impl ReadonlyRecognitionError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            conflicting_pages: None,
            ppocr_diagnostics: Vec::new(),
        }
    }

    fn page_conflict(conflicting_pages: Vec<String>) -> Self {
        Self {
            message: format!("multiple pages matched: {}", conflicting_pages.join(", ")),
            conflicting_pages: Some(conflicting_pages),
            ppocr_diagnostics: Vec::new(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn ppocr_diagnostics(&self) -> &actingcommand_contract::PpocrDiagnostics {
        &self.ppocr_diagnostics
    }

    pub fn with_ppocr_diagnostics(
        mut self,
        diagnostics: actingcommand_contract::PpocrDiagnostics,
    ) -> Self {
        self.ppocr_diagnostics.extend(diagnostics);
        self
    }

    pub fn conflicting_pages(&self) -> Option<&[String]> {
        self.conflicting_pages.as_deref()
    }
}

impl fmt::Display for ReadonlyRecognitionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "readonly recognition error: {}", self.message)
    }
}

impl Error for ReadonlyRecognitionError {}

/// Side-effect-free recognition engine owned by the production execution domain.
pub struct ReadonlyRecognitionEngine {
    evaluator: RecognitionEvaluator,
    env_resolved: Vec<EnvResolved>,
}

impl ReadonlyRecognitionEngine {
    pub fn new(evaluator: RecognitionEvaluator, env_resolved: Vec<EnvResolved>) -> Self {
        Self {
            evaluator,
            env_resolved,
        }
    }

    pub fn target_requires_scene(&self, target: &str) -> ReadonlyRecognitionResult<bool> {
        self.evaluator
            .target_kind(target)
            .map(|kind| kind != TargetKind::ClickOnly)
            .map_err(pack_error)
    }

    pub fn recognize(
        &self,
        target: &str,
        scene: Option<&Scene>,
    ) -> ReadonlyRecognitionResult<RecognizeResponse> {
        self.recognize_frames(target, &scene.into_iter().collect::<Vec<_>>())
    }

    /// #411 Lab B-2: [`Self::recognize`] over `frames`, oldest first, the last the current frame
    /// (none for a click-only target): target consensus reads the last frames it requires.
    pub fn recognize_frames(
        &self,
        target: &str,
        frames: &[&Scene],
    ) -> ReadonlyRecognitionResult<RecognizeResponse> {
        if !self.target_requires_scene(target)? {
            let click = self
                .evaluator
                .get_click_target(target)
                .map_err(pack_error)?;
            return Ok(RecognizeResponse::ClickOnly(RecognizeClickOnlyResponse {
                target: target.to_string(),
                kind: "click_only".to_string(),
                evaluated: false,
                click: rect_response(click),
                match_metric: match_metric_name(self.evaluator.default_match_metric()).to_string(),
                env_resolved: self.env_resolved.clone(),
            }));
        }

        let evaluation = frame_context(&self.evaluator, frames)?
            .evaluate_target(target)
            .map_err(pack_error)?;
        let evaluation_response = target_evaluation_response(&evaluation);
        Ok(RecognizeResponse::Evaluated(Box::new(
            RecognizeEvaluatedResponse {
                target: target.to_string(),
                passed: evaluation.passed,
                message: evaluation.message.clone(),
                matched_rect: evaluation_response.matched_rect,
                template: evaluation_response.template,
                color: evaluation_response.color,
                evaluation: evaluation_response,
                match_metric: match_metric_name(self.evaluator.default_match_metric()).to_string(),
                needs_detection: (!evaluation.passed)
                    .then(|| {
                        needs_detection(
                            "recognize",
                            SharedCode::TargetBelowThreshold.code(),
                            target,
                            &self.env_resolved,
                        )
                    })
                    .flatten(),
                env_resolved: self.env_resolved.clone(),
                recognition_coverage: recognition_coverage(&self.evaluator, frames.len()),
                frame_coordinates: None,
            },
        )))
    }

    pub fn detect_page(
        &self,
        detector: &PageDetector,
        scene: Option<&Scene>,
        check_pages: bool,
    ) -> ReadonlyRecognitionResult<DetectPageOutput> {
        self.detect_page_frames(
            detector,
            &scene.into_iter().collect::<Vec<_>>(),
            check_pages,
        )
    }

    /// #411 Lab B-2: [`Self::detect_page`] over `frames`, oldest first, the last the current
    /// frame (none with `check_pages`).
    pub fn detect_page_frames(
        &self,
        detector: &PageDetector,
        frames: &[&Scene],
        check_pages: bool,
    ) -> ReadonlyRecognitionResult<DetectPageOutput> {
        detector.validate(&self.evaluator).map_err(page_error)?;
        if check_pages {
            return Ok(DetectPageOutput {
                response: DetectPageResponse::Check(DetectPageCheckResponse {
                    check_pages: "passed".to_string(),
                }),
                env_resolved: self.env_resolved.clone(),
            });
        }
        let response = detect_current_page_frames(
            &self.evaluator,
            detector,
            frames,
            "detect-page",
            self.env_resolved.clone(),
        )?;
        Ok(DetectPageOutput {
            response: DetectPageResponse::Detection(Box::new(response)),
            env_resolved: self.env_resolved.clone(),
        })
    }

    pub fn current_page(
        &self,
        detector: &PageDetector,
        scene: &Scene,
    ) -> ReadonlyRecognitionResult<PageDetectionResponse> {
        self.current_page_frames(detector, &[scene])
    }

    /// #411 Lab B-2: [`Self::current_page`] over `frames`, oldest first, the last the current
    /// frame.
    pub fn current_page_frames(
        &self,
        detector: &PageDetector,
        frames: &[&Scene],
    ) -> ReadonlyRecognitionResult<PageDetectionResponse> {
        detector.validate(&self.evaluator).map_err(page_error)?;
        detect_current_page_frames(
            &self.evaluator,
            detector,
            frames,
            "current-page",
            self.env_resolved.clone(),
        )
    }

    pub fn is_visible(
        &self,
        target: &str,
        scene: Option<&Scene>,
    ) -> ReadonlyRecognitionResult<IsVisibleResponse> {
        self.is_visible_frames(target, &scene.into_iter().collect::<Vec<_>>())
    }

    /// #411 Lab B-2: [`Self::is_visible`] over `frames`, oldest first, the last the current
    /// frame.
    pub fn is_visible_frames(
        &self,
        target: &str,
        frames: &[&Scene],
    ) -> ReadonlyRecognitionResult<IsVisibleResponse> {
        if !self.target_requires_scene(target)? {
            return Err(ReadonlyRecognitionError::new(format!(
                "target '{target}' is click-only and cannot be evaluated for visibility"
            )));
        }
        let evaluation = frame_context(&self.evaluator, frames)?
            .evaluate_target(target)
            .map_err(pack_error)?;
        Ok(IsVisibleResponse {
            target: target.to_string(),
            visible: evaluation.passed,
            evaluation: target_evaluation_response(&evaluation),
            match_metric: match_metric_name(self.evaluator.default_match_metric()).to_string(),
            needs_detection: (!evaluation.passed)
                .then(|| {
                    needs_detection(
                        "is-visible",
                        SharedCode::TargetBelowThreshold.code(),
                        target,
                        &self.env_resolved,
                    )
                })
                .flatten(),
            env_resolved: self.env_resolved.clone(),
            recognition_coverage: recognition_coverage(&self.evaluator, frames.len()),
            frame_coordinates: None,
        })
    }
}

/// #411 Lab B-2: the evaluation context of `frames` (oldest first, the last the current frame),
/// over which target consensus reads the last frames it requires, as the task path's
/// observation does; one frame is the single-frame context, and no frame is refused.
fn frame_context<'a>(
    evaluator: &'a RecognitionEvaluator,
    frames: &[&'a Scene],
) -> ReadonlyRecognitionResult<actingcommand_recognition_pack::SceneEvaluation<'a>> {
    required_scene(frames.last().copied())?;
    evaluator
        .scene_context_with_samples(frames)
        .map_err(pack_error)
}

/// #411 Lab B-2: `recognition_coverage` of an answer over `provided` frames when the pack
/// declares target consensus; none otherwise, so a single-frame answer is unchanged.
fn recognition_coverage(
    evaluator: &RecognitionEvaluator,
    provided: usize,
) -> Option<RecognitionCoverageResponse> {
    (!evaluator.pack().target_consensus.is_empty()).then(|| RecognitionCoverageResponse {
        provided_frames: provided,
        required_frames: evaluator.target_sample_frames(),
        aggregation: "production_owner".to_string(),
    })
}

pub fn detect_current_page(
    evaluator: &RecognitionEvaluator,
    detector: &PageDetector,
    scene: &Scene,
    command: &str,
    env_resolved: Vec<EnvResolved>,
) -> ReadonlyRecognitionResult<PageDetectionResponse> {
    detect_current_page_frames(evaluator, detector, &[scene], command, env_resolved)
}

/// #411 Lab B-2: [`detect_current_page`] over `frames`, oldest first, the last the current
/// frame: every page target reads the frame set, target consensus its last required frames.
pub fn detect_current_page_frames(
    evaluator: &RecognitionEvaluator,
    detector: &PageDetector,
    frames: &[&Scene],
    command: &str,
    env_resolved: Vec<EnvResolved>,
) -> ReadonlyRecognitionResult<PageDetectionResponse> {
    let evaluations = detector
        .evaluate_all_timed_in_context(&frame_context(evaluator, frames)?)
        .map_err(page_error)?;
    let diagnostics: actingcommand_contract::PpocrDiagnostics = evaluations
        .iter()
        .flat_map(|page| page.evaluation.ppocr_diagnostics())
        .collect();
    let conflicting_pages = evaluations
        .iter()
        .filter(|evaluation| evaluation.evaluation.matched)
        .map(|evaluation| evaluation.evaluation.page_id.clone())
        .collect::<Vec<_>>();
    if conflicting_pages.len() > 1 {
        return Err(ReadonlyRecognitionError::page_conflict(conflicting_pages)
            .with_ppocr_diagnostics(diagnostics));
    }
    let matched = evaluations
        .iter()
        .find(|evaluation| evaluation.evaluation.matched);
    let page = matched
        .map(|evaluation| evaluation.evaluation.page_id.clone())
        .unwrap_or_else(|| "standby".to_string());
    let standby = matched.is_none();
    Ok(PageDetectionResponse {
        page: page.clone(),
        matched: !standby,
        standby,
        evaluations: evaluations
            .iter()
            .map(page_evaluation_response)
            .collect::<ReadonlyRecognitionResult<Vec<_>>>()
            .map_err(|error| error.with_ppocr_diagnostics(diagnostics.clone()))?,
        recovery_hint: standby.then(|| RecoveryHintResponse {
            action: "wake_safe_point".to_string(),
            point: PointResponse { x: 300, y: 2 },
            note: "CLI does not click automatically".to_string(),
        }),
        req_id: None,
        reco_id: None,
        needs_detection: standby
            .then(|| {
                needs_detection(
                    command,
                    SharedCode::CurrentPageUnknown.code(),
                    &page,
                    &env_resolved,
                )
            })
            .flatten(),
        env_resolved,
        recognition_coverage: recognition_coverage(evaluator, frames.len()),
        frame_coordinates: None,
    })
}

pub fn needs_detection(
    command: &str,
    reason: Code,
    subject: &str,
    values: &[EnvResolved],
) -> Option<NeedsDetection> {
    if values.is_empty() {
        return None;
    }
    Some(NeedsDetection {
        status: "needs_detection".to_string(),
        reason: reason.as_str().to_string(),
        command: Some(command.to_string()),
        subject: Some(subject.to_string()),
        detector_ids: values
            .iter()
            .map(|value| value.detector_id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        keys: values.to_vec(),
        recommended_action: "run_detect".to_string(),
    })
}

pub fn target_evaluation_response(evaluation: &TargetEvaluation) -> TargetEvaluationResponse {
    TargetEvaluationResponse {
        target: evaluation.id.clone(),
        kind: format!("{:?}", evaluation.kind),
        passed: evaluation.passed,
        message: evaluation.message.clone(),
        matched_rect: matched_rect(evaluation),
        template: evaluation
            .template
            .map(|template| TemplateEvaluationResponse {
                x: template.x,
                y: template.y,
                width: template.width,
                height: template.height,
                score: template.score,
                raw_score: template.raw_score,
                threshold: template.threshold,
                allowance: template.allowance,
                smoothed: template.smoothed,
            }),
        color: evaluation.color.map(|color| ColorEvaluationResponse {
            distance: color.distance,
            max_distance: color.max_distance,
            mean: color.mean,
            expected: color.expected,
            region: color.region.map(rect_response),
            expected_index: color.expected_index,
        }),
        color_share: evaluation.color_share.clone(),
    }
}

/// The rectangle an answer names for a target: a template's matched rectangle, passed or not, as
/// before; #463 RG-1: for an OCR target with `locate` that passed, the box of the text it found,
/// where a click that follows the text starts, taken from the function the run takes it from
/// ([`crate::contained_task::located_text_box`]): the declared cell holding the found block, else
/// the block, in the frame's coordinates as a template's. An OCR target that did not pass, and
/// every other target, names none.
fn matched_rect(evaluation: &TargetEvaluation) -> Option<RectResponse> {
    match evaluation.template {
        Some(template) => Some(RectResponse {
            x: template.x,
            y: template.y,
            width: template.width,
            height: template.height,
        }),
        None if evaluation.kind == TargetKind::Ocr && evaluation.passed => {
            crate::contained_task::located_text_box(evaluation).map(rect_response)
        }
        None => None,
    }
}

pub fn rect_response(rect: PackRect) -> RectResponse {
    RectResponse {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

fn required_scene(scene: Option<&Scene>) -> ReadonlyRecognitionResult<&Scene> {
    scene.ok_or_else(|| ReadonlyRecognitionError::new("recognition scene is required"))
}

fn page_evaluation_response(
    timed_evaluation: &TimedPageEvaluation,
) -> ReadonlyRecognitionResult<PageEvaluationResponse> {
    let evaluation = &timed_evaluation.evaluation;
    let evaluation_duration_ms =
        u64::try_from(timed_evaluation.duration.as_millis()).map_err(|_| {
            ReadonlyRecognitionError::new(format!(
                "page evaluation evaluation_duration_ms exceeds u64 for '{}': {}",
                evaluation.page_id,
                timed_evaluation.duration.as_millis()
            ))
        })?;
    Ok(PageEvaluationResponse {
        page: evaluation.page_id.clone(),
        matched: evaluation.matched,
        message: evaluation.message.clone(),
        evaluation_duration_ms,
        any_of_passed: evaluation.any_of_passed,
        any_of_total: evaluation.any_of_total,
        targets: evaluation
            .target_results
            .iter()
            .map(page_target_evaluation_response)
            .collect(),
    })
}

fn page_target_evaluation_response(
    evaluation: &PageTargetEvaluation,
) -> PageTargetEvaluationResponse {
    PageTargetEvaluationResponse {
        id: evaluation.target_id.clone(),
        role: format!("{:?}", evaluation.role),
        passed: evaluation.passed,
        message: evaluation.message.clone(),
        actual: evaluation.clone(),
    }
}

fn match_metric_name(metric: MatchMetric) -> &'static str {
    match metric {
        MatchMetric::CrossCorrelationNormalized => "ccorr_normed",
        MatchMetric::CorrelationCoefficientNormalized => "ccoeff_normed",
    }
}

fn page_error(error: actingcommand_page_detector::PageDetectorError) -> ReadonlyRecognitionError {
    ReadonlyRecognitionError::new(error.to_string())
        .with_ppocr_diagnostics(error.ppocr_diagnostics())
}

fn pack_error(
    error: actingcommand_recognition_pack::RecognitionPackError,
) -> ReadonlyRecognitionError {
    ReadonlyRecognitionError::new(error.to_string())
        .with_ppocr_diagnostics(error.ppocr_diagnostics().clone())
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum RecognizeResponse {
    ClickOnly(RecognizeClickOnlyResponse),
    Evaluated(Box<RecognizeEvaluatedResponse>),
}

#[derive(Debug, Clone, Serialize)]
pub struct RecognizeClickOnlyResponse {
    pub target: String,
    pub kind: String,
    pub evaluated: bool,
    pub click: RectResponse,
    pub match_metric: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env_resolved: Vec<EnvResolved>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecognizeEvaluatedResponse {
    pub target: String,
    pub passed: bool,
    pub message: String,
    pub matched_rect: Option<RectResponse>,
    pub template: Option<TemplateEvaluationResponse>,
    pub color: Option<ColorEvaluationResponse>,
    pub evaluation: TargetEvaluationResponse,
    pub match_metric: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env_resolved: Vec<EnvResolved>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_detection: Option<NeedsDetection>,
    /// #411 Lab B-2: present when the pack declares target consensus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recognition_coverage: Option<RecognitionCoverageResponse>,
    /// Workflow #392 DA-5 (the train): present when the scene was reduced to the package's base,
    /// in its base form ([`FrameCoordinates::Base`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_coordinates: Option<FrameCoordinates>,
}

/// Workflow #392 DA-5, the train of DA-5ab and DA-5cd (`contracts/display-adapter.md` sections 11
/// and 12; Workflow #410 item 1): `frame_coordinates`, the coordinate system of the frame an answer
/// was decided on, built here and nowhere else, in its two forms; `applies_to` names the `do`
/// arguments that take coordinates in it.
/// - [`Self::Device`], a frame as it is: `{device_pixels: [width, height], orientation,
///   applies_to}`, byte for byte what `observe` and `do` answered before DA-5.
/// - [`Self::Base`], a frame (a live capture or a stored image) reduced to its package's base:
///   `{space: "base", base_pixels: [width, height], reduced_from: [width, height], orientation,
///   applies_to}`; every rectangle and point of the answer is the base's.
/// - [`Self::ScaleFrame`] (Workflow #392 DA-2b-C1b, `contracts/display-adapter.md` section 11, "On
///   a translation"), a live frame the Runtime projected on the scale frame of a translation:
///   `{space: "scale_frame", scale_frame_pixels: [width, height], base_pixels: [width, height],
///   reduced_from: [width, height], orientation, applies_to}`; every rectangle and point of its
///   projection is the scale frame's, and `applies_to` names the `do` arguments that act on it, an
///   element of the projection (`target`) and a declared operation (`operation`): a coordinate
///   press is refused there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum FrameCoordinates {
    Device {
        device_pixels: [u32; 2],
        orientation: &'static str,
        applies_to: [&'static str; 3],
    },
    Base {
        space: &'static str,
        base_pixels: [u32; 2],
        reduced_from: [u32; 2],
        orientation: &'static str,
        applies_to: [&'static str; 3],
    },
    ScaleFrame {
        space: &'static str,
        scale_frame_pixels: [u32; 2],
        base_pixels: [u32; 2],
        reduced_from: [u32; 2],
        orientation: &'static str,
        applies_to: [&'static str; 2],
    },
}

/// The `do` arguments whose coordinates are in an answer's [`FrameCoordinates`].
const COORDINATE_INPUTS: [&str; 3] = ["tap", "tap_rect", "swipe"];

/// Workflow #392 DA-2b-C1b: the `do` arguments that act on a projection of a translation's scale
/// frame ([`FrameCoordinates::ScaleFrame`]): an element of it and a declared operation.
const SCALE_FRAME_INPUTS: [&str; 2] = ["target", "operation"];

impl FrameCoordinates {
    /// A `width` x `height` frame as it is.
    pub fn of_frame(width: u32, height: u32) -> Self {
        Self::Device {
            device_pixels: [width, height],
            orientation: frame_orientation(width, height),
            applies_to: COORDINATE_INPUTS,
        }
    }

    /// A frame of `device` size (width, height) for a package of base `base`: the frame as it is
    /// when it is the base's size ([`Self::of_frame`]), otherwise the frame reduced to the base
    /// from `device`.
    pub fn observed(base: (u32, u32), device: (u32, u32)) -> Self {
        if base == device {
            return Self::of_frame(device.0, device.1);
        }
        Self::Base {
            space: "base",
            base_pixels: [base.0, base.1],
            reduced_from: [device.0, device.1],
            orientation: frame_orientation(base.0, base.1),
            applies_to: COORDINATE_INPUTS,
        }
    }

    /// Workflow #392 DA-2b-C1b (`contracts/display-adapter.md` section 11, "On a translation"): a
    /// live frame of `device` size (width, height) the Runtime projected for a package of base
    /// `base` on a projection frame of `projection` size. Under the identity and a pure scale the
    /// projection's frame is the base, and the statement is [`Self::observed`]'s, byte for byte. A
    /// projection frame of any other size is the scale frame of a translation, `Wc` x `Hc` (a frame
    /// the Lab reads back from its picture carries no insets and no crop, so its scale frame is the
    /// base exactly when its map is no translation): [`Self::ScaleFrame`], its orientation the scale
    /// frame's.
    pub fn projected(base: (u32, u32), projection: (u32, u32), device: (u32, u32)) -> Self {
        if projection == base {
            return Self::observed(base, device);
        }
        Self::ScaleFrame {
            space: "scale_frame",
            scale_frame_pixels: [projection.0, projection.1],
            base_pixels: [base.0, base.1],
            reduced_from: [device.0, device.1],
            orientation: frame_orientation(projection.0, projection.1),
            applies_to: SCALE_FRAME_INPUTS,
        }
    }
}

/// `landscape` when wider than high, `portrait` when higher than wide, `square` otherwise.
fn frame_orientation(width: u32, height: u32) -> &'static str {
    match width.cmp(&height) {
        std::cmp::Ordering::Greater => "landscape",
        std::cmp::Ordering::Less => "portrait",
        std::cmp::Ordering::Equal => "square",
    }
}

/// #411 Lab B-2: the frames an offline answer was given (`provided_frames`) and the most any
/// target consensus of the pack requires (`required_frames`), aggregated by the recognition
/// pack's owner (`production_owner`), as offline `observe` reports them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecognitionCoverageResponse {
    pub provided_frames: usize,
    pub required_frames: usize,
    pub aggregation: String,
}

pub struct DetectPageOutput {
    pub response: DetectPageResponse,
    pub env_resolved: Vec<EnvResolved>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum DetectPageResponse {
    Check(DetectPageCheckResponse),
    Detection(Box<PageDetectionResponse>),
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectPageCheckResponse {
    pub check_pages: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct IsVisibleResponse {
    pub target: String,
    pub visible: bool,
    pub evaluation: TargetEvaluationResponse,
    pub match_metric: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env_resolved: Vec<EnvResolved>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_detection: Option<NeedsDetection>,
    /// #411 Lab B-2: present when the pack declares target consensus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recognition_coverage: Option<RecognitionCoverageResponse>,
    /// Workflow #392 DA-5 (the train): present when the scene was reduced to the package's base,
    /// in its base form ([`FrameCoordinates::Base`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_coordinates: Option<FrameCoordinates>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PageDetectionResponse {
    pub page: String,
    pub matched: bool,
    pub standby: bool,
    pub evaluations: Vec<PageEvaluationResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_hint: Option<RecoveryHintResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub req_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reco_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub env_resolved: Vec<EnvResolved>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_detection: Option<NeedsDetection>,
    /// #411 Lab B-2: present when the pack declares target consensus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recognition_coverage: Option<RecognitionCoverageResponse>,
    /// Workflow #392 DA-5 (the train): present when the scene was reduced to the package's base,
    /// in its base form ([`FrameCoordinates::Base`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_coordinates: Option<FrameCoordinates>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoveryHintResponse {
    pub action: String,
    pub point: PointResponse,
    pub note: String,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct PointResponse {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct RectResponse {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetEvaluationResponse {
    pub target: String,
    pub kind: String,
    pub passed: bool,
    pub message: String,
    pub matched_rect: Option<RectResponse>,
    pub template: Option<TemplateEvaluationResponse>,
    pub color: Option<ColorEvaluationResponse>,
    /// Of a colour share target: its region, how many of its pixels are near its colours, the share
    /// and the region's median, beside what it declares; absent for every other target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_share: Option<Box<actingcommand_contract::TaskDiagnosticColorShareData>>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct TemplateEvaluationResponse {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub score: f32,
    pub raw_score: f32,
    pub threshold: f32,
    /// #479 TPL-ALLOW: the comparison under a template allowance above 0 (the offline readers'
    /// `--template-allowance-milli`): the allowance and whether the score reached `threshold`, only
    /// the lowered bar (`allowance`: a required mark seen, a forbidden mark counted present, by
    /// the allowance alone) or neither; absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowance: Option<actingcommand_contract::TemplateAllowanceEvidence>,
    /// Workflow #392 RM-1: how the match was found when it reached its bar only on the second
    /// comparison on a resampled frame, both sides smoothed (`sigma_milli`, `scale_milli`, `dx`,
    /// `dy`); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smoothed: Option<actingcommand_contract::TemplateSmoothingEvidence>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ColorEvaluationResponse {
    pub distance: f32,
    pub max_distance: f32,
    pub mean: [u8; 3],
    pub expected: [u8; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<RectResponse>,
    /// Workflow #411 B3: which declared color `expected` is (0 for `expected`, `n` for the
    /// `n`th alternative), when the probe or check declares `alternatives`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_index: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PageEvaluationResponse {
    pub page: String,
    pub matched: bool,
    pub message: String,
    pub evaluation_duration_ms: u64,
    pub any_of_passed: usize,
    pub any_of_total: usize,
    pub targets: Vec<PageTargetEvaluationResponse>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PageTargetEvaluationResponse {
    pub id: String,
    pub role: String,
    pub passed: bool,
    pub message: String,
    #[serde(skip)]
    pub actual: PageTargetEvaluation,
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_page_detector::{
        PageDefinition, PageEvaluation, PageSet, TimedPageEvaluation,
    };
    use actingcommand_recognition::ScenePixelFormat;
    use actingcommand_recognition_pack::{
        ClickOnlyTarget, ColorTarget, PackCoordinateSpace, RecognitionDefaults, RecognitionPack,
        RecognitionTarget,
    };
    use std::time::Duration;

    #[test]
    fn recognize_evaluates_color_target() {
        let engine = engine();
        let response = engine
            .recognize("home_anchor", Some(&scene([255, 0, 0])))
            .expect("recognize");

        let RecognizeResponse::Evaluated(response) = response else {
            panic!("color target must be evaluated");
        };
        assert!(response.passed);
        assert!(response.evaluation.color.is_some());
    }

    #[test]
    fn recognize_click_only_does_not_require_scene() {
        let response = engine()
            .recognize("home_button", None)
            .expect("click-only recognize");

        let RecognizeResponse::ClickOnly(response) = response else {
            panic!("click-only target must not be evaluated");
        };
        assert!(!response.evaluated);
        assert_eq!(response.click.x, 10);
    }

    #[test]
    fn detect_page_and_current_page_share_typed_detection() {
        let engine = engine();
        let detector = detector(&engine.evaluator);
        let scene = scene([255, 0, 0]);
        let detected = engine
            .detect_page(&detector, Some(&scene), false)
            .expect("detect page");
        let DetectPageResponse::Detection(detected) = detected.response else {
            panic!("detect-page must return page detection");
        };
        assert_eq!(detected.page, "fixture/home");
        assert!(detected.matched);
        assert_eq!(detected.evaluations.len(), 1);
        assert_eq!(detected.evaluations[0].page, "fixture/home");
        assert!(
            serde_json::to_value(&detected).expect("serialize detection")["evaluations"][0]
                ["evaluation_duration_ms"]
                .is_u64()
        );

        let current = engine
            .current_page(&detector, &scene)
            .expect("current page");
        assert_eq!(current.page, "fixture/home");
        assert!(current.matched);
        assert_eq!(current.evaluations.len(), 1);
        assert_eq!(current.evaluations[0].page, "fixture/home");
    }

    #[test]
    fn page_evaluation_response_reports_exact_duration_milliseconds() {
        let evaluation = timed_page_evaluation(Duration::from_millis(27));

        let response = page_evaluation_response(&evaluation).expect("duration response");

        assert_eq!(response.page, "fixture/home");
        assert!(response.matched);
        assert_eq!(response.evaluation_duration_ms, 27);
        assert_eq!(
            serde_json::to_value(response).expect("serialize duration")["evaluation_duration_ms"],
            serde_json::json!(27)
        );
    }

    #[test]
    fn page_evaluation_response_rejects_duration_overflow() {
        let evaluation = timed_page_evaluation(Duration::MAX);

        let error = page_evaluation_response(&evaluation).expect_err("duration overflow");

        assert!(error.message().contains("evaluation_duration_ms"));
        assert!(error.message().contains("fixture/home"));
    }

    #[test]
    fn detect_page_and_current_page_reject_every_matching_page() {
        let engine = engine();
        let detector = PageDetector::new(PageSet {
            schema_version: "0.3".to_string(),
            pages: vec![
                PageDefinition {
                    id: "fixture/home".to_string(),
                    required: vec!["home_anchor".to_string()],
                    any_of: Vec::new(),
                    optional: Vec::new(),
                    forbidden: Vec::new(),
                },
                PageDefinition {
                    id: "fixture/also_home".to_string(),
                    required: vec!["home_anchor".to_string()],
                    any_of: Vec::new(),
                    optional: Vec::new(),
                    forbidden: Vec::new(),
                },
            ],
        })
        .expect("detector");
        let scene = scene([255, 0, 0]);

        let detected = match engine.detect_page(&detector, Some(&scene), false) {
            Ok(_) => panic!("detect-page must reject multiple matches"),
            Err(error) => error,
        };
        assert_eq!(
            detected.conflicting_pages(),
            Some(&["fixture/home".to_string(), "fixture/also_home".to_string()][..])
        );

        let current = match engine.current_page(&detector, &scene) {
            Ok(_) => panic!("current-page must reject multiple matches"),
            Err(error) => error,
        };
        assert_eq!(current.conflicting_pages(), detected.conflicting_pages());
        assert_eq!(current.message(), detected.message());
    }

    #[test]
    fn detect_page_and_current_page_preserve_standby_when_nothing_matches() {
        let engine = engine();
        let detector = detector(&engine.evaluator);
        let scene = scene([0, 0, 255]);

        let detected = engine
            .detect_page(&detector, Some(&scene), false)
            .expect("detect page");
        let DetectPageResponse::Detection(detected) = detected.response else {
            panic!("detect-page must return page detection");
        };
        assert_eq!(detected.page, "standby");
        assert!(!detected.matched);
        assert!(detected.standby);

        let current = engine
            .current_page(&detector, &scene)
            .expect("current page");
        assert_eq!(current.page, "standby");
        assert!(!current.matched);
        assert!(current.standby);
    }

    #[test]
    fn detect_current_page_rejects_partial_batch_instead_of_returning_a_match() {
        let engine = engine();
        let detector = PageDetector::new(PageSet {
            schema_version: "0.3".to_string(),
            pages: vec![
                PageDefinition {
                    id: "fixture/home".to_string(),
                    required: vec!["home_anchor".to_string()],
                    any_of: Vec::new(),
                    optional: Vec::new(),
                    forbidden: Vec::new(),
                },
                PageDefinition {
                    id: "fixture/broken".to_string(),
                    required: vec!["missing_anchor".to_string()],
                    any_of: Vec::new(),
                    optional: Vec::new(),
                    forbidden: Vec::new(),
                },
            ],
        })
        .expect("detector");

        let error = detect_current_page(
            &engine.evaluator,
            &detector,
            &scene([255, 0, 0]),
            "fixture-command",
            Vec::new(),
        )
        .expect_err("partial page batch must not return a match");

        assert!(error.message().contains("1 successful page(s)"));
        assert!(error.message().contains("fixture/broken"));
        assert!(error.message().contains("target id not found"));
    }

    #[test]
    fn is_visible_reports_failed_evaluation_without_fake_success() {
        let response = engine()
            .is_visible("home_anchor", Some(&scene([0, 0, 255])))
            .expect("is visible");

        assert!(!response.visible);
        assert!(!response.evaluation.passed);
    }

    #[test]
    fn evaluated_target_without_scene_fails_visibly() {
        let error = engine()
            .recognize("home_anchor", None)
            .expect_err("scene is required");
        assert!(error.message().contains("scene is required"));
    }

    fn engine() -> ReadonlyRecognitionEngine {
        let pack = RecognitionPack {
            schema_version: "0.3".to_string(),
            game: Some("fixture".to_string()),
            server: Some("test".to_string()),
            locale: None,
            coordinate_space: Some(PackCoordinateSpace {
                width: 1,
                height: 1,
            }),
            defaults: RecognitionDefaults::default(),
            target_consensus: Default::default(),
            candidate_layouts: Vec::new(),
            targets: vec![
                RecognitionTarget::Color(ColorTarget {
                    id: "home_anchor".to_string(),
                    region: PackRect {
                        x: 0,
                        y: 0,
                        width: 1,
                        height: 1,
                    },
                    expected: [255, 0, 0],
                    click: None,
                    max_distance: None,
                    alternatives: None,
                    display_anchor: None,
                    click_display_anchor: None,
                }),
                RecognitionTarget::ClickOnly(ClickOnlyTarget {
                    id: "home_button".to_string(),
                    click: PackRect {
                        x: 10,
                        y: 20,
                        width: 4,
                        height: 6,
                    },
                }),
            ],
        };
        let evaluator = RecognitionEvaluator::new(std::env::temp_dir(), pack).expect("evaluator");
        ReadonlyRecognitionEngine::new(evaluator, Vec::new())
    }

    fn timed_page_evaluation(duration: Duration) -> TimedPageEvaluation {
        TimedPageEvaluation {
            evaluation: PageEvaluation {
                page_id: "fixture/home".to_string(),
                matched: true,
                required_passed: 1,
                required_total: 1,
                any_of_passed: 0,
                any_of_total: 0,
                optional_passed: 0,
                optional_total: 0,
                forbidden_passed: 0,
                forbidden_total: 0,
                target_results: Vec::new(),
                message: "matched".to_string(),
            },
            duration,
        }
    }

    fn detector(evaluator: &RecognitionEvaluator) -> PageDetector {
        let detector = PageDetector::new(PageSet {
            schema_version: "0.3".to_string(),
            pages: vec![PageDefinition {
                id: "fixture/home".to_string(),
                required: vec!["home_anchor".to_string()],
                any_of: Vec::new(),
                optional: Vec::new(),
                forbidden: Vec::new(),
            }],
        })
        .expect("detector");
        detector.validate(evaluator).expect("detector refs");
        detector
    }

    fn scene(pixel: [u8; 3]) -> Scene {
        Scene::from_pixels(1, 1, &pixel, ScenePixelFormat::Rgb8).expect("scene")
    }
}
